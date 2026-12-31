//! Signatures by `openssl`, which runs as a program of its own, or by a user command.
//!
//! Private keys are encrypted with PKCS#8 (PBES2 / PBKDF2 + AES-256-CBC) by default, never touch
//! the disk unencrypted while being generated, and always keep mode `0600` in a `0700` folder.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use drip_engine::release::join;

use crate::external::{SignKey, SignKind, SignerConfig, sign_with_command};
use crate::prompt::{Secret, ask_new, has_tty, read_tty, zeroize};

/// How every public key with P-256 starts, as X.509 writes it. The point follows, with 64 bytes.
const P256: [u8; 27] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
];

/// Maximum attempts when unlocking an encrypted private key.
const MAX_PASSPHRASE_TRIES: usize = 3;

/// Steps in `protect_one`, exposed for crash-safety tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProtectStep {
    /// Temp `.new` file created with mode `0600`, before writing encrypted bytes.
    CreatedTemp,
    /// Encrypted bytes written to `.new`, before read-back and verification.
    WrittenTemp,
    /// Read back, public key compared, signed and verified, before `sync_all`.
    VerifiedTemp,
    /// Temp file synced to disk, right before atomic rename over the old key.
    SyncedTemp,
    /// Renamed over the old key, before directory sync.
    Renamed,
}

type Prompter = Arc<Mutex<Box<dyn FnMut(&str) -> Result<String, String> + Send>>>;

struct PassphraseCache {
    /// Unlocked passphrases cached for this run only, keyed by private key path.
    by_path: BTreeMap<PathBuf, Secret>,
    /// Verified public keys cached alongside their passphrases.
    public_by_path: BTreeMap<PathBuf, Vec<u8>>,
}

/// The folder `.keys` of a project. A key is never read from or written to another place.
#[derive(Clone)]
pub struct Keys {
    folder: PathBuf,
    cache: Arc<Mutex<PassphraseCache>>,
    prompter: Option<Prompter>,
    signer: SignerConfig,
}

impl Keys {
    pub fn new(project: &Path) -> Self {
        Keys {
            folder: project.join(".keys"),
            cache: Arc::new(Mutex::new(PassphraseCache {
                by_path: BTreeMap::new(),
                public_by_path: BTreeMap::new(),
            })),
            prompter: None,
            signer: SignerConfig::default(),
        }
    }

    /// Configures external signing commands (`--sign-cmd` / `DRIP_SIGN_CMD`, etc.).
    pub fn with_signer(mut self, signer: SignerConfig) -> Self {
        self.signer = signer;
        self
    }

    /// Whether an external signing command is configured for the first key.
    pub fn has_first_cmd(&self) -> bool {
        self.signer.first_cmd.is_some()
    }

    /// Whether an external signing command is configured for the second key.
    pub fn has_second_cmd(&self) -> bool {
        self.signer.second_cmd.is_some()
    }

    /// Whether `--sign-second-cmd` was passed explicitly on the command line.
    pub fn has_explicit_second_cmd(&self) -> bool {
        self.signer.second_explicit
    }

    /// Whether there is a local first private key file OR an external signing command for it.
    pub fn can_sign_first(&self) -> bool {
        self.signer.first_cmd.is_some() || self.first().exists()
    }

    /// Uses a custom passphrase prompt instead of `/dev/tty` (for tests).
    pub fn with_prompter(
        mut self,
        ask: impl FnMut(&str) -> Result<String, String> + Send + 'static,
    ) -> Self {
        self.prompter = Some(Arc::new(Mutex::new(Box::new(ask))));
        self
    }

    /// Whether there is a local first private key file on disk.
    pub fn has_first(&self) -> bool {
        self.first().exists()
    }

    /// Where the private half of the first key is.
    pub(crate) fn first(&self) -> PathBuf {
        self.folder.join("release.pem")
    }

    /// Where the public half of the first key is.
    pub(crate) fn first_der(&self) -> PathBuf {
        self.folder.join("release.der")
    }

    /// Where the private half of the second key is when created locally.
    fn second_private(&self) -> PathBuf {
        self.folder.join("second.pem")
    }

