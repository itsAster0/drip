//! Files for phones, packed once with `gzip`. Like `curl` it's a program of its own that every computer has, so the server needs no crate.

use std::io::{self, ErrorKind, Read, Write};
use std::process::{Command, Stdio};
use std::thread;

/// Packs `plain` with `gzip -9 -n -c` (`-n` omits filename and timestamp for reproducible bytes).
/// Returns `Ok(None)` when packing does not make the file smaller.
pub fn pack(plain: &[u8]) -> io::Result<Option<Vec<u8>>> {
    let packed = gzip(plain)?;
    Ok((packed.len() < plain.len()).then_some(packed))
}

/// Compresses `plain` with `gzip -9 -n -c`.
pub fn gzip(plain: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = Command::new("gzip")
        .args(["-9", "-n", "-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = child.stdin.take().expect("it was asked for");
    let mut output = child.stdout.take().expect("it was asked for");
    let mut packed = vec![];
    // It writes before it has read everything, so both go on at once.
    let (written, read) = thread::scope(|scope| {
        let written = scope.spawn(move || input.write_all(plain));
        let read = output.read_to_end(&mut packed);
        (written.join().expect("writing doesn't panic"), read)
    });
    let ended = child.wait()?;
    written.and(read)?;
    if !ended.success() {
        return Err(io::Error::other(ended.to_string()));
    }
    Ok(packed)
}

/// Unpacks `packed` with `gzip -d -c`, refusing any output larger than `most` bytes.
pub fn gunzip(packed: &[u8], most: usize) -> io::Result<Vec<u8>> {
    let mut child = Command::new("gzip")
        .args(["-d", "-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = child.stdin.take().expect("it was asked for");
    let output = child.stdout.take().expect("it was asked for");
    let mut plain = vec![];
    let (written, read) = thread::scope(|scope| {
        let written = scope.spawn(move || input.write_all(packed));
        let mut bounded = output.take(most as u64 + 1);
        let read = bounded.read_to_end(&mut plain);
        drop(bounded);
        if plain.len() > most {
            let _ = child.kill();
        }
        (written.join().expect("writing doesn't panic"), read)
    });
    let ended = child.wait()?;
    read?;
    if plain.len() > most {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "unpacked file exceeds size limit",
        ));
    }
    if !ended.success() {
        return Err(io::Error::new(ErrorKind::InvalidData, ended.to_string()));
    }
    written?;
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_is_reproducible_and_gunzip_enforces_limit() {
        let plain = b"drip module bytes ".repeat(200);
        let first = pack(&plain).unwrap().unwrap();
        let second = pack(&plain).unwrap().unwrap();
        assert_eq!(first, second, "-n must omit timestamp and filename");
        assert!(first.len() < plain.len());
        assert_eq!(gunzip(&first, plain.len()).unwrap(), plain);
        // One byte over the limit must fail without reading more.
        let err = gunzip(&first, plain.len() - 1).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
        // Corrupt bytes fail cleanly.
        assert!(gunzip(b"not gzip", 1024).is_err());
        // Tiny incompressible input returns None from `pack`.
        assert_eq!(pack(b"ab").unwrap(), None);
    }
}
