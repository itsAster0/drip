//! A patch is only another way to bring the bytes of a signed file.

#![forbid(unsafe_code)]

use super::{Error, File, MAX_FILE, Name, sha256};

const HEAD: &[u8] = b"DPAT\x01";
const WINDOW: usize = 16;

/// Where the plain patch is. The packed one has `.gz` after it.
pub fn path(from: Name, to: Name) -> String {
    format!("patches/{from}/{to}")
}

/// Makes a patch for two modules of at most `MAX_FILE` bytes. Gives nothing for larger inputs.
pub fn make(base: &[u8], target: &[u8]) -> Vec<u8> {
    if base.len().max(target.len()) > MAX_FILE as usize {
        return vec![];
    }
    let mut bytes = HEAD.to_vec();
    bytes.extend(sha256(base).0);
    bytes.extend(sha256(target).0);
    bytes.extend((target.len() as u32).to_le_bytes());

    // Keep one place per window hash, even for four megabytes of the same byte.
    // Prefer the first place so a run can be copied in one go.
    let mut places = vec![u32::MAX; 1 << 16];
    for (at, window) in base.windows(WINDOW).enumerate().rev() {
        places[slot(window)] = at as u32;
    }
    let mut start = 0;
    let mut at = 0;
    while at + WINDOW <= target.len() {
        let rest = &target[at..];
        let window = &rest[..WINDOW];
        let from = if base.get(at..at + WINDOW) == Some(window) {
            at
        } else {
            places[slot(window)] as usize
        };
        let Some(source) = base.get(from..).filter(|it| it.starts_with(window)) else {
            at += 1;
            continue;
        };
        // Only extend a match that we will consume. No search down a chain of collisions.
        let length = source
            .iter()
            .zip(rest)
            .take_while(|(one, other)| one == other)
            .count();
        insert(&mut bytes, &target[start..at]);
        bytes.push(0);
        bytes.extend((from as u32).to_le_bytes());
        bytes.extend((length as u32).to_le_bytes());
        at += length;
        start = at;
    }
    insert(&mut bytes, &target[start..]);
    bytes
}

fn slot(window: &[u8]) -> usize {
    let hash = window.iter().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(16777619)
    });
    (hash >> 16) as usize
}

fn insert(bytes: &mut Vec<u8>, literals: &[u8]) {
    if !literals.is_empty() {
        bytes.push(1);
        bytes.extend((literals.len() as u32).to_le_bytes());
        bytes.extend(literals);
    }
}

fn number(bytes: &mut &[u8]) -> Result<usize, Error> {
    let (first, rest) = bytes.split_first_chunk().ok_or(Error::Damaged)?;
    *bytes = rest;
    Ok(u32::from_le_bytes(*first) as usize)
}

