//! Bundled files of an app: `fonts/*.ttf`, `pictures/*` and `icons/*.png`.

use crate::image_size;
use crate::release::{Result, at, one, read};
use drip_engine::release::{
    AirAsset, MAX_AIR_ASSET, MAX_AIR_ASSETS, MAX_AIR_ASSETS_TOTAL, Name, is_air_asset_path, sha256,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Default total cap (16 MB) when `release/air_assets` has no `limit` line.
pub const DEFAULT_AIR_LIMIT: u64 = 16 << 20;

/// What `release/air_assets` opts into downloading over the air on demand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirAssetsConfig {
    pub limit: u64,
    pub paths: BTreeSet<String>,
}

impl Default for AirAssetsConfig {
    fn default() -> Self {
        AirAssetsConfig {
            limit: DEFAULT_AIR_LIMIT,
            paths: BTreeSet::new(),
        }
    }
}

/// Reads `release/air_assets` if present, checking every path and the `limit` line.
pub fn read_air_config(root: &Path) -> Result<AirAssetsConfig> {
    let file = root.join("release/air_assets");
    if !file.exists() {
        return Ok(AirAssetsConfig::default());
    }
    let text = String::from_utf8(read(&file)?)
        .map_err(|_| one(format!("{}: isn't UTF-8", file.display())))?;
    let mut config = AirAssetsConfig::default();
    let mut has_limit = false;
    for (at, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let wrong = |why: String| one(format!("{}:{}: {why}", file.display(), at + 1));
        if let Some(rest) = line.strip_prefix("limit ") {
            if has_limit {
                return Err(wrong("`limit` is written twice".into()));
            }
            let Some(bytes) = parse_size(rest.trim()) else {
                return Err(wrong(
                    "`limit` has to be from 1 KB to 32 MB, such as `limit 16 MB`".into(),
                ));
            };
            if bytes == 0 || bytes > MAX_AIR_ASSETS_TOTAL {
                return Err(wrong(
                    "`limit` has to be at most 32 MB, such as `limit 16 MB`".into(),
                ));
            }
            config.limit = bytes;
            has_limit = true;
            continue;
        }
        if line.starts_with("fonts/") || line.starts_with("icons/") || line.starts_with("sounds/") {
            return Err(wrong(format!(
                "`{line}` stays in the app; only `pictures/...` can come over the air"
            )));
        }
        if !is_air_asset_path(line) {
            return Err(wrong(format!(
                "`{line}` isn't a valid picture path (use `pictures/...` with no `..`, leading `/` or hidden folders)"
            )));
        }
        if !config.paths.insert(line.to_string()) {
            return Err(wrong(format!("`{line}` is listed twice")));
        }
        if config.paths.len() > MAX_AIR_ASSETS {
            return Err(wrong(format!(
                "`release/air_assets` can list at most {MAX_AIR_ASSETS} pictures"
            )));
        }
    }
    Ok(config)
}

fn parse_size(text: &str) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let number: u64 = parts.next()?.parse().ok()?;
    let unit = parts.next()?;
    if parts.next().is_some() || number == 0 {
        return None;
    }
    match unit {
        "KB" => number.checked_mul(1 << 10),
        "MB" => number.checked_mul(1 << 20),
        _ => None,
    }
}

