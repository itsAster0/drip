//! Files for phones, packed with `gzip`. Like `curl` it's a program of its own that every computer has, so the server needs no crate for it.

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;

/// So many files stay packed in memory: the newest release for each kind of app build, and a few before it.
const KEPT: usize = 8;

/// What was packed, by the name of the file, which is the hash of what is in it. `None` is one that isn't smaller or couldn't be packed, so
/// nobody tries it again.
#[derive(Default)]
pub struct Packed(Mutex<Vec<(String, Option<Vec<u8>>)>>);

impl Packed {
    /// The packed file. `read` gives the plain one, and is only asked for one that isn't kept. `told` hears why it can't be packed.
    ///
    /// Those who come at the same time wait here, so a new release is packed once and not for each phone.
    pub fn get<E>(
        &self,
        name: &str,
        read: impl FnOnce() -> Result<Vec<u8>, E>,
        told: impl FnOnce(&str),
    ) -> Result<Result<Vec<u8>, Vec<u8>>, E> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = kept.iter().position(|it| it.0 == name) {
            let one = kept.remove(at);
            let packed = one.1.clone();
            kept.push(one);
            drop(kept);
            return match packed {
                Some(packed) => Ok(Ok(packed)),
                None => read().map(Err),
            };
        }
        let plain = read()?;
        let packed = match gzip(&plain) {
            Ok(packed) => Some(packed).filter(|it| it.len() < plain.len()),
            Err(why) => {
                told(&format!("`gzip` didn't pack files/{name}: {why}"));
                None
            }
        };
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((name.into(), packed.clone()));
        Ok(packed.ok_or(plain))
    }
}

fn gzip(plain: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = Command::new("gzip")
        .args(["-9", "-c"])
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