/// Checks both hashes and reconstructs exactly the file named by the signed list.
/// Even a packed patch must be shorter than that file after unpacking.
pub fn apply(from: Name, base: &[u8], patch: &[u8], file: File) -> Result<Vec<u8>, Error> {
    let size = file.size as usize;
    if file.size > MAX_FILE || base.len() > MAX_FILE as usize || patch.len() >= size {
        return Err(Error::Damaged);
    }
    let mut rest = patch
        .strip_prefix(HEAD)
        .and_then(|it| it.strip_prefix(&from.0))
        .and_then(|it| it.strip_prefix(&file.name.0))
        .ok_or(Error::Damaged)?;
    if number(&mut rest)? != size || sha256(base) != from {
        return Err(Error::Damaged);
    }
    let mut result = Vec::new();
    result.try_reserve_exact(size).map_err(|_| Error::Damaged)?;
    while let Some((&kind, after)) = rest.split_first() {
        rest = after;
        let start = if kind == 0 { number(&mut rest)? } else { 0 };
        let length = number(&mut rest)?;
        if length == 0 || length > size - result.len() {
            return Err(Error::Damaged);
        }
        let piece = match kind {
            0 => base
                .get(start..)
                .and_then(|it| it.get(..length))
                .ok_or(Error::Damaged)?,
            1 => {
                let (piece, after) = rest.split_at_checked(length).ok_or(Error::Damaged)?;
                rest = after;
                piece
            }
            _ => return Err(Error::Damaged),
        };
        result.extend_from_slice(piece);
    }
    if result.len() != size || sha256(&result) != file.name {
        return Err(Error::Damaged);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::pretend::Rng;

    fn file(bytes: &[u8]) -> File {
        File {
            name: sha256(bytes),
            size: bytes.len() as u32,
        }
    }

    #[test]
    fn a_copy_cannot_wrap_or_fill_more_than_the_signed_file() {
        let base = [3; 512];
        let mut bytes = make(&base, &base);
        let target = file(&base);
        for (start, length) in [(u32::MAX, 10u32), (1, 512), (0, 0), (0, u32::MAX)] {
            bytes[74..78].copy_from_slice(&start.to_le_bytes());
            bytes[78..82].copy_from_slice(&length.to_le_bytes());
            assert_eq!(
                apply(target.name, &base, &bytes, target),
                Err(Error::Damaged)
            );
        }
        for extra in [
            &[0, 0, 0, 0, 0, 0, 0, 0, 0][..],
            &[1, 0, 0, 0, 0],
            &[2, 0, 0, 0, 0],
            &[1, 255, 255, 255, 255],
        ] {
            let mut bytes = make(&base, &base);
            bytes.splice(73..73, extra.iter().copied());
            assert!(apply(target.name, &base, &bytes, target).is_err());
        }
        let mut bomb = make(&base, &base);
        bomb.extend_from_within(73..);
        assert!(apply(target.name, &base, &bomb, target).is_err());
        bomb[69..73].fill(255);
        assert!(
            apply(
                target.name,
                &base,
                &bomb,
                File {
                    size: u32::MAX,
                    ..target
                }
            )
            .is_err()
        );
    }

    #[test]
    fn another_base_wrong_hash_bad_magic_trailing_bytes_and_every_cut_are_refused() {
        let base = [7; 512];
        let mut changed = base;
        changed[235] = 42;
        let target = file(&changed);
        let mut bytes = make(&base, &changed);
        let from = sha256(&base);
        assert_eq!(apply(from, &base, &bytes, target).unwrap(), changed);
        assert!(apply(from, &changed, &bytes, target).is_err());
        for end in 0..bytes.len() {
            assert!(apply(from, &base, &bytes[..end], target).is_err());
        }
        for at in [0, 4, 5, 37, 69, 73, 87] {
            bytes[at] ^= 1;
            assert!(apply(from, &base, &bytes, target).is_err());
            bytes[at] ^= 1;
        }
        bytes.push(1);
        assert!(apply(from, &base, &bytes, target).is_err());
    }

    #[test]
    fn random_changes_never_panic_or_give_other_bytes() {
        let mut random = Rng(123);
        let base = [5; 400];
        let from = sha256(&base);
        let mut changed = base;
        changed[60..110].fill(7);
        let target = file(&changed);
        let patch = make(&base, &changed);
        for _ in 0..5000 {
            let mut bytes = patch.clone();
            for _ in 0..=random.below(5) {
                let at = random.below(bytes.len());
                bytes[at] ^= random.bits() as u8;
            }
            if let Ok(result) = apply(from, &base, &bytes, target) {
                assert_eq!(result, changed);
            }
        }
    }

    #[test]
    fn a_long_run_takes_one_copy() {
        let base = vec![0; MAX_FILE as usize];
        let mut changed = base.clone();
        changed[0] = 1;
        let bytes = make(&base, &changed);
        assert_eq!(bytes.len(), 73 + 6 + 9);
        assert_eq!(
            apply(sha256(&base), &base, &bytes, file(&changed)).unwrap(),
            changed
        );
    }
}
