//! Passphrase handling and `/dev/tty` prompting without `unsafe`.
//!
//! Secrets never derive `Debug` or `Display` and are overwritten with zeros on drop.

use std::fs::OpenOptions;
use std::io::{IsTerminal, stdin};
use std::process::{Command, Stdio};
use std::sync::atomic::{Ordering, compiler_fence};

/// Minimum length of a new signing key passphrase in characters. The `openssl` of macOS slows each guess down 300 times less than
/// OpenSSL 3 does, and four more characters make up for more than that.
pub const MIN_PASSPHRASE: usize = 12;

/// Reads one line from `/dev/tty` with echo off, restoring terminal settings on exit or signal.
const READ_TTY: &str = "\
set -eu
unset line
old=$(stty -g </dev/tty)
restore() { stty \"$old\" </dev/tty 2>/dev/null || true; }
trap 'restore; exit 130' INT TERM HUP
trap 'restore' EXIT
stty -echo </dev/tty
printf '%s' \"$1\" >/dev/tty
IFS= read -r line </dev/tty || exit 1
printf '\\n' >/dev/tty
printf '%s' \"$line\"
";

/// A passphrase held in memory only as long as needed. Never derives `Debug` or `Display`.
pub struct Secret {
    bytes: Vec<u8>,
}

impl Secret {
    /// Validates a passphrase for creating or protecting a key.
    pub fn new_checked(text: String) -> Result<Self, String> {
        if text.is_empty() {
            return Err("A passphrase can't be empty".into());
        }
        // OpenSSL reads a line in a fixed buffer. Never use a shortened passphrase.
        if text.len() > 1023 {
            return Err("A passphrase can have at most 1023 bytes".into());
        }
        if text.contains('\n') || text.contains('\r') || text.contains('\0') {
            return Err("A passphrase has to be one line".into());
        }
        if text.chars().count() < MIN_PASSPHRASE {
            return Err(format!(
                "Use a passphrase of at least {MIN_PASSPHRASE} characters"
            ));
        }
        Ok(Secret {
            bytes: text.into_bytes(),
        })
    }

    /// Wraps a passphrase entered to unlock an existing key.
    pub fn existing(text: String) -> Result<Self, String> {
        // OpenSSL reads a line in a fixed buffer. Never use a shortened passphrase.
        if text.len() > 1023 {
            return Err("A passphrase can have at most 1023 bytes".into());
        }
        if text.contains('\n') || text.contains('\r') || text.contains('\0') {
            return Err("A passphrase has to be one line".into());
        }
        Ok(Secret {
            bytes: text.into_bytes(),
        })
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn clone_secret(&self) -> Self {
        Secret {
            bytes: self.bytes.clone(),
        }
    }

    pub(crate) fn eq_secret(&self, other: &Secret) -> bool {
        self.bytes == other.bytes
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        zeroize(&mut self.bytes);
    }
}

pub(crate) fn zeroize(bytes: &mut [u8]) {
    for byte in bytes {
        *byte = 0;
    }
    compiler_fence(Ordering::SeqCst);
}

/// Whether an interactive terminal is attached (neither a pipe nor a headless build machine).
pub fn has_tty() -> bool {
    stdin().is_terminal()
        && OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .is_ok()
}

/// Prompts once on `/dev/tty` with echo turned off, restoring terminal settings on any exit or Ctrl-C.
pub fn read_tty(prompt: &str) -> Result<String, String> {
    let mut output = Command::new("/bin/sh")
        .args(["-c", READ_TTY, "_", prompt])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("can't ask for a passphrase: {error}"))?;
    if !output.status.success() {
        zeroize(&mut output.stdout);
        return if output.status.code() == Some(130) {
            Err("Stopped".into())
        } else {
            Err("Passphrase input was cut off".into())
        };
    }
    // A pty may deliver `\r` before `\n`; strip only a single trailing `\r` and keep spaces intact.
    if output.stdout.last() == Some(&b'\r') {
        output.stdout.pop();
    }
    match String::from_utf8(output.stdout) {
        Ok(text) => Ok(text),
        Err(error) => {
            let mut raw = error.into_bytes();
            zeroize(&mut raw);
            Err("A passphrase has to be UTF-8".into())
        }
    }
}

/// Prompts twice for a new passphrase, checking length and that both entries match.
pub fn ask_new(
    label: &str,
    ask: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<Secret, String> {
    let first = Secret::new_checked(ask(&format!("Passphrase for {label}: "))?)?;
    let second = Secret::existing(ask(&format!("Confirm passphrase for {label}: "))?)?;
    if !first.eq_secret(&second) {
        return Err("The two passphrases don't match".into());
    }
    Ok(first)
}
