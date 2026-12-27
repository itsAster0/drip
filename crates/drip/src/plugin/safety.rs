//! Path safety, symlink refusal, and atomic staging with rollback for `drip plugin`.

use crate::plugin::record::FILE as RECORD_FILE;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Valid plugin identifier: lowercase ASCII letters, digits, underscores, starting with a letter.
pub fn validate_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !ok {
        return Err(format!("`{name}` is not a valid plugin name"));
    }
    Ok(())
}

/// Relative path under `plugins/`: forward slashes only, no `.`, `..`, leading `/`, `\`, or control bytes.
pub fn validate_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.ends_with('/')
        || rel.contains('\\')
        || rel.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(format!("invalid plugin path `{rel}`"));
    }
    for segment in rel.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!(
                "path `{rel}` cannot point outside the app's `plugins/` folder"
            ));
        }
    }
    let path = Path::new(rel);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "path `{rel}` cannot point outside the app's `plugins/` folder"
        ));
    }
    Ok(())
}

/// Checks that `plugins/` (if present) and every existing ancestor of `plugins/<rel>` is not a symlink
/// and stays inside `project`.
pub fn check_target(project: &Path, rel: &str) -> Result<PathBuf, String> {
    validate_rel_path(rel)?;
    let canon_project = fs::canonicalize(project)
        .map_err(|e| format!("{}: {e}", project.display()))?;
    let plugins_dir = project.join("plugins");
    check_not_symlink(&plugins_dir, &canon_project)?;
    let mut cur = plugins_dir;
    for segment in rel.split('/') {
        cur = cur.join(segment);
        check_not_symlink(&cur, &canon_project)?;
    }
    Ok(cur)
}

