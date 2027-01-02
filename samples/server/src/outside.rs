//! Shared pieces of the three parts that speak to a backend beside the server.
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use drip_engine::release::sha256;
use drip_server_core::Json;

use crate::curl::{Aside, basics, curl};

/// The most bytes of any answer from outside.
pub(crate) const ANSWER_LIMIT: usize = 64 << 10;
/// How long the shared secret lives in the home folder of the server.
const SECRET_FILE: &str = "outside.key";
const SECRET_BYTES: usize = 32;

/// A signature for a request at Unix second `now` with these body bytes.
pub(crate) fn signature(secret: &[u8; SECRET_BYTES], now: u64, body: &[u8]) -> String {
    let mut data = format!("{now}.").into_bytes();
    data.extend_from_slice(body);
    format!("{now}.{}", hex(&hmac(secret, &data)))
}

fn hmac(key: &[u8; SECRET_BYTES], data: &[u8]) -> [u8; 32] {
    let mut inner_key = [0x36; 64];
    let mut outer_key = [0x5c; 64];
    for (at, byte) in key.iter().enumerate() {
        inner_key[at] ^= byte;
        outer_key[at] ^= byte;
    }
    let mut inner = inner_key.to_vec();
    inner.extend_from_slice(data);
    let first = sha256(&inner).0;
    let mut outer = outer_key.to_vec();
    outer.extend_from_slice(&first);
    sha256(&outer).0
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn read_secret(path: &Path) -> Result<Option<[u8; SECRET_BYTES]>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let about = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if about.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{} can be read by others on this computer\n  Fix: chmod 600 {}",
            path.display(),
            path.display()
        ));
    }
    let key: [u8; SECRET_BYTES] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("{} isn't {SECRET_BYTES} bytes", path.display()))?;
    Ok(Some(key))
}

/// The shared secret, made in the home folder with mode 0600 the first time it is needed.
pub(crate) fn secret(home: &Path) -> Result<[u8; SECRET_BYTES], String> {
    let path = home.join(SECRET_FILE);
    if let Some(key) = read_secret(&path)? {
        return Ok(key);
    }
    let mut key = [0u8; SECRET_BYTES];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut key))
        .map_err(|error| format!("/dev/urandom: {error}"))?;
    let temp_name = crate::random().map_err(|error| format!("/dev/urandom: {error}"))?;
    let temp = home.join(format!(".outside.{temp_name}.new"));
    let wrote = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(&key)?;
            file.sync_all()
        });
    if let Err(error) = wrote {
        let _ = fs::remove_file(&temp);
        return Err(format!("{}: {error}", temp.display()));
    }
    let linked = fs::hard_link(&temp, &path);
    let _ = fs::remove_file(&temp);
    match linked {
        Ok(()) => Ok(key),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => read_secret(&path)?
            .ok_or_else(|| format!("{} went away while it was made", path.display())),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// The command that shows the shared secret once, like `login` does.
pub(crate) fn command_secret(home: &Path) -> Result<(), String> {
    let key = secret(home)?;
    println!("{}", hex(&key));
    eprintln!(
        "This shows it each time. To make a new one, delete outside.key, start again, and put the new one into the backend"
    );
    Ok(())
}

/// A helper that keeps the secret and signs each request to one configured address.
pub(crate) struct Signer {
    home: PathBuf,
    key: Mutex<Option<[u8; SECRET_BYTES]>>,
}

impl Signer {
    pub(crate) fn new(home: &Path) -> Self {
        Self {
            home: home.into(),
            key: Mutex::new(None),
        }
    }

    pub(crate) fn key(&self) -> Result<[u8; SECRET_BYTES], String> {
        let mut cached = self.key.lock().unwrap_or_else(|it| it.into_inner());
        if let Some(key) = *cached {
            return Ok(key);
        }
        let key = secret(&self.home)?;
        *cached = Some(key);
        Ok(key)
    }

    /// One signed POST of JSON with a whole number of seconds, for the webhooks.
    pub(crate) fn post(
        &self,
        address: &str,
        body: &[u8],
        now: u64,
        wait: u64,
    ) -> Result<(u16, Vec<u8>), String> {
        self.post_for(address, body, now, wait as f64)
    }

    /// One signed POST of JSON, with at most 64 KiB of answer. Error text never contains a token,
    /// phone data, an answer or the secret.
    pub(crate) fn post_for(
        &self,
        address: &str,
        body: &[u8],
        now: u64,
        wait: f64,
    ) -> Result<(u16, Vec<u8>), String> {
        let key = self.key()?;
        let aside = Aside::new().map_err(|error| format!("the body can't be kept: {error}"))?;
        let mut config = basics(address, wait);
        config += &format!(
            "request = \"POST\"\nheader = \"Content-Type: application/json\"\nheader = \"Drip-Signature: {}\"\n",
            signature(&key, now, body)
        );
        config += &aside
            .body(body)
            .map_err(|error| format!("the body can't be kept: {error}"))?;
        config += &format!("url = \"{address}\"\n");
        let (status, answer) = curl(&config, ANSWER_LIMIT).map_err(|broken| broken.why)?;
        if answer.len() > ANSWER_LIMIT {
            return Err("the answer is too long".into());
        }
        Ok((status, answer))
    }
}

/// Reads a JSON object with exactly these fields, or says nothing.
pub(crate) fn fields(answer: &[u8], names: &[&str]) -> Option<BTreeMap<String, Json>> {
    let Some(Json::Object(map)) = Json::read(answer) else {
        return None;
    };
    if map.len() != names.len() || !names.iter().all(|name| map.contains_key(*name)) {
        return None;
    }
    Some(map)
}

pub(crate) fn text(map: &BTreeMap<String, Json>, name: &str) -> Option<String> {
    match map.get(name)? {
        Json::Text(text) => Some(text.clone()),
        _ => None,
    }
}

pub(crate) fn texts(map: &BTreeMap<String, Json>, name: &str) -> Option<Vec<String>> {
    let Json::Array(items) = map.get(name)? else {
        return None;
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json::Text(text) = item else {
            return None;
        };
        out.push(text.clone());
    }
    Some(out)
}

pub(crate) fn json(map: BTreeMap<String, Json>) -> Result<Vec<u8>, String> {
    Json::Object(map)
        .encode()
        .ok_or_else(|| "the request is too large".into())
}

#[cfg(test)]
mod tests;
