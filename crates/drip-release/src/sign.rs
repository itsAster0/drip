//! Signatures by `openssl`, which runs as a program of its own. The key never comes into this one.

use std::fs::{self, DirBuilder};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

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

    fn key(&self) -> PathBuf {
        self.folder.join("release.pem")
    }

    /// Makes the key for signing. Never replaces one, because the apps in the store only know the one they came with.
    pub fn make(&self) -> Result<(), String> {
        if self.key().exists() {
            return Err(format!("{} is there already", self.key().display()));
        }
        let mut folder = DirBuilder::new();
        let made = folder.recursive(true).mode(0o700).create(&self.folder);
        // The folder hides itself from git, also in a project that forgot to.
        let made = made.and_then(|()| fs::write(self.folder.join(".gitignore"), "*\n"));
        made.map_err(|error| format!("{}: {error}", self.folder.display()))?;
        let mut command = Command::new("openssl");
        command.args([
            "ecparam",
            "-name",
            "prime256v1",
            "-genkey",
            "-noout",
            "-out",
        ]);
        run(command.arg(self.key()), &[]).map(|_| ())
    }

    /// The public half, which goes into the app: X.509 as DER, which Android's `KeyFactory` reads.
    pub fn public(&self) -> Result<Vec<u8>, String> {
        let mut command = Command::new("openssl");
        command.arg("ec").arg("-in").arg(self.key());
        let key = run(command.args(["-pubout", "-outform", "DER"]), &[])?;
        if !key.starts_with(&P256) || key.len() != P256.len() + 64 {
            return Err("the key isn't one for P-256".into());
        }
        Ok(key)
    }

    pub(crate) fn sign(&self, list: &[u8]) -> Result<Vec<u8>, String> {
        let mut command = Command::new("openssl");
        command.args(["dgst", "-sha256", "-sign"]).arg(self.key());
        run(&mut command, list)
    }
}

/// Whether this is a signature of `list`, by the owner of the public key.
pub(crate) fn verify(public: &[u8], list: &[u8], signature: &[u8]) -> bool {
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