    /// The public half of the second key. It stays here when the private one goes.
    fn second(&self) -> PathBuf {
        self.folder.join("second.der")
    }

    /// Makes both keys without a passphrase (for build machines and tests).
    /// Never replaces a key, because apps in the store only know those they came with.
    pub fn make_unprotected(&self) -> Result<String, String> {
        let private = self.second_private();
        for path in [&self.first(), &self.first_der(), &private, &self.second()] {
            free(path)?;
        }
        self.prepare_folder()?;
        generate_unprotected(&self.first())?;
        let first_pub = public_key(&self.first(), None)?;
        write_atomic(&self.first_der(), &first_pub)?;
        generate_unprotected(&private)?;
        let second_pub = public_key(&private, None)?;
        write_atomic(&self.second(), &second_pub)?;
        Ok(made_message(&self.first(), &private, false))
    }

    /// Makes both keys protected with passphrases. The unencrypted keys never touch the disk.
    pub fn make_protected(
        &self,
        first_pass: &Secret,
        second_pass: &Secret,
    ) -> Result<String, String> {
        let private = self.second_private();
        for path in [&self.first(), &self.first_der(), &private, &self.second()] {
            free(path)?;
        }
        self.prepare_folder()?;
        generate_protected(&self.first(), first_pass)?;
        let first_pub = public_key(&self.first(), Some(first_pass))?;
        write_atomic(&self.first_der(), &first_pub)?;
        generate_protected(&private, second_pass)?;
        let second_pub = public_key(&private, Some(second_pass))?;
        write_atomic(&self.second(), &second_pub)?;
        Ok(made_message(&self.first(), &private, true))
    }

    /// Makes the keys of a new app, or replaces a missing first key after it was lost or stolen.
    /// When `protected` is true, asks for passphrases on `/dev/tty` (or the configured prompter).
    pub fn make_missing(&self, protected: bool) -> Result<String, String> {
        if self.first().exists() || !self.second().exists() {
            if !protected {
                return self.make_unprotected();
            }
            for path in [
                &self.first(),
                &self.first_der(),
                &self.second_private(),
                &self.second(),
            ] {
                free(path)?;
            }
            self.require_tty("No terminal is here to ask for a passphrase\n  Fix: run `drip keys` in a terminal, or pass `--no-passphrase` for an unprotected key")?;
            let first_pass = self.ask_new_passphrase("release key")?;
            let second_pass = self.ask_new_passphrase("second key")?;
            return self.make_protected(&first_pass, &second_pass);
        }
        if !protected {
            self.make_first_unprotected()?;
            return Ok(replaced_first_message(&self.first(), false));
        }
        free(&self.first())?;
        self.require_tty("No terminal is here to ask for a passphrase\n  Fix: run `drip keys` in a terminal, or pass `--no-passphrase` for an unprotected key")?;
        let pass = self.ask_new_passphrase("release key")?;
        self.make_first_protected(&pass)?;
        Ok(replaced_first_message(&self.first(), true))
    }

    /// Makes a new unprotected first key after the old one was moved away.
    pub fn make_first_unprotected(&self) -> Result<(), String> {
        free(&self.first())?;
        self.prepare_folder()?;
        generate_unprotected(&self.first())?;
        let pub_der = public_key(&self.first(), None)?;
        write_atomic(&self.first_der(), &pub_der)
    }

    /// Makes a new protected first key after the old one was moved away.
    pub fn make_first_protected(&self, passphrase: &Secret) -> Result<(), String> {
        free(&self.first())?;
        self.prepare_folder()?;
        generate_protected(&self.first(), passphrase)?;
        let pub_der = public_key(&self.first(), Some(passphrase))?;
        write_atomic(&self.first_der(), &pub_der)
    }

    /// Encrypts existing unprotected keys in `.keys`, or changes the passphrase on keys that are
    /// already encrypted. Writes beside the old file, verifies public key and signature, syncs,
    /// and only then renames over the old file.
    pub fn protect(&self) -> Result<String, String> {
        self.protect_with_hook(|_, _| Ok(()))
    }

