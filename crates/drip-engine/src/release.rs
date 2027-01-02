//! Updates from the network. `docs/release.md` has the format, the order of the steps and what an attacker can do.
//!
//! [`List`] says what a release or an app build is, [`accept`] decides whether a build takes a release, and [`Releases`]
//! keeps them on the phone. The developer's computer uses the first two as well, in the crate `drip-release`.

pub mod answer;
mod compare;
mod download;
mod etags;
mod list;
pub mod patch;
mod rule;
mod sha256;
mod state;
mod store;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io::{self, ErrorKind};

pub use compare::{Lack, lacks, saved_changes};
pub use download::{
    Channels, Download, Next, Want, file_path, is_in, is_in_by, list_path, packed_file_path,
};
pub use list::{
    AirAsset, Feature, Field, File, Key, Kind, List, Look, MAX_AIR_ASSET, MAX_AIR_ASSET_PIXELS,
    MAX_AIR_ASSET_SIDE, MAX_AIR_ASSETS, MAX_AIR_ASSETS_TOTAL, MAX_DATA_BYTES, Shape, Type, WayBack,
    Weight, is_air_asset_path,
};
pub use rule::{
    Fact, Facts, MAX_RULE, NEXT_HEAD, Rule, VersionRange, decode_next, encode_next, is_channel,
    is_slug, preview_slug,
};
pub use sha256::{Name, ROUNDS, hash_with, plain, sha256};
pub use state::{Phase, RUN_LEN, Run};
pub use store::{LastExit, Ready, Release, Releases, StartInfo};

/// The most bytes of a list.
pub const MAX_LIST: usize = 256 << 10;
/// The most files of a release.
pub const MAX_FILES: usize = 1000;
/// The most bytes of one file.
pub const MAX_FILE: u32 = 16 << 20;
/// The most bytes of all files together.
pub const MAX_RELEASE: u64 = 32 << 20;
/// The most bytes of a signature. ECDSA with P-256 never needs more, written as DER.
pub const MAX_SIGNATURE: usize = 72;

/// Whether the owner of a public key signed a list. Gets the key, the list and the signature, and the phone answers with its
/// own ECDSA.
pub type Verify = dyn Fn(&[u8], &[u8], &[u8]) -> bool + Send;

/// Which of the app's two keys made a signature.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Signer {
    /// Signs every release.
    First,
    /// Only puts a new first key in the place of one that was lost or stolen.
    Second,
}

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
    /// The first key isn't the one that counts on this phone, or the second one signed something that replaces no key.
    Key,
    /// It's for builds with this short name.
    OtherBuild(String),
    /// It's the way back from a release that isn't on this phone.
    NotFrom(u64),
    /// It belongs to a preview that this phone hasn't joined, or the server of a preview gave something else.
    OtherPreview(Option<String>),
    /// It was undone here: its first screen never came, or it kept crashing.
    Failed,
    /// The phone has it already.
    Here,
    /// This build can't do what the release uses.
    Lacks(Vec<Lack>),
    /// Values that are saved on this phone wouldn't fit.
    Saved(Vec<String>),
    /// No list that was offered has this file, or the phone has it already.
    NotWanted,
    /// All bytes of a file came, and they aren't the ones that the list names.
    Damaged,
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
            Error::Key => write!(f, "the key of this release doesn't count here"),
            Error::OtherBuild(name) => write!(f, "this release is for the builds {name}"),
            Error::NotFrom(number) => {
                write!(
                    f,
                    "this is the way back from release {number}, which isn't here"
                )
            }
            Error::OtherPreview(Some(name)) => {
                write!(f, "this release is only for the preview {name}")
            }
            Error::OtherPreview(None) => write!(f, "this release isn't for this preview"),
            Error::Failed => write!(f, "this release was tried here and didn't work"),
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
            Error::Damaged => write!(f, "a file came with wrong bytes"),
            Error::Missing(count) => write!(f, "{count} files haven't come yet"),
            // `Server.kt` looks for these words, and for those of `Failed`.
            Error::Disk(ErrorKind::StorageFull) => write!(f, "there is no space left"),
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
pub fn open(
    signed: &[u8],
    first: &[u8],
    second: &[u8],
    verify: &Verify,
) -> Result<(Signer, Name, List), Error> {
    open_with(signed, first, second, verify, List::decode)
}

fn open_with(
    signed: &[u8],
    first: &[u8],
    second: &[u8],
    verify: &Verify,
    read: impl FnOnce(&[u8]) -> Result<List, &'static str>,
) -> Result<(Signer, Name, List), Error> {
    let (length, rest) = signed.split_first_chunk().ok_or(Error::Signature)?;
    let length = u32::from_le_bytes(*length) as usize;
    if length > MAX_SIGNATURE || length > rest.len() {
        return Err(Error::Signature);
    }
    let (signature, bytes) = rest.split_at(length);
    if bytes.len() > MAX_LIST {
        return Err(Error::List("it's too large"));
    }
    let signer = if verify(first, bytes, signature) {
        Signer::First
    } else if verify(second, bytes, signature) {
        Signer::Second
    } else {
        return Err(Error::Signature);
    };
    let list = read(bytes).map_err(Error::List)?;
    Ok((signer, sha256(bytes), list))
}

/// Whether the build that `inside` describes takes a release from the network, when `running` is what it runs now and
/// `key` is the first key that counts there.
pub fn accept(
    inside: &List,
    running: &List,
    key: &Key,
    signer: Signer,
    release: &List,
) -> Result<(), Error> {
    let before = match signer {
        Signer::First if release.key == *key => running,
        // What runs now may be from a thief, who could say anything about saved values to keep this one away.
        Signer::Second if release.key.turn > key.turn => inside,
        _ => return Err(Error::Key),
    };
    can_run(inside, release)?;
    if release.made_for != inside.short_name() {
        return Err(Error::OtherBuild(release.made_for.clone()));
    }
    let changes = saved_changes(before, release);
    if !changes.is_empty() {
        return Err(Error::Saved(changes));
    }
    Ok(())
}

/// Whether the release is for this app, newer than what is inside it, and uses nothing that the build lacks.
fn can_run(inside: &List, release: &List) -> Result<(), Error> {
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
    Ok(())
}

#[cfg(test)]
mod patch_tests;
#[cfg(test)]
mod way_back_tests;
