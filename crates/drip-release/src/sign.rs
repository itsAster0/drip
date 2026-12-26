//! Signatures by `openssl`, which runs as a program of its own. The key never comes into this one.

use std::fs::{self, DirBuilder};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use drip_engine::release::join;

/// How every public key with P-256 starts, as X.509 writes it. The point follows, with 64 bytes.
const P256: [u8; 27] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
];

/// The folder `.keys` of a project. A key is never read from or written to another place.
pub struct Keys {
    folder: PathBuf,
}

impl Keys {
    pub fn new(project: &Path) -> Self {
        Keys {
            folder: project.join(".keys"),
        }
    }

    /// Whether there is a key to sign with.
    pub fn has_first(&self) -> bool {
        self.first().exists()
    }

    /// Where the private half of the first key is.
    pub(crate) fn first(&self) -> PathBuf {
        self.folder.join("release.pem")
    }

    /// The public half of the second key. It stays here when the private one goes.
    fn second(&self) -> PathBuf {
        self.folder.join("second.der")
    }

    /// Makes both keys, and says what to do with the second one. Never replaces a key, because the apps in the store only
    /// know those they came with.
    pub fn make(&self) -> Result<String, String> {
        let private = self.folder.join("second.pem");
        for path in [&self.first(), &private, &self.second()] {
            free(path)?;
        }
        let mut folder = DirBuilder::new();
        let made = folder.recursive(true).mode(0o700).create(&self.folder);
        // The folder hides itself from git, also in a project that forgot to.
        let made = made.and_then(|()| fs::write(self.folder.join(".gitignore"), "*\n"));
        made.map_err(|error| format!("{}: {error}", self.folder.display()))?;
        generate(&self.first())?;
        generate(&private)?;
        let written = fs::write(self.second(), public(&private)?);
        written.map_err(|error| format!("{}: {error}", self.second().display()))?;
        Ok(format!(
            "{} signs every release.\n\
             {} is for the day when that one is lost or stolen. It belongs away from this computer: move it to two \
             places that aren't online, such as two USB sticks. Whoever has it can take over every app.",
            self.first().display(),
            private.display()
        ))
    }

    /// Makes the keys of a new app. When only the first one is gone, because it was lost or stolen, it makes that one anew.
    pub fn make_missing(&self) -> Result<String, String> {
        if self.first().exists() || !self.second().exists() {
            return self.make();
        }
        self.make_first()?;
        Ok(format!(
            "{} is a new one. The phones only take it after a release that is signed with the second key, so give its file \
             to `drip release` the next time: `drip release app.drip AndroidManifest.xml second.pem`.",
            self.first().display()
        ))
    }

    /// Makes a new first key, after the old one was lost or stolen. What is left of the old one has to be moved away before.
    pub fn make_first(&self) -> Result<(), String> {
        free(&self.first())?;
        generate(&self.first())
    }

    /// These bytes with a signature before them, as a list is sent. With the file of the second key, that one signs.
    pub fn signed(&self, second: Option<&Path>, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let signature = sign(second.unwrap_or(&self.first()), bytes)?;
        Ok(join(&signature, bytes))
    }

    /// The public half of the first key, which goes into the list of each app build: X.509 as DER, which Android's
    /// `KeyFactory` reads.
    pub fn first_public(&self) -> Result<Vec<u8>, String> {
        public(&self.first())
    }

    /// An offline builder can put the first public key in the APK without having either private key.
    pub fn build_public(&self) -> Result<Option<Vec<u8>>, String> {
        let path = self.folder.join("release.der");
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
}

fn free(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} is there already", path.display()));
    }
    Ok(())
}

fn generate(path: &Path) -> Result<(), String> {
    let mut command = Command::new("openssl");
    command.args([
        "ecparam",
        "-name",
        "prime256v1",
        "-genkey",
        "-noout",
        "-out",
    ]);
    run(command.arg(path), &[]).map(|_| ())
}

fn public(private: &Path) -> Result<Vec<u8>, String> {
    let mut command = Command::new("openssl");
    command.arg("ec").arg("-in").arg(private);
    is_p256(run(command.args(["-pubout", "-outform", "DER"]), &[])?)
}

fn is_p256(key: Vec<u8>) -> Result<Vec<u8>, String> {
    if !key.starts_with(&P256) || key.len() != P256.len() + 64 {
        return Err("the key isn't one for P-256".into());
    }
    Ok(key)
}

pub(crate) fn sign(private: &Path, list: &[u8]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("openssl");
    command.args(["dgst", "-sha256", "-sign"]).arg(private);
    run(&mut command, list)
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
    let written = fs::write(&key, public).and_then(|()| fs::write(&sig, signature));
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