    /// Same as [`Keys::protect`], invoking `hook` at each crash-safety step (for tests).
    pub fn protect_with_hook(
        &self,
        mut hook: impl FnMut(&Path, ProtectStep) -> Result<(), String>,
    ) -> Result<String, String> {
        let first = self.first();
        let second = self.second_private();
        let has_first = first.exists();
        let has_second = second.exists();
        if !has_first && !has_second {
            return Err("There are no private keys in `.keys` yet. `drip keys` makes them".into());
        }
        self.require_tty(
            "No terminal is here to ask for a passphrase\n  Fix: run `drip keys --protect` in a terminal",
        )?;
        self.secure_folder()?;
        let mut lines = Vec::new();
        if has_first {
            let changed =
                self.protect_one(&first, Some(&self.first_der()), "release key", &mut hook)?;
            lines.push(if changed {
                format!("Changed the passphrase of {}", first.display())
            } else {
                format!("Protected {} with a passphrase", first.display())
            });
        }
        if has_second {
            let changed =
                self.protect_one(&second, Some(&self.second()), "second key", &mut hook)?;
            lines.push(if changed {
                format!("Changed the passphrase of {}", second.display())
            } else {
                format!("Protected {} with a passphrase", second.display())
            });
        } else if self.second().exists() {
            lines.push(format!(
                "{} isn't here (it was moved offline). Copies in backups stay as they were.",
                second.display()
            ));
        }
        lines.push(
            "Copies made before this in backups stay unprotected. \
             Who loses a passphrase can't sign with that key any more; put both keys and their \
             passphrases in a password manager, or in two safe places."
                .into(),
        );
        Ok(lines.join("\n"))
    }

    /// Protects or re-encrypts a single private key file safely. Returns `true` if it was already
    /// encrypted (passphrase changed), `false` if it was previously unprotected.
    fn protect_one(
        &self,
        path: &Path,
        der_path: Option<&Path>,
        label: &str,
        hook: &mut impl FnMut(&Path, ProtectStep) -> Result<(), String>,
    ) -> Result<bool, String> {
        let was_encrypted = is_encrypted(path)?;
        let (old_pass, old_pub) = if was_encrypted {
            let (secret, pub_der) = self.unlock_key(path, der_path, &format!("current {label}"))?;
            (secret, pub_der)
        } else {
            let pub_der = public_key(path, None)?;
            if let Some(der) = der_path {
                check_or_write_der(der, &pub_der, path)?;
            }
            (None, pub_der)
        };
        let new_label = if was_encrypted {
            format!("new {label}")
        } else {
            label.to_string()
        };
        let new_pass = self.ask_new_passphrase(&new_label)?;

        // Write `.new` beside the old file with mode 0600, verify everything, sync, then rename.
        let temp = temp_beside(path);
        if temp.exists() {
            fs::remove_file(&temp).map_err(|error| format!("{}: {error}", temp.display()))?;
        }
        create_secret_file(&temp)?;
        hook(&temp, ProtectStep::CreatedTemp)?;

        let result = (|| -> Result<(), String> {
            encrypt_existing(path, &temp, old_pass.as_ref(), &new_pass)?;
            hook(&temp, ProtectStep::WrittenTemp)?;

            if !is_encrypted(&temp)? {
                return Err("the new key file isn't encrypted".into());
            }
            let new_pub = public_key(&temp, Some(&new_pass))?;
            if new_pub != old_pub {
                return Err("the public key changed while encrypting".into());
            }
            let probe = b"drip key protect check";
            let sig = sign_local(&temp, Some(&new_pass), probe)?;
            if !verify(&old_pub, probe, &sig) {
                return Err("the new key file failed a signature check".into());
            }
            hook(&temp, ProtectStep::VerifiedTemp)?;

            File::open(&temp)
                .and_then(|file| file.sync_all())
                .map_err(|error| format!("{}: {error}", temp.display()))?;
            hook(&temp, ProtectStep::SyncedTemp)?;

            fs::rename(&temp, path).map_err(|error| format!("{}: {error}", path.display()))?;
            hook(path, ProtectStep::Renamed)?;

            sync_parent(path)?;
            if let Some(der) = der_path
                && !der.exists()
            {
                write_atomic(der, &old_pub)?;
            }
            Ok(())
        })();

        if result.is_err() {
            let _ = fs::remove_file(&temp);
        } else {
            let mut cache = self.cache.lock().expect("passphrase cache");
            cache.by_path.insert(path.to_path_buf(), new_pass);
            cache.public_by_path.insert(path.to_path_buf(), old_pub);
        }
        result.map(|()| was_encrypted)
    }

