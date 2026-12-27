//! Path safety, symlink refusal, and crash-safe staged writes with rollback for `drip plugin`.

use crate::plugin::record::FILE as RECORD_FILE;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);
const STAGING_PREFIX: &str = ".drip-plugin-tmp-";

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
    let canon_project =
        fs::canonicalize(project).map_err(|e| format!("{}: {e}", project.display()))?;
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
    let canon_project =
        fs::canonicalize(project).map_err(|e| format!("{}: {e}", project.display()))?;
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
            let canon = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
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
        return Err(format!(
            "{}: refusing to follow a symlink",
            target.display()
        ));
    }
    if meta.is_file() {
        let bytes = fs::read(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        out.insert(top_rel.to_string(), bytes);
        return Ok(out);
    }
    if meta.is_dir() {
        let canon_project =
            fs::canonicalize(project).map_err(|e| format!("{}: {e}", project.display()))?;
        walk_dir(&target, top_rel, &canon_project, &mut out)?;
        return Ok(out);
    }
    Err(format!("{}: refusing non-regular file", target.display()))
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
        let name = os_name
            .to_str()
            .ok_or_else(|| format!("{}: non-UTF-8 file name", entry.path().display()))?;
        let rel = format!("{prefix}/{name}");
        validate_rel_path(&rel)?;
        let path = entry.path();
        check_not_symlink(&path, canon_project)?;
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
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

/// Removes `.drip-plugin-tmp-<pid>-*` staging folders left behind by a previously killed run.
/// Never touches symlinks, live processes, or folders that hold a kept rollback backup (`KEPT`).
pub fn clean_dead_staging(project: &Path) {
    let Ok(entries) = fs::read_dir(project) else {
        return;
    };
    let me = std::process::id();
    for entry in entries.flatten() {
        let os = entry.file_name();
        let Some(name) = os.to_str() else {
            continue;
        };
        let Some(rest) = name.strip_prefix(STAGING_PREFIX) else {
            continue;
        };
        let Some(pid_str) = rest.split('-').next() else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        if pid == me {
            continue;
        }
        let path = entry.path();
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            && !path.join("KEPT").exists()
            && !pid_is_alive(pid)
        {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if Path::new("/proc").is_dir() {
        return Path::new(&format!("/proc/{pid}")).exists();
    }
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .output()
            .is_ok_and(|o| o.status.success())
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Stages writes and deletions under a temp folder in the app root, backs up overwritten/deleted
/// files by hard-link or copy (never removing the live file first), renames each staged file
/// atomically over the live target, deletes removed files after writes, and writes `drip.plugins`
/// last. If rollback itself fails, the backup folder is preserved and its path is reported.
pub struct Transaction {
    project: PathBuf,
    staging: PathBuf,
    keep_staging: bool,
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
        let canon = fs::canonicalize(project).map_err(|e| format!("{}: {e}", project.display()))?;
        let record_path = project.join(RECORD_FILE);
        check_not_symlink(&record_path, &canon)?;
        clean_dead_staging(project);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let staging = project.join(format!("{STAGING_PREFIX}{}-{seq}", std::process::id()));
        fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
        Ok(Self {
            project: project.to_path_buf(),
            staging,
            keep_staging: false,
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

    /// Writes everything into staging first; if any write fails, the app folder is untouched.
    /// Then backs up existing files without removing them, renames staged files over live paths,
    /// deletes removed files, and renames `drip.plugins` last.
    pub fn commit(mut self) -> Result<(), String> {
        self.commit_inner(|_| {})
    }

    fn commit_inner(&mut self, mut after_write: impl FnMut(&str)) -> Result<(), String> {
        // Phase 1: write all new bytes into staging (catches ENOSPC / EFBIG / permission errors before touching real files).
        let staged_plugins = self.staging.join("plugins");
        for (rel, bytes) in &self.writes {
            let dest = staged_plugins.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", dest.display()))?;
            }
            fs::write(&dest, bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        let staged_record = self.staging.join(RECORD_FILE);
        if let Some(text) = &self.record {
            fs::write(&staged_record, text)
                .map_err(|e| format!("{}: {e}", staged_record.display()))?;
        }

        // Phase 2: copy existing targets into backup so live files stay whole at all times.
        let plugins_root = self.project.join("plugins");
        let backup_root = self.staging.join("backup");
        let mut backed_up: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
        let mut to_backup: Vec<String> = self.deletes.clone();
        to_backup.extend(self.writes.keys().cloned());
        to_backup.sort();
        to_backup.dedup();

        for rel in &to_backup {
            let live = plugins_root.join(rel);
            if live.is_file() {
                let bak = backup_root.join("plugins").join(rel);
                backup_file(&live, &bak)?;
                backed_up.insert(live, bak);
            }
        }
        let live_record = self.project.join(RECORD_FILE);
        if self.record.is_some() && live_record.is_file() {
            let bak = backup_root.join(RECORD_FILE);
            backup_file(&live_record, &bak)?;
            backed_up.insert(live_record.clone(), bak);
        }

        // Phase 3: rename each staged file over its live target, delete removed files, then update `drip.plugins` last.
        let mut touched_backups: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut created_files: Vec<PathBuf> = Vec::new();
        let mut created_dirs: Vec<PathBuf> = Vec::new();

        let apply_result: Result<(), String> = (|| {
            if !self.writes.is_empty() && !plugins_root.exists() {
                fs::create_dir(&plugins_root)
                    .map_err(|e| format!("{}: {e}", plugins_root.display()))?;
                created_dirs.push(plugins_root.clone());
            }

            for rel in self.writes.keys() {
                let src = staged_plugins.join(rel);
                let live = plugins_root.join(rel);
                let existed = live.exists();
                if let Some(parent) = live.parent() {
                    record_missing_dirs(parent, &plugins_root, &mut created_dirs);
                    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
                }
                fs::rename(&src, &live).map_err(|e| format!("{}: {e}", live.display()))?;
                if let Some(bak) = backed_up.get(&live) {
                    touched_backups.push((bak.clone(), live));
                } else if !existed {
                    created_files.push(live);
                }
                after_write(rel);
            }

            for rel in &self.deletes {
                let live = plugins_root.join(rel);
                if live.exists() {
                    fs::remove_file(&live).map_err(|e| format!("{}: {e}", live.display()))?;
                    if let Some(bak) = backed_up.get(&live) {
                        touched_backups.push((bak.clone(), live));
                    }
                }
            }

            if self.record.is_some() {
                let existed = live_record.exists();
                fs::rename(&staged_record, &live_record)
                    .map_err(|e| format!("{}: {e}", live_record.display()))?;
                if let Some(bak) = backed_up.get(&live_record) {
                    touched_backups.push((bak.clone(), live_record.clone()));
                } else if !existed {
                    created_files.push(live_record.clone());
                }
            }
            Ok(())
        })();

        if let Err(err) = apply_result {
            if touched_backups.is_empty() && created_files.is_empty() && created_dirs.is_empty() {
                return Err(err);
            }
            let rollback_errors = restore_backup(&touched_backups, &created_files, &created_dirs);
            if !rollback_errors.is_empty() {
                self.keep_staging = true;
                let _ = fs::write(self.staging.join("KEPT"), "rollback backup\n");
                return Err(format!(
                    "{err}\nRollback also failed ({}); backup copies were kept at {}",
                    rollback_errors.join("; "),
                    backup_root.display()
                ));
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
        if !self.keep_staging {
            let _ = fs::remove_dir_all(&self.staging);
        }
    }
}

fn backup_file(live: &Path, bak: &Path) -> Result<(), String> {
    if let Some(parent) = bak.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", bak.display()))?;
    }
    fs::copy(live, bak).map_err(|e| format!("{}: {e}", bak.display()))?;
    Ok(())
}

fn restore_backup(
    backed_up: &[(PathBuf, PathBuf)],
    created_files: &[PathBuf],
    created_dirs: &[PathBuf],
) -> Vec<String> {
    let mut errors = Vec::new();
    for path in created_files.iter().rev() {
        if path.exists()
            && let Err(e) = fs::remove_file(path)
        {
            errors.push(format!("{}: {e}", path.display()));
        }
    }
    for (bak, live) in backed_up.iter().rev() {
        if let Some(parent) = live.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            errors.push(format!("{}: {e}", parent.display()));
            continue;
        }
        if let Err(e) = fs::rename(bak, live)
            && let Err(copy_err) = fs::copy(bak, live)
        {
            errors.push(format!("{}: {e} / {copy_err}", live.display()));
        }
    }
    for dir in created_dirs.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
    errors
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("drip-plugin-safety-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cleans_dead_staging_folders_but_keeps_protected_backups() {
        let dir = temp_dir("dead-staging");
        let dead = dir.join(format!("{STAGING_PREFIX}999999-0"));
        fs::create_dir_all(dead.join("plugins")).unwrap();
        fs::write(dead.join("plugins/a.drip"), "stale").unwrap();

        let kept = dir.join(format!("{STAGING_PREFIX}999998-0"));
        fs::create_dir_all(kept.join("backup")).unwrap();
        fs::write(kept.join("KEPT"), "rollback backup\n").unwrap();

        clean_dead_staging(&dir);
        assert!(!dead.exists(), "dead staging folder should be removed");
        assert!(kept.exists(), "kept backup folder must remain");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn rollback_failure_keeps_backup_and_names_it() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("rollback-keep");
        fs::create_dir_all(dir.join("plugins")).unwrap();
        fs::write(dir.join("plugins/a.drip"), "precious a").unwrap();
        fs::write(dir.join("plugins/b.drip"), "old b").unwrap();

        let staging;
        let err = {
            let mut tx = Transaction::new(&dir).unwrap();
            staging = tx.staging.clone();
            tx.write_file("a.drip", b"new a".to_vec()).unwrap();
            tx.write_file("b.drip", b"new b".to_vec()).unwrap();
            let plugins = dir.join("plugins");
            tx.commit_inner(|rel| {
                // Right after `a.drip` is overwritten, make `plugins/` and `a.drip` read-only
                // so writing `b.drip` fails AND rolling back `a.drip` also fails.
                if rel == "a.drip" {
                    fs::set_permissions(plugins.join("a.drip"), fs::Permissions::from_mode(0o444))
                        .unwrap();
                    fs::set_permissions(&plugins, fs::Permissions::from_mode(0o555)).unwrap();
                }
            })
            .unwrap_err()
        };

        fs::set_permissions(dir.join("plugins"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(
            dir.join("plugins/a.drip"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();

        assert!(err.contains("Rollback also failed"), "{err}");
        assert!(err.contains("backup copies were kept at"), "{err}");
        assert!(staging.join("KEPT").is_file(), "staging must be kept");
        assert_eq!(
            fs::read_to_string(staging.join("backup/plugins/a.drip")).unwrap(),
            "precious a"
        );
        // `b.drip` was never touched, so it still holds its old content.
        assert_eq!(
            fs::read_to_string(dir.join("plugins/b.drip")).unwrap(),
            "old b"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
