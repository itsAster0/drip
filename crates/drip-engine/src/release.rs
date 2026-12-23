//! Updates from the network. `docs/release.md` has the format, the order of the steps and what an attacker can do.
//!
//! [`List`] says what a release or an app build is, [`accept`] decides whether a build takes a release, and [`Releases`]
//! keeps them on the phone. The developer's computer uses the first two as well, in the crate `drip-release`.

mod compare;
mod list;
mod sha256;
mod state;
mod store;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io::{self, ErrorKind};

pub use compare::{Lack, lacks, saved_changes};
pub use list::{Feature, Field, File, Kind, List, Look, Shape, Type};
pub use sha256::{Name, sha256};
pub use store::{Release, Releases};

/// The most bytes of a list.
pub const MAX_LIST: usize = 256 << 10;
/// The most files of a release.
pub const MAX_FILES: usize = 1000;
/// The most bytes of one file.
pub const MAX_FILE: u32 = 4 << 20;
/// The most bytes of all files together.
pub const MAX_RELEASE: u64 = 16 << 20;
/// The most bytes of a signature. ECDSA with P-256 never needs more, written as DER.
pub const MAX_SIGNATURE: usize = 72;

/// Whether the second bytes are a signature of the first ones. The phone answers this with its own ECDSA.
pub type Verify = dyn Fn(&[u8], &[u8]) -> bool + Send;

/// Why the phone doesn't take something.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// Nobody with the key signed this.
    Signature,
    /// The bytes aren't a list.
    List(&'static str),
    OtherApp(String),
    /// The phone has a newer one, or the app itself holds this one or a newer one.
    Older {
        offered: u64,
        has: u64,
    },
    /// It was started once and its first screen never came.
    Failed,
    /// The phone has it already.
    Here,
    /// This build can't do what the release uses.
    Lacks(Vec<Lack>),
    /// Values that are saved on this phone wouldn't fit.
    Saved(Vec<String>),
    /// No list that was offered has this file, or the phone has it already.
    NotWanted,
    /// This many files haven't come yet.
    Missing(usize),
    /// `StorageFull` when the phone has no space left.
    Disk(ErrorKind),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Disk(error.kind())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Signature => write!(f, "the signature is wrong"),
            Error::List(why) => write!(f, "the list can't be read: {why}"),
            Error::OtherApp(app) => write!(f, "this release is for the app {app}"),
            Error::Older { offered, has } => {
                write!(f, "release {offered} is too old, because {has} is here")
            }
            Error::Failed => write!(
                f,
                "this release was tried and never showed its first screen"
            ),
            Error::Here => write!(f, "this release is here already"),
            Error::Lacks(lacks) => {
                write!(f, "this app build can't run it: ")?;
                for (at, lack) in lacks.iter().enumerate() {
                    write!(f, "{}{lack}", if at == 0 { "" } else { ", " })?;
                }
                Ok(())
            }
            Error::Saved(why) => write!(f, "saved values wouldn't fit: {}", why.join(", ")),
            Error::NotWanted => write!(f, "no release needs this file"),
            Error::Missing(count) => write!(f, "{count} files haven't come yet"),
            Error::Disk(kind) => write!(f, "the release can't be read or written: {kind}"),
        }
    }
}

impl std::error::Error for Error {}

/// A list with its signature, as it's sent and kept: the signature's length as `u32`, the signature, the list.
pub fn join(signature: &[u8], list: &[u8]) -> Vec<u8> {
    let length = (signature.len() as u32).to_le_bytes();
    [&length, signature, list].concat()
}

/// Reads a signed list. Nothing of the list is looked at before its signature is right. The name is that of the list
/// alone, because anyone can make a second valid signature from the first one.
pub fn open(signed: &[u8], verify: &Verify) -> Result<(Name, List), Error> {
    let (length, rest) = signed.split_first_chunk().ok_or(Error::Signature)?;
    let length = u32::from_le_bytes(*length) as usize;
    if length > MAX_SIGNATURE || length > rest.len() {
        return Err(Error::Signature);
    }
    let (signature, bytes) = rest.split_at(length);
    if bytes.len() > MAX_LIST {
        return Err(Error::List("it's too large"));
    }
    if !verify(bytes, signature) {
        return Err(Error::Signature);
    }
    let list = List::decode(bytes).map_err(Error::List)?;
    Ok((sha256(bytes), list))
}

/// Whether the build that `inside` describes can take `release`, when `running` is what it runs now.
pub fn accept(inside: &List, running: &List, release: &List) -> Result<(), Error> {
    if release.app != inside.app {
        return Err(Error::OtherApp(release.app.clone()));
    }
    if release.number <= inside.number {
        return Err(Error::Older {
            offered: release.number,
            has: inside.number,
        });
    }
    let lacks = lacks(inside, release);
    if !lacks.is_empty() {
        return Err(Error::Lacks(lacks));
    }
    let changes = saved_changes(running, release);
    if !changes.is_empty() {
        return Err(Error::Saved(changes));
    }
    Ok(())
}