    /// These bytes with a signature before them, as a list is sent. Verifies the signature against
    /// `expected_public` (the key phones already have) before returning.
    pub fn signed_for(
        &self,
        kind: SignKind,
        app: &str,
        key: SignKey,
        second_file: Option<&Path>,
        expected_public: &[u8],
        bytes: &[u8],
    ) -> Result<Vec<u8>, String> {
        let signature = self.sign_raw_for(kind, app, key, second_file, expected_public, bytes)?;
        Ok(join(&signature, bytes))
    }

    /// Convenience wrapper for tests signing with the local key (or configured command) verified
    /// against this project's own public key.
    pub fn signed(&self, second: Option<&Path>, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let (key, expected) = match second {
            Some(_) => (SignKey::Second, self.second_public()?),
            None => (SignKey::First, self.first_public()?),
        };
        self.signed_for(SignKind::List, "", key, second, &expected, bytes)
    }

    /// Signs raw bytes and verifies the signature immediately against `expected_public` (and
    /// `.der` when present). Stops on wrong key, raw 64-byte `(r||s)`, or command failure.
    pub(crate) fn sign_raw_for(
        &self,
        kind: SignKind,
        app: &str,
        key: SignKey,
        second_file: Option<&Path>,
        expected_public: &[u8],
        bytes: &[u8],
    ) -> Result<Vec<u8>, String> {
        let der = match key {
            SignKey::First => self.first_der(),
            SignKey::Second => self.second(),
        };
        // If `.der` is on disk, it must agree with the public key phones already have before signing.
        if der.exists() {
            let stored = fs::read(&der).map_err(|error| format!("{}: {error}", der.display()))?;
            let stored = is_p256(stored)?;
            if stored != expected_public {
                return Err(format!(
                    "{} doesn't match the public key that phones already have",
                    der.display()
                ));
            }
        }
        let signature = match key {
            SignKey::First => {
                if let Some(cmd) = &self.signer.first_cmd {
                    if !der.exists() {
                        return Err(format!(
                            "{} is missing\n  Fix: put the first public key (DER) in `{}` when using `--sign-cmd` or `DRIP_SIGN_CMD`",
                            der.display(),
                            der.display()
                        ));
                    }
                    sign_with_command(
                        cmd,
                        kind,
                        app,
                        SignKey::First,
                        bytes,
                        self.signer.wait_notice_after,
                    )?
                } else {
                    let path = self.first();
                    let (pass, _) =
                        self.unlock_key(&path, Some(&self.first_der()), "release key")?;
                    sign_local(&path, pass.as_ref(), bytes)?
                }
            }
            SignKey::Second => {
                if let Some(cmd) = &self.signer.second_cmd {
                    sign_with_command(
                        cmd,
                        kind,
                        app,
                        SignKey::Second,
                        bytes,
                        self.signer.wait_notice_after,
                    )?
                } else {
                    let path = second_file.ok_or_else(|| {
                        "No second key file or `--sign-second-cmd` was given".to_string()
                    })?;
                    let (pass, _) = self.unlock_key(path, Some(&self.second()), "second key")?;
                    sign_local(path, pass.as_ref(), bytes)?
                }
            }
        };
        if !verify(expected_public, bytes, &signature) {
            if signature.len() == 64 && signature.first() != Some(&0x30) {
                return Err(
                    "the signature is wrong (got 64 raw bytes instead of ASN.1 DER)".into(),
                );
            }
            return Err("the signature is wrong".into());
        }
        Ok(signature)
    }

    /// Whether signing with the first key would require asking for a passphrase right now.
    pub fn first_needs_prompt(&self) -> bool {
        if self.signer.first_cmd.is_some() {
            return false;
        }
        let path = self.first();
        if !path.exists() {
            return false;
        }
        let cache = self.cache.lock().expect("passphrase cache");
        if cache.by_path.contains_key(&path) {
            return false;
        }
        is_encrypted(&path).unwrap_or(false)
    }

