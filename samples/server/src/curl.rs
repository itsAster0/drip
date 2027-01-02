//! `curl` speaks HTTPS for the bucket and for `drip`, as `openssl` signs and `git` fetches: a program of its own that every computer has.

use std::fs::{self, DirBuilder};
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Why no whole answer came.
pub struct Broken {
    /// Nothing was sent, so surely nothing was done either.
    pub unsent: bool,
    pub why: String,
}

/// One request as `config` says, with the status and at most so many bytes of the answer.
///
/// The one argument that counts keeps it from reading `~/.curlrc`. All others go over its input, because everybody on this computer can read
/// the arguments of a program.
pub fn curl(config: &str, most: usize) -> Result<(u16, Vec<u8>), Broken> {
    let config = format!("{config}show-error\nwrite-out = \"\\n%{{http_code}}\"\n");
    let (mut out, broken_off) = run(&config, most);
    if let Some(broken) = broken_off {
        return Err(broken);
    }
    let end = out.iter().rposition(|it| *it == b'\n').unwrap_or(0);
    let status = String::from_utf8_lossy(&out[end..]).trim().parse();
    let status = status.map_err(|_| broken("`curl` said something unknown"))?;
    out.truncate(end);
    Ok((status, out))
}

/// Runs it, and gives what it wrote, also when something was wrong in the end. More than `most` bytes are wrong.
pub fn run(config: &str, most: usize) -> (Vec<u8>, Option<Broken>) {
    let child = Command::new("curl")
        .args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            let why = format!("`curl` can't be started: {error}");
            return (vec![], Some(Broken { unsent: true, why }));
        }
    };
    let mut input = child.stdin.take().expect("it was asked for");
    let written = input.write_all(format!("silent\n{config}").as_bytes());
    drop(input);
    let mut out = vec![];
    // The status comes after the answer.
    let read = child.stdout.take().expect("it was asked for");
    let read = read
        .take((most as u64).saturating_add(100))
        .read_to_end(&mut out);
    // It waits for somebody who reads the rest, and nobody does.
    if out.len() > most.saturating_add(10) {
        let _ = child.kill();
        let _ = child.wait();
        return (vec![], Some(broken("the answer is too long")));
    }
    let ended = match child.wait_with_output() {
        Ok(ended) if !ended.status.success() => ended,
        ended => {
            let io = written.and(read).and(ended);
            return (out, io.err().map(|error| broken(&error.to_string())));
        }
    };
    let why = format!("curl: ({})", ended.status.code().unwrap_or_default());
    // A proxy or the name wasn't found, or nobody was there.
    let unsent = matches!(ended.status.code(), Some(5..=7));
    (out, Some(Broken { unsent, why }))
}

fn broken(why: &str) -> Broken {
    Broken {
        unsent: false,
        why: why.into(),
    }
}

/// A folder that only this user can read, for as long as a request takes: `curl` reads what it sends from a file.
pub struct Aside(pub PathBuf);

impl Aside {
    pub fn new() -> io::Result<Self> {
        let name = format!("drip-{}", crate::random()?);
        let folder = std::env::temp_dir().join(name);
        DirBuilder::new().mode(0o700).create(&folder)?;
        Ok(Aside(folder))
    }

    /// The line that sends these bytes.
    pub fn body(&self, bytes: &[u8]) -> io::Result<String> {
        let path = self.0.join("body");
        fs::write(&path, bytes)?;
        Ok(format!("data-binary = \"@{}\"\n", path.display()))
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The rest after `http://` and a loopback host, or nothing.
fn local_host(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("http://")?;
    ["localhost", "127.0.0.1", "[::1]"]
        .into_iter()
        .find_map(|host| rest.strip_prefix(host))
}

/// Whether an Origin is a bare plain HTTP origin of this computer, with any port.
pub(crate) fn local_origin(origin: &str) -> bool {
    let Some(tail) = local_host(origin) else {
        return false;
    };
    if tail.is_empty() {
        return true;
    }
    let Some(port) = tail.strip_prefix(':') else {
        return false;
    };
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().is_ok()
}

/// `https`, or this very computer for tests. Gives it without a `/` at the end.
pub fn is_address(name: &str, text: &str) -> Result<String, String> {
    let text = text.trim_end_matches('/');
    let plain = |c: char| c.is_ascii_alphanumeric() || ".:/-_[]".contains(c);
    let host = |rest: &str| !rest.is_empty() && !rest.starts_with(['/', '-']);
    let far = text.strip_prefix("https://").is_some_and(host);
    let near = local_host(text).is_some_and(|tail| tail.is_empty() || tail.starts_with([':', '/']));
    if (far || near) && text.chars().all(plain) {
        return Ok(text.into());
    }
    Err(format!(
        "`{name}` is an address such as `https://{name}.example.com`"
    ))
}

/// The lines that every request has. `curl` itself would go from HTTPS to something else, or wait forever.
pub fn basics(address: &str, wait: f64) -> String {
    let kind = address.split(':').next().unwrap_or("https");
    format!(
        "proto = \"={kind}\"\nmax-time = {wait}\nconnect-timeout = {}\nheader = \"Expect:\"\nuser-agent = \"drip\"\n",
        wait.min(15.0)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_goes_far() {
        for good in [
            "https://releases.example.com",
            "https://example.com:8443/drip",
            "http://127.0.0.1:8087",
            "http://localhost",
        ] {
            assert_eq!(is_address("server", good).unwrap(), good);
        }
        assert_eq!(
            is_address("server", "https://a.com/").unwrap(),
            "https://a.com"
        );
        for bad in [
            "",
            "releases.example.com",
            "http://releases.example.com",
            "http://127.0.0.1.example.com",
            "http://localhost@a.com",
            "https://",
            "https://a.com\" --output x",
            "https://a.com?x",
            "file:///etc/passwd",
        ] {
            assert!(is_address("server", bad).is_err(), "{bad}");
        }
    }
}
