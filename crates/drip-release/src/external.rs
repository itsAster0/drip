//! External signing commands (`--sign-cmd` / `DRIP_SIGN_CMD` and `--sign-second-cmd` /
//! `DRIP_SIGN_SECOND_CMD`).
//!
//! Commands come only from CLI flags or the process environment, never from any file in the
//! project. Output is bounded to [`MAX_SIGNATURE`] bytes, error text is sanitized, and slow
//! hardware touches print a waiting notice after 5 seconds without timing out.

use std::env;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use drip_engine::release::{MAX_SIGNATURE, sha256};

/// Maximum stderr bytes captured from an external signing command.
const MAX_STDERR: usize = 4096;
/// How long to wait before telling the user we are still waiting on the signing command.
const WAIT_NOTICE: Duration = Duration::from_secs(5);

/// What is being signed, passed to the external command in `DRIP_SIGN_KIND`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SignKind {
    List,
    Revert,
    Slip,
    Permission,
}

impl SignKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SignKind::List => "list",
            SignKind::Revert => "revert",
            SignKind::Slip => "slip",
            SignKind::Permission => "permission",
        }
    }
}

/// Which of the app's two keys is asked to sign, passed in `DRIP_SIGN_KEY`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SignKey {
    First,
    Second,
}

impl SignKey {
    pub fn as_str(self) -> &'static str {
        match self {
            SignKey::First => "first",
            SignKey::Second => "second",
        }
    }
}

/// External signing commands from CLI flags or the process environment (never from project files).
#[derive(Clone, Default, Debug)]
pub struct SignerConfig {
    pub first_cmd: Option<String>,
    pub second_cmd: Option<String>,
    /// True when `--sign-second-cmd` was passed explicitly on the command line.
    pub second_explicit: bool,
    /// Optional override for the 5-second wait notice delay (for tests).
    pub wait_notice_after: Option<Duration>,
}

impl SignerConfig {
    /// Builds signing config with precedence: CLI flag > process env > local key file.
    pub fn from_cli(
        first_flag: Option<String>,
        second_flag: Option<String>,
    ) -> Result<Self, String> {
        let second_explicit = second_flag.is_some();
        let first_cmd = match first_flag {
            Some(cmd) => Some(non_empty("--sign-cmd", cmd)?),
            None => match env::var("DRIP_SIGN_CMD") {
                Ok(cmd) => Some(non_empty("DRIP_SIGN_CMD", cmd)?),
                Err(_) => None,
            },
        };
        let second_cmd = match second_flag {
            Some(cmd) => Some(non_empty("--sign-second-cmd", cmd)?),
            None => match env::var("DRIP_SIGN_SECOND_CMD") {
                Ok(cmd) => Some(non_empty("DRIP_SIGN_SECOND_CMD", cmd)?),
                Err(_) => None,
            },
        };
        Ok(SignerConfig {
            first_cmd,
            second_cmd,
            second_explicit,
            wait_notice_after: None,
        })
    }

    /// Reads only `DRIP_SIGN_CMD` and `DRIP_SIGN_SECOND_CMD` from the process environment.
    pub fn from_env() -> Result<Self, String> {
        Self::from_cli(None, None)
    }
}

fn non_empty(name: &str, cmd: String) -> Result<String, String> {
    if cmd.trim().is_empty() {
        return Err(format!("`{name}` can't be empty"));
    }
    Ok(cmd)
}

/// Runs `cmd` via `/bin/sh -c`, passing raw `bytes` on stdin and metadata in `DRIP_SIGN_*` env
/// vars, returning the raw DER signature (1..=72 bytes).
pub(crate) fn sign_with_command(
    cmd: &str,
    kind: SignKind,
    app: &str,
    key: SignKey,
    bytes: &[u8],
    notice_after: Option<Duration>,
) -> Result<Vec<u8>, String> {
    let digest = sha256(bytes).to_string();
    let mut child = Command::new("/bin/sh")
        .args(["-c", cmd])
        .env("DRIP_SIGN_KIND", kind.as_str())
        .env("DRIP_SIGN_APP", app)
        .env("DRIP_SIGN_KEY", key.as_str())
        .env("DRIP_SIGN_SHA256", &digest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("The signing command can't be started: {error}"))?;

    let mut stdin = child.stdin.take().expect("stdin was piped");
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let mut stderr = child.stderr.take().expect("stderr was piped");

    let payload = bytes.to_vec();
    let stdin_thread = thread::spawn(move || {
        // The command may use `DRIP_SIGN_SHA256` without reading stdin; ignore BrokenPipe.
        let _ = stdin.write_all(&payload);
    });

    let oversized = Arc::new(AtomicBool::new(false));
    let too_big = oversized.clone();
    let stdout_thread = thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 128];
        while out.len() <= MAX_SIGNATURE {
            match stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let take = n.min(MAX_SIGNATURE + 1 - out.len());
                    out.extend_from_slice(&buf[..take]);
                    if out.len() > MAX_SIGNATURE {
                        too_big.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        }
        out
    });

    let stderr_thread = thread::spawn(move || {
        let mut err = Vec::new();
        let _ = stderr
            .by_ref()
            .take(MAX_STDERR as u64)
            .read_to_end(&mut err);
        err
    });

    let started = Instant::now();
    let wait_for = notice_after.unwrap_or(WAIT_NOTICE);
    let mut noticed = false;
    let status = loop {
        if oversized.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdin_thread.join();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(format!(
                "The signing command wrote more than {MAX_SIGNATURE} bytes"
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if !noticed && started.elapsed() >= wait_for {
                    noticed = true;
                    eprintln!(
                        "Waiting for the signing command to sign {} for {} (touch your security key if it asks)...",
                        kind.as_str(),
                        app
                    );
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdin_thread.join();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err(format!("The signing command failed: {error}"));
            }
        }
    };

    let _ = stdin_thread.join();
    let out = stdout_thread.join().unwrap_or_default();
    let err = stderr_thread.join().unwrap_or_default();

    if out.len() > MAX_SIGNATURE {
        return Err(format!(
            "The signing command wrote more than {MAX_SIGNATURE} bytes"
        ));
    }
    if !status.success() {
        let message = clean_error(&err);
        return if message.is_empty() {
            match status.code() {
                Some(code) => Err(format!("The signing command failed with exit code {code}")),
                None => Err("The signing command was stopped".into()),
            }
        } else {
            Err(format!("The signing command failed: {message}"))
        };
    }
    if out.is_empty() {
        return Err("The signing command wrote no signature".into());
    }
    Ok(out)
}

/// Strips ANSI CSI/OSC escape sequences and all control characters, returning trimmed text.
pub fn clean_error(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len().min(512));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\x07' {
                            break;
                        }
                        if next == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        if matches!(c, '\n' | '\r' | '\t') {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        if c.is_control() {
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}