    /// Reads the first public key without ever asking for a passphrase.
    /// Reads `.keys/release.der` first; for older unprotected projects without `.der`, extracts
    /// the public key from `.keys/release.pem` without writing anything.
    pub fn first_public_without_prompt(&self) -> Result<Option<Vec<u8>>, String> {
        let der = self.first_der();
        if der.exists() {
            let bytes = fs::read(&der).map_err(|error| format!("{}: {error}", der.display()))?;
            return Ok(Some(is_p256(bytes)?));
        }
        let pem = self.first();
        if self.has_first_cmd() || !pem.exists() {
            return Ok(None);
        }
        if is_encrypted(&pem)? {
            let cache = self.cache.lock().expect("passphrase cache");
            return Ok(cache.public_by_path.get(&pem).cloned());
        }
        public_key(&pem, None).map(Some)
    }

    /// The public half of the first key, which goes into the list of each app build: X.509 as DER, which Android's
    /// `KeyFactory` reads. Reads `.keys/release.der` first so read-only commands never ask for a passphrase.
    pub fn first_public(&self) -> Result<Vec<u8>, String> {
        if let Some(pub_der) = self.first_public_without_prompt()? {
            if !self.first_der().exists() && !self.has_first_cmd() {
                write_atomic(&self.first_der(), &pub_der)?;
            }
            return Ok(pub_der);
        }
        if self.signer.first_cmd.is_some() {
            let der = self.first_der();
            return Err(format!(
                "{} is missing\n  Fix: put the first public key (DER) in `{}` when using `--sign-cmd` or `DRIP_SIGN_CMD`",
                der.display(),
                der.display()
            ));
        }
        let pem = self.first();
        if !pem.exists() {
            return Err(format!("{}: No such file or directory", pem.display()));
        }
        let (_, pub_der) = self.unlock_key(&pem, Some(&self.first_der()), "release key")?;
        Ok(pub_der)
    }

    /// An offline builder can put the first public key in the APK without having either private key.
    pub fn build_public(&self) -> Result<Option<Vec<u8>>, String> {
        let path = self.first_der();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let first = is_p256(bytes)?;
        if first == self.second_public()? {
            return Err("The two public keys must be different".into());
        }
        Ok(Some(first))
    }

    /// The same for the second key, which goes into the app next to its list.
    pub fn second_public(&self) -> Result<Vec<u8>, String> {
        let key = fs::read(self.second());
        let key = key.map_err(|error| format!("{}: {error}", self.second().display()))?;
        is_p256(key)
    }

