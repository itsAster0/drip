//! Bundled files of an app: `fonts/*.ttf`, `pictures/*` and `icons/*.png`.

use crate::release::{Result, at, one, read};
use drip_engine::release::{Name, sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Reads every bundled font, picture and icon inside `root`, keyed by its asset path (`fonts/...`, `pictures/...`, `icons/...`).
pub fn in_folder(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    for (folder, ext) in [
        ("fonts", Some("ttf")),
        ("pictures", None),
        ("icons", Some("png")),
    ] {
        let dir = root.join(folder);
        if dir.is_dir() {
            collect(&dir, folder, ext, &mut out)?;
        }
    }
    Ok(out)
}

fn collect(
    dir: &Path,
    prefix: &str,
    ext: Option<&str>,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|error| at(dir, error))?;
    let mut paths = vec![];
    for entry in entries {
        let entry = entry.map_err(|error| at(dir, error))?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|it| it.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{prefix}/{name}");
        if path.is_dir() {
            collect(&path, &rel, ext, out)?;
        } else if path.is_file()
            && ext.is_none_or(|want| path.extension().is_some_and(|it| it == want))
        {
            out.insert(rel, read(&path)?);
        }
    }
    Ok(())
}

/// Combined content hash of all bundled files, or `None` when the app has none.
pub fn hash(files: &BTreeMap<String, Vec<u8>>) -> Option<Name> {
    if files.is_empty() {
        return None;
    }
    let mut all = String::new();
    for (name, bytes) in files {
        all += &format!("{name} {}\n", sha256(bytes));
    }
    Some(sha256(all.as_bytes()))
}

/// Whether `name` is a clean relative asset path without `..` or leading slashes.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Whether `rel` (relative to `assets/`) is a bundled font, picture or icon.
fn is_asset_path(rel: &str) -> bool {
    if !is_valid_name(rel) || rel.split('/').any(|part| part.starts_with('.')) {
        return false;
    }
    if let Some(rest) = rel.strip_prefix("fonts/") {
        return rest.ends_with(".ttf") && rest.len() > 4;
    }
    if let Some(rest) = rel.strip_prefix("icons/") {
        return rest.ends_with(".png") && rest.len() > 4;
    }
    rel.starts_with("pictures/") && rel.len() > "pictures/".len()
}

/// Lists every bundled font, picture and icon inside a finished `.apk` (ZIP central directory).
pub fn in_apk(path: &Path) -> Result<BTreeSet<String>> {
    let bytes = read(path)?;
    let bad = || one(format!("{}: this isn't a valid .apk", path.display()));
    // End of Central Directory record is at least 22 bytes; comment is at most 65,535 bytes.
    if bytes.len() < 22 {
        return Err(bad());
    }
    let start = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let mut eocd = None;
    for at in (start..=bytes.len() - 22).rev() {
        if &bytes[at..at + 4] == b"PK\x05\x06" {
            let comment = usize::from(u16::from_le_bytes([bytes[at + 20], bytes[at + 21]]));
            if at + 22 + comment == bytes.len() {
                eocd = Some(at);
                break;
            }
        }
    }
    let eocd = eocd.ok_or_else(bad)?;
    let count = usize::from(u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]));
    let size = u32::from_le_bytes(bytes[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let end = offset.checked_add(size).ok_or_else(bad)?;
    if end > bytes.len() {
        return Err(bad());
    }
    let mut out = BTreeSet::new();
    let mut at = offset;
    for _ in 0..count {
        if at + 46 > end || &bytes[at..at + 4] != b"PK\x01\x02" {
            return Err(bad());
        }
        let name_len = usize::from(u16::from_le_bytes([bytes[at + 28], bytes[at + 29]]));
        let extra_len = usize::from(u16::from_le_bytes([bytes[at + 30], bytes[at + 31]]));
        let comment_len = usize::from(u16::from_le_bytes([bytes[at + 32], bytes[at + 33]]));
        let next = at
            .checked_add(46)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(bad)?;
        if next > end {
            return Err(bad());
        }
        if let Ok(name) = std::str::from_utf8(&bytes[at + 46..at + 46 + name_len])
            && let Some(rel) = name.strip_prefix("assets/")
            && is_asset_path(rel)
        {
            out.insert(rel.to_string());
        }
        at = next;
    }
    Ok(out)
}