/// Reads and checks every picture listed in `release/air_assets`: existence, size, image dimensions and total limit.
pub fn read_air_files(
    root: &Path,
    config: &AirAssetsConfig,
) -> Result<BTreeMap<String, (AirAsset, Vec<u8>)>> {
    let mut out = BTreeMap::new();
    let mut total = 0u64;
    for rel in &config.paths {
        let path = root.join(rel);
        if !path.is_file() {
            return Err(one(format!(
                "release/air_assets names `{rel}`, and there is no such file in {}",
                root.display()
            )));
        }
        let bytes = read(&path)?;
        if bytes.is_empty() {
            return Err(one(format!("`{rel}` is empty")));
        }
        let size = u32::try_from(bytes.len())
            .ok()
            .filter(|size| *size <= MAX_AIR_ASSET)
            .ok_or_else(|| {
                one(format!(
                    "`{rel}` is {} bytes, and each picture over the air can be at most 4 MB",
                    bytes.len()
                ))
            })?;
        let Some((width, height)) = image_size::of(&bytes) else {
            return Err(one(format!(
                "`{rel}` isn't a readable picture (PNG, JPEG, WebP, GIF or BMP) or has too many pixels"
            )));
        };
        total = total.saturating_add(u64::from(size));
        if total > config.limit {
            return Err(one(format!(
                "Pictures in `release/air_assets` total {total} bytes, over the limit of {} bytes",
                config.limit
            )));
        }
        out.insert(
            rel.clone(),
            (
                AirAsset {
                    name: sha256(&bytes),
                    size,
                    width,
                    height,
                },
                bytes,
            ),
        );
    }
    Ok(out)
}

/// Reads every bundled font, picture, icon and sound inside `root`, excluding paths in `skip`.
pub fn in_folder_excluding(
    root: &Path,
    skip: &BTreeSet<String>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut out = in_folder(root)?;
    out.retain(|path, _| !skip.contains(path));
    Ok(out)
}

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
    for (name, path) in sounds(root)? {
        out.insert(name, read(&path)?);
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
    rel.starts_with("pictures/") || rel.starts_with("sounds/")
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
            if rel.starts_with("sounds/") {
                if bytes[at + 10..at + 12] != [0, 0] {
                    return Err(one(format!("{rel} must be uncompressed")));
                }
                out.insert(sound_key(rel));
            } else {
                out.insert(rel.to_string());
            }
        }
        at = next;
    }
    Ok(out)
}

// A script names the cue, so changing the encoding keeps the same capability.
fn sound_key(path: &str) -> String {
    Path::new(path)
        .with_extension("")
        .to_string_lossy()
        .into_owned()
}

pub fn sounds(root: &Path) -> Result<BTreeMap<String, std::path::PathBuf>> {
    let dir = root.join("sounds");
    let mut files = BTreeMap::new();
    if !dir.is_dir() {
        return Ok(files);
    }
    let mut total = 0;
    for entry in fs::read_dir(&dir).map_err(|error| at(&dir, error))? {
        let path = entry.map_err(|error| at(&dir, error))?.path();
        let file = path.file_name().unwrap().to_string_lossy();
        if file.starts_with('.') {
            continue;
        }
        if !path.is_file() || !is_valid_name(&file) {
            return Err(one(format!(
                "put sound files directly in {}",
                dir.display()
            )));
        }
        let size = path.metadata().map_err(|error| at(&path, error))?.len();
        if size > 512 * 1024 {
            return Err(one(format!("{} exceeds 512 KiB", path.display())));
        }
        total += size;
        if total > 3 * 1024 * 1024 || files.len() == 12 {
            return Err(one("sounds allows at most 12 files and 3 MiB total".into()));
        }
        let key = sound_key(&format!("sounds/{file}"));
        if files.insert(key.clone(), path).is_some() {
            return Err(one(format!("two sound files have the name {key}")));
        }
    }
    Ok(files)
}

pub fn has(root: &Path, path: &str) -> bool {
    if path.starts_with("sounds/") {
        sounds(root).is_ok_and(|files| files.contains_key(path))
    } else {
        is_valid_name(path) && root.join(path).is_file()
    }
}

pub fn fix(root: &Path, path: &str) -> String {
    if let Some(name) = path.strip_prefix("sounds/")
        && let Ok(files) = sounds(root)
        && let Some(near) =
            drip_compiler::closest(name, files.keys().filter_map(|k| k.strip_prefix("sounds/")))
    {
        return format!("did you mean `{near}`?");
    }
    format!("add the file `{path}` to the app's folder")
}