    fn prepare_folder(&self) -> Result<(), String> {
        let mut folder = DirBuilder::new();
        folder
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)
            .map_err(|error| format!("{}: {error}", self.folder.display()))?;
        self.secure_folder()?;
        // Hide the folder from git before creating either key.
        write_atomic(&self.folder.join(".gitignore"), b"*\n")
    }

    fn secure_folder(&self) -> Result<(), String> {
        fs::set_permissions(&self.folder, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("{}: {error}", self.folder.display()))
    }

    fn require_tty(&self, message: &str) -> Result<(), String> {
        if self.prompter.is_some() || has_tty() {
            Ok(())
        } else {
            Err(message.into())
        }
    }

    fn ask_line(&self, prompt: &str) -> Result<String, String> {
        match &self.prompter {
            Some(prompter) => prompter.lock().expect("prompter")(prompt),
            None => read_tty(prompt),
        }
    }

    fn ask_new_passphrase(&self, label: &str) -> Result<Secret, String> {
        ask_new(label, &mut |prompt| self.ask_line(prompt))
    }

    /// Unlocks `path` (if encrypted), checks or creates `der_path`, and caches the passphrase for
    /// this run so `drip` asks at most once.
    fn unlock_key(
        &self,
        path: &Path,
        der_path: Option<&Path>,
        label: &str,
    ) -> Result<(Option<Secret>, Vec<u8>), String> {
        if !is_encrypted(path)? {
            let pub_der = public_key(path, None)?;
            if let Some(der) = der_path {
                check_or_write_der(der, &pub_der, path)?;
            }
            return Ok((None, pub_der));
        }
        {
            let cache = self.cache.lock().expect("passphrase cache");
            if let (Some(secret), Some(pub_der)) =
                (cache.by_path.get(path), cache.public_by_path.get(path))
            {
                if let Some(der) = der_path {
                    check_or_write_der(der, pub_der, path)?;
                }
                return Ok((Some(secret.clone_secret()), pub_der.clone()));
            }
        }
        self.require_tty(&format!(
            "No terminal is here to ask for the passphrase of {}\n  Fix: set `DRIP_SIGN_CMD` (or `--sign-cmd`), or use a key without a passphrase on a build machine",
            path.display()
        ))?;
        for attempt in 1..=MAX_PASSPHRASE_TRIES {
            let entered = self.ask_line(&format!("Passphrase for {label}: "))?;
            let secret = match Secret::existing(entered) {
                Ok(secret) => secret,
                Err(_) => {
                    if attempt < MAX_PASSPHRASE_TRIES {
                        eprintln!("that isn't the passphrase");
                        continue;
                    }
                    return Err("that isn't the passphrase".into());
                }
            };
            match public_key(path, Some(&secret)) {
                Ok(pub_der) => {
                    if let Some(der) = der_path {
                        check_or_write_der(der, &pub_der, path)?;
                    }
                    let mut cache = self.cache.lock().expect("passphrase cache");
                    cache
                        .by_path
                        .insert(path.to_path_buf(), secret.clone_secret());
                    cache
                        .public_by_path
                        .insert(path.to_path_buf(), pub_der.clone());
                    return Ok((Some(secret), pub_der));
                }
                Err(_) => {
                    if attempt < MAX_PASSPHRASE_TRIES {
                        eprintln!("that isn't the passphrase");
                    } else {
                        return Err("that isn't the passphrase".into());
                    }
                }
            }
        }
        Err("that isn't the passphrase".into())
    }
}

/// Whether the PEM key file at `path` is encrypted.
pub fn is_encrypted(path: &Path) -> Result<bool, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----")
        || text.contains("Proc-Type: 4,ENCRYPTED"))
}

fn made_message(first: &Path, second: &Path, protected: bool) -> String {
    let pass_note = if protected {
        "\nBoth keys are protected with a passphrase. Who loses a passphrase can't sign with that \
         key any more, and then the second key is the only way. Put both keys and their \
         passphrases in a password manager, or in two safe places."
    } else {
        ""
    };
    format!(
        "{} signs every release.\n\
         {} is for the day when that one is lost or stolen. It belongs away from this computer: move it to two \
         places that aren't online, such as two USB sticks. Whoever has it can take over every app.{pass_note}",
        first.display(),
        second.display()
    )
}

fn replaced_first_message(first: &Path, protected: bool) -> String {
    let pass_note = if protected {
        "\nWho loses its passphrase can't sign with it any more, and then the second key is the \
         only way. Put both the key and its passphrase in a password manager, or in two safe places."
    } else {
        ""
    };
    format!(
        "{} is a new one. The phones only take it after a release that is signed with the second key, so give its file \
         to `drip release` the next time: `drip release app.drip AndroidManifest.xml second.pem`.{pass_note}",
        first.display()
    )
}

fn free(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} is there already", path.display()));
    }
    Ok(())
}

/// Creates a new file with mode `0600` from the start, failing if it already exists.
fn create_secret_file(path: &Path) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn temp_beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".new");
    PathBuf::from(name)
}

/// Writes `bytes` to `path` atomically (`.new` -> sync -> rename -> sync dir).
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temp = temp_beside(path);
    let written = (|| -> std::io::Result<()> {
        if temp.symlink_metadata().is_ok() {
            fs::remove_file(&temp)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(format!("{}: {error}", path.display()));
    }
    sync_parent(path)
}

fn sync_parent(path: &Path) -> Result<(), String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|error| format!("{}: {error}", parent.display()))
}