/// Verifies `project/plugins` itself (if it exists) is a real directory inside `project`, never a symlink.
pub fn check_plugins_dir(project: &Path) -> Result<PathBuf, String> {
    let canon_project = fs::canonicalize(project)
        .map_err(|e| format!("{}: {e}", project.display()))?;
    let plugins_dir = project.join("plugins");
    match fs::symlink_metadata(&plugins_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{}: refusing to follow a symlink",
                    plugins_dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "{}: expected a folder, found a file",
                    plugins_dir.display()
                ));
            }
            let canon = fs::canonicalize(&plugins_dir)
                .map_err(|e| format!("{}: {e}", plugins_dir.display()))?;
            if !canon.starts_with(&canon_project) {
                return Err(format!(
                    "{}: resolves outside the app folder",
                    plugins_dir.display()
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", plugins_dir.display())),
    }
    Ok(plugins_dir)
}

fn check_not_symlink(path: &Path, canon_project: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!("{}: refusing to follow a symlink", path.display()));
            }
            let canon = fs::canonicalize(path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if !canon.starts_with(canon_project) {
                return Err(format!(
                    "{}: resolves outside the app folder",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Reads all regular files under `plugins/<entry>` (file or directory), refusing any symlink inside.
/// Returned keys are paths relative to `plugins/` using `/`.
pub fn read_tree_checked(
    project: &Path,
    top_rel: &str,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let target = check_target(project, top_rel)?;
    let mut out = BTreeMap::new();
    let meta = match fs::symlink_metadata(&target) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("{}: {e}", target.display())),
    };
    if meta.file_type().is_symlink() {
        return Err(format!("{}: refusing to follow a symlink", target.display()));
    }
    if meta.is_file() {
        let bytes = fs::read(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        out.insert(top_rel.to_string(), bytes);
        return Ok(out);
    }
    if meta.is_dir() {
        let canon_project = fs::canonicalize(project)
            .map_err(|e| format!("{}: {e}", project.display()))?;
        walk_dir(&target, top_rel, &canon_project, &mut out)?;
        return Ok(out);
    }
    Err(format!(
        "{}: refusing non-regular file",
        target.display()
    ))
}

fn walk_dir(
    dir: &Path,
    prefix: &str,
    canon_project: &Path,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let os_name = entry.file_name();
        if os_name == ".DS_Store" {
            continue;
        }
        let name = os_name.to_str().ok_or_else(|| {
            format!("{}: non-UTF-8 file name", entry.path().display())
        })?;
        let rel = format!("{prefix}/{name}");
        validate_rel_path(&rel)?;
        let path = entry.path();
        check_not_symlink(&path, canon_project)?;
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.is_dir() {
            walk_dir(&path, &rel, canon_project, out)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.insert(rel, bytes);
        } else {
            return Err(format!("{}: refusing non-regular file", path.display()));
        }
    }
    Ok(())
}

/// Stages writes and deletions under a temp folder in the app root, then swaps atomically with rollback on failure.
pub struct Transaction {
    project: PathBuf,
    staging: PathBuf,
    /// Relative paths under `plugins/` -> bytes to write.
    writes: BTreeMap<String, Vec<u8>>,
    /// Relative paths under `plugins/` to remove.
    deletes: Vec<String>,
    /// New `drip.plugins` contents.
    record: Option<String>,
}

impl Transaction {
    pub fn new(project: &Path) -> Result<Self, String> {
        check_plugins_dir(project)?;
        let canon = fs::canonicalize(project)
            .map_err(|e| format!("{}: {e}", project.display()))?;
        let record_path = project.join(RECORD_FILE);
        check_not_symlink(&record_path, &canon)?;
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let staging = project.join(format!(".drip-plugin-tmp-{}-{seq}", std::process::id()));
        fs::create_dir(&staging)
            .map_err(|e| format!("{}: {e}", staging.display()))?;
        Ok(Self {
            project: project.to_path_buf(),
            staging,
            writes: BTreeMap::new(),
            deletes: Vec::new(),
            record: None,
        })
    }

    pub fn write_file(&mut self, rel: impl Into<String>, bytes: Vec<u8>) -> Result<(), String> {
        let rel = rel.into();
        check_target(&self.project, &rel)?;
        self.writes.insert(rel, bytes);
        Ok(())
    }

    pub fn delete_file(&mut self, rel: impl Into<String>) -> Result<(), String> {
        let rel = rel.into();
        check_target(&self.project, &rel)?;
        self.deletes.push(rel);
        Ok(())
    }

    pub fn set_record(&mut self, text: String) {
        self.record = Some(text);
    }

    /// Writes everything into staging first; if any write fails, the app folder is completely untouched.
    /// Then swaps staged files into place with backup and rollback if any swap step fails.
    pub fn commit(self) -> Result<(), String> {
        // Phase 1: write all bytes into staging (catches ENOSPC / EFBIG / permission errors before touching real files).
        let staged_plugins = self.staging.join("plugins");
        for (rel, bytes) in &self.writes {
            let dest = staged_plugins.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("{}: {e}", dest.display()))?;
            }
            fs::write(&dest, bytes)
                .map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        let staged_record = self.staging.join(RECORD_FILE);
        if let Some(text) = &self.record {
            fs::write(&staged_record, text)
                .map_err(|e| format!("{}: {e}", staged_record.display()))?;
        }

        // Phase 2: swap into place with backup for rollback.
        let plugins_root = self.project.join("plugins");
        let created_plugins_root = !plugins_root.exists() && !self.writes.is_empty();
        if created_plugins_root {
            fs::create_dir(&plugins_root)
                .map_err(|e| format!("{}: {e}", plugins_root.display()))?;
        }

        let backup_root = self.staging.join("backup");
        let mut backed_up: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut placed: Vec<PathBuf> = Vec::new();
        let mut created_dirs: Vec<PathBuf> = Vec::new();
        if created_plugins_root {
            created_dirs.push(plugins_root.clone());
        }

        let swap_result: Result<(), String> = (|| {
            // Back up any file that will be deleted or overwritten.
            let mut to_backup: Vec<String> = self.deletes.clone();
            to_backup.extend(self.writes.keys().cloned());
            to_backup.sort();
            to_backup.dedup();

            for rel in &to_backup {
                let live = plugins_root.join(rel);
                if live.exists() {
                    let bak = backup_root.join(rel);
                    if let Some(parent) = bak.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("{}: {e}", bak.display()))?;
                    }
                    fs::rename(&live, &bak)
                        .map_err(|e| format!("{}: {e}", live.display()))?;
                    backed_up.push((bak, live));
                }
            }

            // Move newly staged plugin files into place.
            for rel in self.writes.keys() {
                let src = staged_plugins.join(rel);
                let live = plugins_root.join(rel);
                if let Some(parent) = live.parent() {
                    record_missing_dirs(parent, &plugins_root, &mut created_dirs);
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("{}: {e}", parent.display()))?;
                }
                fs::rename(&src, &live)
                    .map_err(|e| format!("{}: {e}", live.display()))?;
                placed.push(live);
            }

            // Atomically replace `drip.plugins`.
            if self.record.is_some() {
                let live_record = self.project.join(RECORD_FILE);
                if live_record.exists() {
                    let bak = backup_root.join(RECORD_FILE);
                    if let Some(parent) = bak.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("{}: {e}", bak.display()))?;
                    }
                    fs::rename(&live_record, &bak)
                        .map_err(|e| format!("{}: {e}", live_record.display()))?;
                    backed_up.push((bak, live_record.clone()));
                }
                fs::rename(&staged_record, &live_record)
                    .map_err(|e| format!("{}: {e}", live_record.display()))?;
                placed.push(live_record);
            }
            Ok(())
        })();

        if let Err(err) = swap_result {
            for path in placed.into_iter().rev() {
                let _ = fs::remove_file(&path);
            }
            for (bak, live) in backed_up.into_iter().rev() {
                if let Some(parent) = live.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::rename(&bak, &live);
            }
            for dir in created_dirs.into_iter().rev() {
                let _ = fs::remove_dir(&dir);
            }
            return Err(err);
        }

        // Clean up any empty parent directories left behind by deleted files.
        for rel in &self.deletes {
            let mut dir = plugins_root.join(rel).parent().map(Path::to_path_buf);
            while let Some(d) = dir {
                if d == plugins_root || !d.starts_with(&plugins_root) {
                    break;
                }
                if fs::remove_dir(&d).is_err() {
                    break;
                }
                dir = d.parent().map(Path::to_path_buf);
            }
        }
        Ok(())
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.staging);
    }
}

fn record_missing_dirs(dir: &Path, stop_at: &Path, created: &mut Vec<PathBuf>) {
    let mut missing = Vec::new();
    let mut cur = dir;
    while cur != stop_at && cur.starts_with(stop_at) && !cur.exists() {
        missing.push(cur.to_path_buf());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    for d in missing.into_iter().rev() {
        if !created.contains(&d) {
            created.push(d);
        }
    }
}
