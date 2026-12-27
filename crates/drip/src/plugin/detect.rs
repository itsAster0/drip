//! Inspects an app's `plugins/` folder and `drip.plugins` against a [`Catalog`], including honest offline detection of hand-copied plugins.

use crate::older;
use crate::plugin::catalog::{Catalog, PluginInfo, drip_interface_changed, is_native_path};
use crate::plugin::record::{Entry, Record, sha256_hex};
use crate::plugin::safety::{check_plugins_dir, read_tree_checked};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChange {
    Same,
    /// Only Drip modified this file.
    DripUpdated,
    /// Drip added a new file that doesn't exist on disk yet.
    DripAdded,
    /// Drip removed a file that is unmodified on disk.
    DripRemoved,
    /// Only the app modified, removed, or added this file.
    AppChanged(AppEdit),
    /// Both the app and Drip changed this file (or untracked file differs from Drip).
    Conflict(ConflictKind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppEdit {
    Modified,
    Deleted,
    Extra,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    BothModified,
    AppDeletedDripModified,
    AppModifiedDripRemoved,
    AppAddedDripAdded,
    UntrackedDiffers,
    UntrackedMissing,
    UntrackedExtra,
}

#[derive(Clone, Debug)]
pub struct FileStatus {
    pub rel: String,
    pub change: FileChange,
    pub native: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Same,
    Older,
    Changed,
    Both,
    Unknown,
    Removed,
    Renamed(String),
    Own,
}

#[derive(Clone, Debug)]
pub struct PluginStatus {
    pub name: String,
    pub kind: Kind,
    /// Whether this plugin is recorded in `drip.plugins`.
    pub tracked: bool,
    /// The Drip commit recorded in `drip.plugins` or proven from local git, if known.
    pub commit: Option<String>,
    /// True when `commit` was proven from a local Drip git repo for an untracked copy.
    pub proven_from_git: bool,
    /// Per-file breakdown (empty for `Own`).
    pub files: Vec<FileStatus>,
    /// Extra factual notes (e.g. uncommitted edits in git for `Unknown`).
    pub notes: Vec<String>,
    /// Disk bytes currently present for this plugin (rel -> bytes).
    pub disk: BTreeMap<String, Vec<u8>>,
    /// Base hashes (either from `drip.plugins` or proven from git) when known.
    pub base: Option<BTreeMap<String, String>>,
}

impl PluginStatus {
    pub fn has_conflicts(&self) -> bool {
        self.files
            .iter()
            .any(|f| matches!(f.change, FileChange::Conflict(_)))
    }

    pub fn has_drip_changes(&self) -> bool {
        self.files.iter().any(|f| {
            matches!(
                f.change,
                FileChange::DripUpdated
                    | FileChange::DripAdded
                    | FileChange::DripRemoved
                    | FileChange::Conflict(_)
            )
        })
    }

    /// True if taking Drip's changes would add, modify, or remove native code or a native effect interface.
    pub fn needs_new_apk(&self, catalog: &Catalog) -> bool {
        let info = catalog.get(&self.name);
        for f in &self.files {
            let taking_drip = matches!(
                f.change,
                FileChange::DripUpdated
                    | FileChange::DripAdded
                    | FileChange::DripRemoved
                    | FileChange::Conflict(_)
            );
            if !taking_drip {
                continue;
            }
            if f.native {
                return true;
            }
            if f.rel.ends_with(".drip")
                && let (Some(old), Some(new)) = (
                    self.disk.get(&f.rel),
                    info.and_then(|p| p.files.get(&f.rel)),
                )
                && drip_interface_changed(old, new)
            {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Debug)]
pub struct Inspection {
    pub record: Option<Record>,
    pub plugins: BTreeMap<String, PluginStatus>,
    pub commit_mismatch: Option<String>,
}

/// Inspects `project` against `catalog`. Refuses symlinks and out-of-tree paths.
pub fn inspect(project: &Path, catalog: &Catalog) -> Result<Inspection, String> {
    let plugins_dir = check_plugins_dir(project)?;
    let record = Record::read(project)?;
    let commit_mismatch = commit_warning(project);

    // Collect top-level entries currently in `plugins/`.
    let mut disk_entries: BTreeSet<String> = BTreeSet::new();
    if plugins_dir.is_dir() {
        let entries = fs::read_dir(&plugins_dir)
            .map_err(|e| format!("{}: {e}", plugins_dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("{}: {e}", plugins_dir.display()))?;
            let os = entry.file_name();
            if os == ".DS_Store" {
                continue;
            }
            let name = os.to_str().ok_or_else(|| {
                format!("{}: non-UTF-8 name in `plugins/`", entry.path().display())
            })?;
            disk_entries.insert(name.to_string());
        }
    }

    let mut plugins = BTreeMap::new();
    let mut claimed_entries: BTreeSet<String> = BTreeSet::new();

    // 1. Inspect every plugin tracked in `drip.plugins`.
    if let Some(rec) = &record {
        for (name, entry) in &rec.plugins {
            let status = inspect_tracked(project, catalog, name, entry, &mut claimed_entries)?;
            plugins.insert(name.clone(), status);
        }
    }

    // 2. Group remaining top-level entries in `plugins/` by catalog owner or as app's own plugins.
    let mut untracked_catalog: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut own_entries: Vec<String> = Vec::new();
    for entry in &disk_entries {
        if claimed_entries.contains(entry) {
            continue;
        }
        if let Some(owner) = catalog.owner_of_entry(entry) {
            if !plugins.contains_key(owner) {
                untracked_catalog
                    .entry(owner.to_string())
                    .or_default()
                    .insert(entry.clone());
            }
        } else {
            own_entries.push(entry.clone());
        }
    }

    let drip_repo = if untracked_catalog.is_empty() {
        None
    } else {
        find_drip_repo(project)
    };

    for (name, _) in untracked_catalog {
        let info = catalog.get(&name).expect("owner is in catalog");
        let status = inspect_untracked(project, info, drip_repo.as_deref())?;
        plugins.insert(name, status);
    }

    for entry in own_entries {
        let stem = entry.strip_suffix(".drip").unwrap_or(&entry).to_string();
        // Avoid overwriting a tracked entry with the same stem.
        if plugins.contains_key(&stem) {
            continue;
        }
        plugins.insert(
            stem.clone(),
            PluginStatus {
                name: stem,
                kind: Kind::Own,
                tracked: false,
                commit: None,
                proven_from_git: false,
                files: Vec::new(),
                notes: vec![format!("plugins/{entry} (app plugin)")],
                disk: BTreeMap::new(),
                base: None,
            },
        );
    }

    Ok(Inspection {
        record,
        plugins,
        commit_mismatch,
    })
}

fn inspect_tracked(
    project: &Path,
    catalog: &Catalog,
    name: &str,
    entry: &Entry,
    claimed_entries: &mut BTreeSet<String>,
) -> Result<PluginStatus, String> {
    let mut top_entries: BTreeSet<String> = entry
        .files
        .keys()
        .map(|rel| rel.split('/').next().unwrap_or(rel).to_string())
        .collect();
    if let Some(info) = catalog.get(name) {
        top_entries.extend(info.top_entries());
    }
    let mut disk = BTreeMap::new();
    for top in &top_entries {
        claimed_entries.insert(top.clone());
        let tree = read_tree_checked(project, top)?;
        disk.extend(tree);
    }

    if let Some(new_name) = catalog.renamed.get(name) {
        let app_changed = files_differ_from_base(&disk, &entry.files);
        let mut notes = vec![format!("renamed to `{new_name}` in this Drip")];
        if app_changed {
            notes.push("also has local edits in this app".into());
        }
        return Ok(PluginStatus {
            name: name.to_string(),
            kind: Kind::Renamed(new_name.clone()),
            tracked: true,
            commit: Some(entry.commit.clone()),
            proven_from_git: false,
            files: Vec::new(),
            notes,
            disk,
            base: Some(entry.files.clone()),
        });
    }

    let Some(info) = catalog.get(name) else {
        let app_changed = files_differ_from_base(&disk, &entry.files);
        let mut notes = vec!["no longer shipped by this Drip (kept as-is)".into()];
        if app_changed {
            notes.push("has local edits in this app".into());
        }
        return Ok(PluginStatus {
            name: name.to_string(),
            kind: Kind::Removed,
            tracked: true,
            commit: Some(entry.commit.clone()),
            proven_from_git: false,
            files: Vec::new(),
            notes,
            disk,
            base: Some(entry.files.clone()),
        });
    };

    let (kind, files) = compare_three_way(&entry.files, &disk, info);
    Ok(PluginStatus {
        name: name.to_string(),
        kind,
        tracked: true,
        commit: Some(entry.commit.clone()),
        proven_from_git: false,
        files,
        notes: Vec::new(),
        disk,
        base: Some(entry.files.clone()),
    })
}

fn inspect_untracked(
    project: &Path,
    info: &PluginInfo,
    drip_repo: Option<&Path>,
) -> Result<PluginStatus, String> {
    let mut disk = BTreeMap::new();
    for top in info.top_entries() {
        let tree = read_tree_checked(project, &top)?;
        disk.extend(tree);
    }
    let drip_hashes = info.file_hashes();
    let disk_hashes: BTreeMap<String, String> = disk
        .iter()
        .map(|(rel, bytes)| (rel.clone(), sha256_hex(bytes)))
        .collect();

    // 1. Exact byte-for-byte match with this Drip.
    if disk_hashes == drip_hashes {
        let files = drip_hashes
            .keys()
            .map(|rel| FileStatus {
                rel: rel.clone(),
                change: FileChange::Same,
                native: is_native_path(rel),
            })
            .collect();
        return Ok(PluginStatus {
            name: info.name.clone(),
            kind: Kind::Same,
            tracked: false,
            commit: None,
            proven_from_git: false,
            files,
            notes: vec!["not recorded in drip.plugins yet".into()],
            disk,
            base: None,
        });
    }

    // 2. Try to prove exact origin from a local Drip git repo (never guess).
    if let Some(repo) = drip_repo
        && let Some((commit, base_hashes)) = prove_origin_from_git(project, repo, info, &disk_hashes)
    {
        let (kind, files) = compare_three_way(&base_hashes, &disk, info);
        let short = &commit[..commit.len().min(8)];
        return Ok(PluginStatus {
            name: info.name.clone(),
            kind,
            tracked: false,
            commit: Some(commit),
            proven_from_git: true,
            files,
            notes: vec![format!("not in drip.plugins; matched Drip commit {short}")],
            disk,
            base: Some(base_hashes),
        });
    }

    // 3. Honest fallback: cannot tell which Drip it came from.
    let mut all_paths: BTreeSet<&str> = BTreeSet::new();
    for p in disk_hashes.keys() {
        all_paths.insert(p.as_str());
    }
    for p in drip_hashes.keys() {
        all_paths.insert(p.as_str());
    }
    let mut files = Vec::new();
    for rel in all_paths {
        let change = match (disk_hashes.get(rel), drip_hashes.get(rel)) {
            (Some(d), Some(u)) if d == u => FileChange::Same,
            (Some(_), Some(_)) => FileChange::Conflict(ConflictKind::UntrackedDiffers),
            (None, Some(_)) => FileChange::Conflict(ConflictKind::UntrackedMissing),
            (Some(_), None) => FileChange::Conflict(ConflictKind::UntrackedExtra),
            (None, None) => unreachable!(),
        };
        files.push(FileStatus {
            rel: rel.to_string(),
            change,
            native: is_native_path(rel),
        });
    }

    let mut notes = vec![
        "not in drip.plugins; differs from this Drip and origin cannot be proven".into(),
    ];
    if has_uncommitted_git_edits(project, &info.top_entries()) {
        notes.push("has uncommitted changes in git".into());
    }

    Ok(PluginStatus {
        name: info.name.clone(),
        kind: Kind::Unknown,
        tracked: false,
        commit: None,
        proven_from_git: false,
        files,
        notes,
        disk,
        base: None,
    })
}

fn compare_three_way(
    base: &BTreeMap<String, String>,
    disk: &BTreeMap<String, Vec<u8>>,
    info: &PluginInfo,
) -> (Kind, Vec<FileStatus>) {
    let drip = info.file_hashes();
    let disk_hashes: BTreeMap<String, String> = disk
        .iter()
        .map(|(rel, bytes)| (rel.clone(), sha256_hex(bytes)))
        .collect();

    let mut paths: BTreeSet<&str> = BTreeSet::new();
    for k in base.keys() {
        paths.insert(k.as_str());
    }
    for k in disk_hashes.keys() {
        paths.insert(k.as_str());
    }
    for k in drip.keys() {
        paths.insert(k.as_str());
    }

    let mut files = Vec::new();
    let (mut any_drip, mut any_app, mut any_conflict) = (false, false, false);

    for rel in paths {
        let b = base.get(rel).map(String::as_str);
        let d = disk_hashes.get(rel).map(String::as_str);
        let u = drip.get(rel).map(String::as_str);

        let change = match (b, d, u) {
            // Disk already matches Drip (whether both present or both absent).
            (_, x, y) if x == y => FileChange::Same,
            // Only Drip changed (disk still matches base).
            (Some(b), Some(d), Some(_)) if d == b => {
                any_drip = true;
                FileChange::DripUpdated
            }
            (None, None, Some(_)) => {
                any_drip = true;
                FileChange::DripAdded
            }
            (Some(b), Some(d), None) if d == b => {
                any_drip = true;
                FileChange::DripRemoved
            }
            // Only the app changed (Drip still matches base).
            (Some(b), Some(_), Some(u)) if u == b => {
                any_app = true;
                FileChange::AppChanged(AppEdit::Modified)
            }
            (Some(b), None, Some(u)) if u == b => {
                any_app = true;
                FileChange::AppChanged(AppEdit::Deleted)
            }
            (None, Some(_), None) => {
                any_app = true;
                FileChange::AppChanged(AppEdit::Extra)
            }
            // Both sides diverged differently.
            (Some(_), Some(_), Some(_)) => {
                any_conflict = true;
                FileChange::Conflict(ConflictKind::BothModified)
            }
            (Some(_), None, Some(_)) => {
                any_conflict = true;
                FileChange::Conflict(ConflictKind::AppDeletedDripModified)
            }
            (Some(_), Some(_), None) => {
                any_conflict = true;
                FileChange::Conflict(ConflictKind::AppModifiedDripRemoved)
            }
            (None, Some(_), Some(_)) => {
                any_conflict = true;
                FileChange::Conflict(ConflictKind::AppAddedDripAdded)
            }
            (None, None, None) | (Some(_), None, None) => FileChange::Same,
        };
        files.push(FileStatus {
            rel: rel.to_string(),
            change,
            native: is_native_path(rel),
        });
    }

    let kind = if any_conflict || (any_drip && any_app) {
        Kind::Both
    } else if any_drip {
        Kind::Older
    } else if any_app {
        Kind::Changed
    } else {
        Kind::Same
    };
    (kind, files)
}

fn files_differ_from_base(disk: &BTreeMap<String, Vec<u8>>, base: &BTreeMap<String, String>) -> bool {
    if disk.len() != base.len() {
        return true;
    }
    for (rel, expected) in base {
        let Some(bytes) = disk.get(rel) else {
            return true;
        };
        if sha256_hex(bytes) != *expected {
            return true;
        }
    }
    false
}

/// Warns when `<project>/drip.commit` names a different Drip commit than this binary.
fn commit_warning(project: &Path) -> Option<String> {
    if older::COMMIT.is_empty() {
        return None;
    }
    let path = project.join(older::FILE);
    let meta = fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let wanted = fs::read_to_string(&path).ok()?;
    let wanted = wanted.trim();
    let is_commit = wanted.len() >= 7 && wanted.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_commit || older::COMMIT.starts_with(wanted) {
        return None;
    }
    let own = &older::COMMIT[..older::COMMIT.len().min(8)];
    let want = &wanted[..wanted.len().min(8)];
    Some(format!(
        "This `drip` is commit {own}, while {} names {want}",
        older::FILE
    ))
}

/// Finds a local Drip git checkout: `<project>/.drip` (from `mise run drip-install`) or an enclosing Drip repo.
fn find_drip_repo(project: &Path) -> Option<PathBuf> {
    let dot_drip = project.join(".drip");
    if dot_drip.join(".git").exists() && is_drip_repo(&dot_drip) {
        return Some(dot_drip);
    }
    let abs = fs::canonicalize(project).ok()?;
    for dir in abs.ancestors() {
        if dir.join(".git").exists() && is_drip_repo(dir) {
            return Some(dir.to_path_buf());
        }
    }
    None
}

fn is_drip_repo(dir: &Path) -> bool {
    dir.join("crates/drip/Cargo.toml").is_file() && dir.join("plugins").is_dir()
}

/// Searches a local Drip git checkout for an exact historical match of `disk_hashes`, or of an earlier
/// commit of these files in the app's own git history. Returns `(drip_commit, base_sha256_map)`.
fn prove_origin_from_git(
    project: &Path,
    drip_repo: &Path,
    info: &PluginInfo,
    disk_hashes: &BTreeMap<String, String>,
) -> Option<(String, BTreeMap<String, String>)> {
    let top_entries: Vec<String> = info.top_entries().into_iter().collect();
    let candidates = candidate_drip_commits(project, drip_repo, &top_entries);
    if candidates.is_empty() {
        return None;
    }

    // First: check if the current disk files match an exact Drip commit.
    let mut cached_trees: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    for commit in &candidates {
        if let Some(tree) = drip_plugin_tree_at(drip_repo, commit, &top_entries) {
            if &tree == disk_hashes {
                return Some((commit.clone(), tree));
            }
            cached_trees.push((commit.clone(), tree));
        }
    }

    // Second: if the app itself is in git, check whether an earlier commit of these plugin files in the app
    // matched one of those historical Drip commits (proving "copied at commit C, then edited by app").
    if app_has_git(project) {
        for app_tree in app_plugin_history(project, &top_entries) {
            if let Some((commit, base)) = cached_trees.iter().find(|(_, t)| t == &app_tree) {
                return Some((commit.clone(), base.clone()));
            }
        }
    }

    None
}

fn candidate_drip_commits(project: &Path, drip_repo: &Path, top_entries: &[String]) -> Vec<String> {
    let mut commits = Vec::new();
    // Prioritize `drip.commit` if present in the app.
    if let Ok(text) = fs::read_to_string(project.join(older::FILE)) {
        let pinned = text.trim();
        if pinned.len() >= 7
            && pinned.bytes().all(|b| b.is_ascii_hexdigit())
            && let Some(full) = git_stdout(drip_repo, &["rev-parse", "--verify", &format!("{pinned}^{{commit}}")])
        {
            commits.push(full);
        }
    }
    // Also inspect up to 60 commits in Drip that touched these plugin paths (root `plugins/` or historical `samples/`).
    let mut args = vec![
        "log".to_string(),
        "--format=%H".to_string(),
        "--max-count=60".to_string(),
        "--".to_string(),
    ];
    for entry in top_entries {
        args.push(format!("plugins/{entry}"));
        args.push(format!("samples/phone/plugins/{entry}"));
        args.push(format!("samples/weather/plugins/{entry}"));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Some(out) = git_stdout(drip_repo, &refs) {
        for line in out.lines() {
            let hash = line.trim();
            if !hash.is_empty() && !commits.iter().any(|c| c == hash) {
                commits.push(hash.to_string());
            }
        }
    }
    commits
}

/// Reads the SHA-256 map of a plugin's files at `commit` in `drip_repo`, checking `plugins/` and historical `samples/*/plugins/`.
fn drip_plugin_tree_at(
    drip_repo: &Path,
    commit: &str,
    top_entries: &[String],
) -> Option<BTreeMap<String, String>> {
    for prefix in ["plugins", "samples/phone/plugins", "samples/weather/plugins"] {
        let mut tree = BTreeMap::new();
        let mut found_all = true;
        for entry in top_entries {
            let spec = format!("{prefix}/{entry}");
            let Some(listed) = git_stdout(drip_repo, &["ls-tree", "-r", commit, "--", &spec]) else {
                found_all = false;
                break;
            };
            if listed.is_empty() {
                found_all = false;
                break;
            }
            for line in listed.lines() {
                let Some((meta, path)) = line.split_once('\t') else {
                    continue;
                };
                let Some(oid) = meta.split_whitespace().nth(2) else {
                    continue;
                };
                let Some(rel) = path.strip_prefix(&format!("{prefix}/")) else {
                    continue;
                };
                let bytes = git_bytes(drip_repo, &["cat-file", "blob", oid])?;
                tree.insert(rel.to_string(), sha256_hex(&bytes));
            }
        }
        if found_all && !tree.is_empty() {
            return Some(tree);
        }
    }
    None
}

fn app_has_git(project: &Path) -> bool {
    git_stdout(project, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true")
}

/// Returns historical plugin trees from the app's own git log (most recent first, capped at 20 commits).
fn app_plugin_history(project: &Path, top_entries: &[String]) -> Vec<BTreeMap<String, String>> {
    let prefix = git_stdout(project, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let mut args = vec![
        "log".to_string(),
        "--format=%H".to_string(),
        "--max-count=20".to_string(),
        "--".to_string(),
    ];
    for entry in top_entries {
        args.push(format!("plugins/{entry}"));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(out) = git_stdout(project, &refs) else {
        return vec![];
    };
    let mut trees = Vec::new();
    for commit in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut tree = BTreeMap::new();
        for entry in top_entries {
            let repo_path = format!("{prefix}plugins/{entry}");
            let Some(listed) = git_stdout(project, &["ls-tree", "-r", commit, "--", &repo_path]) else {
                continue;
            };
            for line in listed.lines() {
                let Some((meta, path)) = line.split_once('\t') else {
                    continue;
                };
                let Some(oid) = meta.split_whitespace().nth(2) else {
                    continue;
                };
                let strip = format!("{prefix}plugins/");
                let Some(rel) = path.strip_prefix(&strip) else {
                    continue;
                };
                if let Some(bytes) = git_bytes(project, &["cat-file", "blob", oid]) {
                    tree.insert(rel.to_string(), sha256_hex(&bytes));
                }
            }
        }
        if !tree.is_empty() {
            trees.push(tree);
        }
    }
    trees
}

fn has_uncommitted_git_edits(project: &Path, top_entries: &BTreeSet<String>) -> bool {
    if !app_has_git(project) {
        return false;
    }
    let mut args = vec!["status".to_string(), "--porcelain".to_string(), "--".to_string()];
    for entry in top_entries {
        args.push(format!("plugins/{entry}"));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    git_stdout(project, &refs).is_some_and(|out| !out.is_empty())
}

fn git_stdout(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    Some(text.trim_end().to_string())
}

fn git_bytes(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then_some(out.stdout)
}