fn check_or_write_der(der: &Path, expected: &[u8], private: &Path) -> Result<(), String> {
    if der.exists() {
        let stored = fs::read(der).map_err(|error| format!("{}: {error}", der.display()))?;
        let stored = is_p256(stored)?;
        if stored != expected {
            return Err(format!(
                "{} and {} don't belong together\n  Fix: put the matching public key in `{}` or use the right private key",
                der.display(),
                private.display(),
                der.display()
            ));
        }
    } else if der.parent().is_some_and(Path::is_dir) {
        write_atomic(der, expected)?;
    }
    Ok(())
}

/// Picks the strongest PKCS#8 PBKDF2 flags supported by this machine's `openssl`.
/// OpenSSL 3 (Linux) supports `-v2prf hmacWithSHA256 -iter 600000`; LibreSSL 3.3 (macOS) uses
/// `-v2 aes-256-cbc`. Both formats open cleanly on either side.
fn pkcs8_flags() -> &'static [&'static str] {
    static FLAGS: OnceLock<&'static [&'static str]> = OnceLock::new();
    FLAGS.get_or_init(|| {
        let out = Command::new("openssl")
            .args(["pkcs8", "-help"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();
        let text = out
            .map(|o| {
                let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&o.stderr));
                text
            })
            .unwrap_or_default();
        if text.contains("-v2prf") && text.contains("-iter") {
            &[
                "-v2",
                "aes-256-cbc",
                "-v2prf",
                "hmacWithSHA256",
                "-iter",
                "600000",
            ]
        } else if text.contains("-v2prf") {
            &["-v2", "aes-256-cbc", "-v2prf", "hmacWithSHA256"]
        } else {
            &["-v2", "aes-256-cbc"]
        }
    })
}

fn generate_unprotected(path: &Path) -> Result<(), String> {
    create_secret_file(path)?;
    let mut command = Command::new("openssl");
    command
        .args([
            "ecparam",
            "-name",
            "prime256v1",
            "-genkey",
            "-noout",
            "-out",
        ])
        .arg(path);
    let result = run(&mut command, &[]);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result.map(|_| ())
}

/// Generates a P-256 key and encrypts it straight through a pipe; unencrypted bytes never hit disk.
fn generate_protected(path: &Path, passphrase: &Secret) -> Result<(), String> {
    create_secret_file(path)?;
    let flags = pkcs8_flags().join(" ");
    let script = format!(
        "exec 3<&0; openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 {flags} -passout fd:3 -out \"$1\""
    );
    let mut input = Vec::with_capacity(passphrase.as_bytes().len() + 1);
    input.extend_from_slice(passphrase.as_bytes());
    input.push(b'\n');
    let mut command = Command::new("/bin/sh");
    command.args(["-c", &script, "_"]).arg(path);
    let result = run_secret(&mut command, &mut input);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result.map(|_| ())
}

fn encrypt_existing(
    from: &Path,
    to: &Path,
    old_pass: Option<&Secret>,
    new_pass: &Secret,
) -> Result<(), String> {
    let mut command = Command::new("openssl");
    command.arg("pkcs8").arg("-topk8");
    command.args(pkcs8_flags());
    command.arg("-in").arg(from);
    let mut input = Vec::with_capacity(
        new_pass.as_bytes().len() + old_pass.map_or(0, |old| old.as_bytes().len()) + 2,
    );
    if let Some(old) = old_pass {
        command.args(["-passin", "stdin"]);
        input.extend_from_slice(old.as_bytes());
        input.push(b'\n');
    }
    command.args(["-passout", "stdin", "-out"]).arg(to);
    input.extend_from_slice(new_pass.as_bytes());
    input.push(b'\n');
    run_secret(&mut command, &mut input).map(|_| ())
}

fn public_key(private: &Path, passphrase: Option<&Secret>) -> Result<Vec<u8>, String> {
    let mut command = Command::new("openssl");
    command.arg("pkey").arg("-in").arg(private);
    let out = match passphrase {
        Some(secret) => {
            command.args(["-passin", "stdin", "-pubout", "-outform", "DER"]);
            let mut input = Vec::with_capacity(secret.as_bytes().len() + 1);
            input.extend_from_slice(secret.as_bytes());
            input.push(b'\n');
            run_secret(&mut command, &mut input)?
        }
        None => {
            // An empty line, so that it never asks on the terminal. OpenSSL refuses an end without any line, also for a plain key.
            command.args(["-passin", "stdin", "-pubout", "-outform", "DER"]);
            run(&mut command, b"\n")?
        }
    };
    is_p256(out)
}

fn is_p256(key: Vec<u8>) -> Result<Vec<u8>, String> {
    if !key.starts_with(&P256) || key.len() != P256.len() + 64 {
        return Err("the key isn't one for P-256".into());
    }
    Ok(key)
}

fn sign_local(private: &Path, passphrase: Option<&Secret>, list: &[u8]) -> Result<Vec<u8>, String> {
    match passphrase {
        None => {
            let mut command = Command::new("openssl");
            command.args(["dgst", "-sha256", "-sign"]).arg(private);
            run(&mut command, list)
        }
        Some(secret) => {
            // The passphrase goes on stdin (never argv, env or a file), so the public payload goes
            // in a 0600 file inside a fresh 0700 temp folder and is deleted right away.
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let folder = std::env::temp_dir().join(format!("drip-sign-{}-{count}", process::id()));
            DirBuilder::new()
                .mode(0o700)
                .create(&folder)
                .map_err(|error| format!("{}: {error}", folder.display()))?;
            let payload = folder.join("payload");
            let write_result = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&payload)
                .and_then(|mut file| file.write_all(list));
            let result = match write_result {
                Ok(()) => {
                    let mut command = Command::new("openssl");
                    command
                        .args(["dgst", "-sha256", "-sign"])
                        .arg(private)
                        .args(["-passin", "stdin"])
                        .arg(&payload);
                    let mut input = Vec::with_capacity(secret.as_bytes().len() + 1);
                    input.extend_from_slice(secret.as_bytes());
                    input.push(b'\n');
                    run_secret(&mut command, &mut input)
                }
                Err(error) => Err(format!("{}: {error}", payload.display())),
            };
            let _ = fs::remove_dir_all(&folder);
            result
        }
    }
}

/// Whether this is a signature of `list`, by the owner of the public key.
pub fn verify(public: &[u8], list: &[u8], signature: &[u8]) -> bool {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("drip-verify-{}-{count}", process::id()));
    // `openssl` wants the key and the signature as files. Neither is a secret. A folder that is there already isn't ours.
    if DirBuilder::new().mode(0o700).create(&folder).is_err() {
        return false;
    }
    let (key, sig) = (folder.join("key"), folder.join("signature"));
    let write = |path: &Path, bytes: &[u8]| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
            .write_all(bytes)
    };
    let written = write(&key, public).and_then(|()| write(&sig, signature));
    let mut command = Command::new("openssl");
    command
        .args(["dgst", "-sha256", "-keyform", "DER", "-verify"])
        .arg(&key);
    command.arg("-signature").arg(&sig);
    let good = written.is_ok() && run(&mut command, list).is_ok();
    let _ = fs::remove_dir_all(&folder);
    good
}

fn run(command: &mut Command, input: &[u8]) -> Result<Vec<u8>, String> {
    let command = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("openssl can't be started: {error}"))?;
    let mut stdin = child.stdin.take().expect("it was asked for");
    // It may stop before it has read everything, and then says why itself. Its answers are short, so nothing waits here.
    let _ = stdin.write_all(input);
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|error| format!("openssl: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "openssl: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Runs a command with secret bytes on stdin, zeroizing the buffer right after writing.
fn run_secret(command: &mut Command, input: &mut [u8]) -> Result<Vec<u8>, String> {
    let command = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let spawn = command.spawn();
    let mut child = match spawn {
        Ok(child) => child,
        Err(error) => {
            zeroize(input);
            return Err(format!("openssl can't be started: {error}"));
        }
    };
    let mut stdin = child.stdin.take().expect("it was asked for");
    let _ = stdin.write_all(input);
    drop(stdin);
    zeroize(input);
    let output = child
        .wait_with_output()
        .map_err(|error| format!("openssl: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err("openssl failed".into())
    }
}
