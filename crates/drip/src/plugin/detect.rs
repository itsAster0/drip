//! Inspects an app's `plugins/` folder and `drip.plugins` against a [`Catalog`], including fast offline detection of hand-copied plugins.

use crate::older;
use crate::plugin::catalog::{Catalog, PluginInfo, file_changes_native, is_native_path};
use crate::plugin::record::{Entry, FILE as RECORD_FILE, Record, Source, sha256_hex};
use crate::plugin::safety::{check_plugins_dir, read_tree_checked};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    /// Tracked in `drip.plugins`, but all its files were deleted from `plugins/`.
    Gone,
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
    /// The commit recorded in `drip.plugins` or proven from local git, if known.
    pub commit: Option<String>,
    /// Origin repository for tracked plugins from another repository.
    pub source: Option<Source>,
    /// True when `commit` was proven from a local Drip git repo for an untracked copy.
    pub proven_from_git: bool,
    /// Per-file breakdown (empty for `Own`).
    pub files: Vec<FileStatus>,
    /// Extra factual notes (e.g. uncommitted edits in git for `Unknown`).
    pub notes: Vec<String>,
    /// Disk bytes currently present for this plugin (rel -> bytes).
    pub disk: BTreeMap<String, Vec<u8>>,
}

impl PluginStatus {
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
            let old = self.disk.get(&f.rel).map(Vec::as_slice);
            let new = info.and_then(|p| p.files.get(&f.rel)).map(Vec::as_slice);
            if file_changes_native(&f.rel, old, new) {
                return true;
            }
        }
        false
    }

    /// True when an untracked copy has some files present that all match this Drip and the rest are missing
    /// (for example after an interrupted `drip plugin add`).
    pub fn is_incomplete_add(&self) -> bool {
        !self.tracked
            && self.kind == Kind::Unknown
            && !self.disk.is_empty()
            && self.files.iter().all(|f| {
                matches!(
                    f.change,
                    FileChange::Same | FileChange::Conflict(ConflictKind::UntrackedMissing)
                )
            })
            && self.files.iter().any(|f| {
                matches!(
                    f.change,
                    FileChange::Conflict(ConflictKind::UntrackedMissing)
                )
            })
    }
}

#[derive(Clone, Debug)]
pub struct Inspection {
    pub record: Option<Record>,
    /// SHA-256 of raw `drip.plugins` bytes at inspect time (or `None` when absent), for TOCTOU checks.
    pub record_hash: Option<String>,
    pub plugins: BTreeMap<String, PluginStatus>,
    pub commit_mismatch: Option<String>,
}

/// SHA-256 of raw `<project>/drip.plugins` bytes, or `None` when absent. Refuses symlinks.
pub fn record_raw_hash(project: &Path) -> Result<Option<String>, String> {
    let path = project.join(RECORD_FILE);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!("{}: refusing to follow a symlink", path.display()));
            }
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(Some(sha256_hex(&bytes)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Inspects `project` against `catalog`. Refuses symlinks and out-of-tree paths.
pub fn inspect(project: &Path, catalog: &Catalog) -> Result<Inspection, String> {
    let plugins_dir = check_plugins_dir(project)?;
    let record_hash = record_raw_hash(project)?;
    let record = Record::read(project)?;
    let commit_mismatch = commit_warning(project);

    // Collect top-level entries currently in `plugins/`.
    let mut disk_entries: BTreeSet<String> = BTreeSet::new();
    if plugins_dir.is_dir() {
        let entries =
            fs::read_dir(&plugins_dir).map_err(|e| format!("{}: {e}", plugins_dir.display()))?;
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
    let mut untracked_names: BTreeSet<String> = BTreeSet::new();
    let mut own_entries: Vec<String> = Vec::new();
    for entry in &disk_entries {
        if claimed_entries.contains(entry) {
            continue;
        }
        if let Some(owner) = catalog.owner_of_entry(entry) {
            if !plugins.contains_key(owner) {
                untracked_names.insert(owner.to_string());
            }
        } else {
            own_entries.push(entry.clone());
        }
    }

    // Read all untracked catalog plugins from disk first; batch git provenance for any that differ.
    let mut differing: Vec<Differing<'_>> = Vec::new();
    for name in &untracked_names {
        let info = catalog.get(name).expect("owner is in catalog");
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
        if disk_hashes == drip_hashes {
            let files = drip_hashes
                .keys()
                .map(|rel| FileStatus {
                    rel: rel.clone(),
                    change: FileChange::Same,
                    native: is_native_path(rel),
                })
                .collect();
            plugins.insert(
                info.name.clone(),
                PluginStatus {
                    name: info.name.clone(),
                    kind: Kind::Same,
                    tracked: false,
                    commit: None,
                    source: None,
                    proven_from_git: false,
                    files,
                    notes: vec!["not recorded in drip.plugins yet".into()],
                    disk,
                },
            );
        } else {
            differing.push(Differing {
                info,
                disk,
                disk_hashes,
            });
        }
    }

    if !differing.is_empty() {
        let drip_only: Vec<&Differing<'_>> =
            differing.iter().filter(|d| d.info.from.is_none()).collect();
        let proven = if drip_only.is_empty() {
            BTreeMap::new()
        } else {
            match find_drip_repo(project) {
                Some(repo) => prove_origins_batch(project, &repo, &drip_only),
                None => BTreeMap::new(),
            }
        };
        let dirty_paths = uncommitted_git_paths(project);
        for item in differing {
            let Differing {
                info,
                disk,
                disk_hashes,
            } = item;
            if let Some((commit, base_hashes)) = proven.get(&info.name) {
                let (kind, files) = compare_three_way(base_hashes, &disk, info);
                let note = format!(
                    "not in drip.plugins; matched Drip commit {}",
                    &commit[..commit.len().min(8)]
                );
                plugins.insert(
                    info.name.clone(),
                    PluginStatus {
                        name: info.name.clone(),
                        kind,
                        tracked: false,
                        commit: Some(commit.clone()),
                        source: None,
                        proven_from_git: true,
                        files,
                        notes: vec![note],
                        disk,
                    },
                );
            } else {
                let status = make_unknown(info, disk, &disk_hashes, &dirty_paths);
                plugins.insert(info.name.clone(), status);
            }
        }
    }

    for entry in own_entries {
        let stem = entry.strip_suffix(".drip").unwrap_or(&entry).to_string();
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
                source: None,
                proven_from_git: false,
                files: Vec::new(),
                notes: vec![format!("plugins/{entry} (app plugin)")],
                disk: BTreeMap::new(),
            },
        );
    }

    Ok(Inspection {
        record,
        record_hash,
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

    // All files of a tracked plugin were deleted by hand.
    if disk.is_empty() && !entry.files.is_empty() {
        return Ok(PluginStatus {
            name: name.to_string(),
            kind: Kind::Gone,
            tracked: true,
            commit: Some(entry.commit.clone()),
            source: entry.source.clone(),
            proven_from_git: false,
            files: Vec::new(),
            notes: vec!["all files deleted from plugins/".into()],
            disk,
        });
    }

    if let Some(src) = &entry.source {
        if let Some(info) = catalog.get(name)
            && info
                .from
                .as_ref()
                .is_some_and(|f| f.address == src.address && f.wanted == src.wanted)
        {
            let (kind, files) = compare_three_way(&entry.files, &disk, info);
            return Ok(PluginStatus {
                name: name.to_string(),
                kind,
                tracked: true,
                commit: Some(entry.commit.clone()),
                source: Some(src.clone()),
                proven_from_git: false,
                files,
                notes: Vec::new(),
                disk,
            });
        }

        if catalog
            .fetched_sources
            .contains(&(src.address.clone(), src.wanted.clone()))
        {
            let app_changed = files_differ_from_base(&disk, &entry.files);
            let mut notes = vec![format!("no longer in {} (kept as-is)", src.address)];
            if app_changed {
                notes.push("has local edits in this app".into());
            }
            return Ok(PluginStatus {
                name: name.to_string(),
                kind: Kind::Removed,
                tracked: true,
                commit: Some(entry.commit.clone()),
                source: Some(src.clone()),
                proven_from_git: false,
                files: Vec::new(),
                notes,
                disk,
            });
        }

        // Offline (`status`, `list`), pinned to a full commit, or unreachable during `sync`:
        // compare disk against the hashes recorded in `drip.plugins`.
        let (kind, files) = compare_offline(&entry.files, &disk);
        return Ok(PluginStatus {
            name: name.to_string(),
            kind,
            tracked: true,
            commit: Some(entry.commit.clone()),
            source: Some(src.clone()),
            proven_from_git: false,
            files,
            notes: Vec::new(),
            disk,
        });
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
            source: None,
            proven_from_git: false,
            files: Vec::new(),
            notes,
            disk,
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
            source: None,
            proven_from_git: false,
            files: Vec::new(),
            notes,
            disk,
        });
    };

    let (kind, files) = compare_three_way(&entry.files, &disk, info);
    Ok(PluginStatus {
        name: name.to_string(),
        kind,
        tracked: true,
        commit: Some(entry.commit.clone()),
        source: None,
        proven_from_git: false,
        files,
        notes: Vec::new(),
        disk,
    })
}

fn make_unknown(
    info: &PluginInfo,
    disk: BTreeMap<String, Vec<u8>>,
    disk_hashes: &BTreeMap<String, String>,
    dirty_paths: &BTreeSet<String>,
) -> PluginStatus {
    let drip_hashes = info.file_hashes();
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

    let mut status = PluginStatus {
        name: info.name.clone(),
        kind: Kind::Unknown,
        tracked: false,
        commit: None,
        source: None,
        proven_from_git: false,
        files,
        notes: Vec::new(),
        disk,
    };
    if status.is_incomplete_add() {
        status.notes.push(format!(
            "incomplete copy (existing files match this Drip; run `drip plugin add {}` to finish)",
            info.name
        ));
    } else {
        status
            .notes
            .push("not in drip.plugins; differs from this Drip and origin cannot be proven".into());
    }
    let has_dirty = info.top_entries().iter().any(|e| {
        dirty_paths
            .iter()
            .any(|p| p == e || p.starts_with(&format!("{e}/")))
    });
    if has_dirty {
        status.notes.push("has uncommitted changes in git".into());
    }
    status
}

fn compare_offline(
    base: &BTreeMap<String, String>,
    disk: &BTreeMap<String, Vec<u8>>,
) -> (Kind, Vec<FileStatus>) {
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

    let mut files = Vec::new();
    let mut any_app = false;
    for rel in paths {
        let change = match (base.get(rel), disk_hashes.get(rel)) {
            (Some(b), Some(d)) if b == d => FileChange::Same,
            (Some(_), Some(_)) => {
                any_app = true;
                FileChange::AppChanged(AppEdit::Modified)
            }
            (Some(_), None) => {
                any_app = true;
                FileChange::AppChanged(AppEdit::Deleted)
            }
            (None, Some(_)) => {
                any_app = true;
                FileChange::AppChanged(AppEdit::Extra)
            }
            (None, None) => unreachable!(),
        };
        files.push(FileStatus {
            rel: rel.to_string(),
            change,
            native: is_native_path(rel),
        });
    }
    let kind = if any_app { Kind::Changed } else { Kind::Same };
    (kind, files)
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

fn files_differ_from_base(
    disk: &BTreeMap<String, Vec<u8>>,
    base: &BTreeMap<String, String>,
) -> bool {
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

const DRIP_PLUGIN_PREFIXES: [&str; 3] = [
    "plugins/",
    "samples/phone/plugins/",
    "samples/weather/plugins/",
];

struct Differing<'a> {
    info: &'a PluginInfo,
    disk: BTreeMap<String, Vec<u8>>,
    disk_hashes: BTreeMap<String, String>,
}

type ProvenMap = BTreeMap<String, (String, BTreeMap<String, String>)>;

/// Fast batched provenance search using git blob OIDs:
/// 1. One `git hash-object` hashes all disk files across all differing untracked plugins.
/// 2. One `git ls-tree` checks `drip.commit` (if present), and one `git log --reverse --raw` replays
///    Drip's plugin history in memory without reading any blob contents.
/// 3. If the app itself has git, one `git log --reverse --raw` replays the app's `plugins/` history.
/// 4. One `git cat-file --batch` reads blob bytes ONLY for the matched commits.
fn prove_origins_batch(
    project: &Path,
    drip_repo: &Path,
    differing: &[&Differing<'_>],
) -> ProvenMap {
    // 1. Compute git blob OID for every disk file in one `git hash-object` call.
    let mut all_rels: Vec<String> = Vec::new();
    for item in differing {
        all_rels.extend(item.disk.keys().cloned());
    }
    let disk_oids = hash_objects(project, &all_rels);
    if disk_oids.is_empty() {
        return BTreeMap::new();
    }

    // Per-plugin target OID tree on disk.
    let mut target_oids: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for item in differing {
        let mut oids = BTreeMap::new();
        for rel in item.disk.keys() {
            if let Some(oid) = disk_oids.get(rel) {
                oids.insert(rel.clone(), oid.clone());
            }
        }
        target_oids.insert(item.info.name.as_str(), oids);
    }

    // 2. Build historical OID snapshots from Drip: first `drip.commit` (if pinned), then full history in one `git log`.
    let mut snapshots: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    if let Ok(text) = fs::read_to_string(project.join(older::FILE)) {
        let pinned = text.trim();
        if pinned.len() >= 7
            && pinned.bytes().all(|b| b.is_ascii_hexdigit())
            && let Some(full) = git_stdout(
                drip_repo,
                &["rev-parse", "--verify", &format!("{pinned}^{{commit}}")],
            )
            && let Some(tree) = ls_tree_oids(
                drip_repo,
                &full,
                &[
                    "plugins",
                    "samples/phone/plugins",
                    "samples/weather/plugins",
                ],
            )
        {
            snapshots.push((full, tree));
        }
    }
    snapshots.extend(replay_raw_history(
        drip_repo,
        &[
            "plugins",
            "samples/phone/plugins",
            "samples/weather/plugins",
        ],
    ));

    // Match helper: given a plugin's expected OID map, find the newest Drip snapshot matching it under any prefix.
    let find_match = |info: &PluginInfo,
                      want: &BTreeMap<String, String>|
     -> Option<(String, BTreeMap<String, String>)> {
        if want.is_empty() {
            return None;
        }
        let tops = info.top_entries();
        for (commit, tree) in &snapshots {
            for prefix in DRIP_PLUGIN_PREFIXES {
                if let Some(sub) = extract_plugin_oids(tree, prefix, &tops)
                    && &sub == want
                {
                    return Some((commit.clone(), sub));
                }
            }
        }
        None
    };

    // Pass A: exact match between current disk files and a Drip commit.
    let mut matched: ProvenMap = BTreeMap::new();
    let mut unmatched: Vec<&PluginInfo> = Vec::new();
    for item in differing {
        let info = item.info;
        let want = &target_oids[info.name.as_str()];
        if let Some(hit) = find_match(info, want) {
            matched.insert(info.name.clone(), hit);
        } else {
            unmatched.push(info);
        }
    }

    // Pass B: for remaining plugins, replay app's own `plugins/` git history in ONE `git log` call.
    if !unmatched.is_empty() && app_has_git(project) {
        let app_prefix = git_stdout(project, &["rev-parse", "--show-prefix"]).unwrap_or_default();
        let app_snaps = replay_raw_history(project, &["plugins"]);
        let strip_prefix = format!("{app_prefix}plugins/");
        for info in unmatched {
            let tops = info.top_entries();
            for (_, app_tree) in &app_snaps {
                if let Some(app_sub) = extract_plugin_oids(app_tree, &strip_prefix, &tops)
                    && let Some(hit) = find_match(info, &app_sub)
                {
                    matched.insert(info.name.clone(), hit);
                    break;
                }
            }
        }
    }

    if matched.is_empty() {
        return BTreeMap::new();
    }

    // 3. Read actual bytes (to compute SHA-256 base hashes) ONLY for the matched blob OIDs, in ONE `cat-file --batch`.
    let needed_oids: BTreeSet<String> = matched
        .values()
        .flat_map(|(_, oids)| oids.values().cloned())
        .collect();
    let sha256_by_oid = batch_sha256_blobs(drip_repo, &needed_oids);

    let mut result = BTreeMap::new();
    for (name, (commit, oids)) in matched {
        let mut base = BTreeMap::new();
        let mut complete = true;
        for (rel, oid) in oids {
            if let Some(sha) = sha256_by_oid.get(&oid) {
                base.insert(rel, sha.clone());
            } else {
                complete = false;
                break;
            }
        }
        if complete {
            result.insert(name, (commit, base));
        }
    }
    result
}

/// Computes git blob OIDs for `rels` under `<project>/plugins/` in one `git hash-object --stdin-paths` call.
fn hash_objects(project: &Path, rels: &[String]) -> BTreeMap<String, String> {
    if rels.is_empty() {
        return BTreeMap::new();
    }
    let Ok(mut child) = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(["hash-object", "--stdin-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return BTreeMap::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        for rel in rels {
            let _ = writeln!(stdin, "plugins/{rel}");
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return BTreeMap::new();
    };
    if !out.status.success() {
        return BTreeMap::new();
    }
    let Ok(text) = String::from_utf8(out.stdout) else {
        return BTreeMap::new();
    };
    rels.iter()
        .zip(text.lines())
        .map(|(rel, oid)| (rel.clone(), oid.trim().to_string()))
        .collect()
}

/// Reads `path -> blob_oid` at a single commit via one `git ls-tree -r`.
fn ls_tree_oids(repo: &Path, commit: &str, paths: &[&str]) -> Option<BTreeMap<String, String>> {
    let mut args = vec!["ls-tree", "-r", commit, "--"];
    args.extend_from_slice(paths);
    let out = git_stdout(repo, &args)?;
    let mut tree = BTreeMap::new();
    for line in out.lines() {
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        let Some(oid) = meta.split_whitespace().nth(2) else {
            continue;
        };
        tree.insert(path.to_string(), oid.to_string());
    }
    Some(tree)
}

/// Replays commit history touching `paths` in one `git log` invocation, returning snapshots newest-first.
fn replay_raw_history(repo: &Path, paths: &[&str]) -> Vec<(String, BTreeMap<String, String>)> {
    let mut args = vec![
        "log",
        "--reverse",
        "--raw",
        "--no-abbrev",
        "--no-renames",
        "-m",
        "--first-parent",
        "--format=COMMIT:%H",
        "--",
    ];
    args.extend_from_slice(paths);
    let Some(out) = git_stdout(repo, &args) else {
        return Vec::new();
    };
    let mut live: BTreeMap<String, String> = BTreeMap::new();
    let mut snapshots: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    let mut cur_commit: Option<String> = None;

    for line in out.lines() {
        if let Some(hash) = line.strip_prefix("COMMIT:") {
            if let Some(prev) = cur_commit.replace(hash.trim().to_string()) {
                snapshots.push((prev, live.clone()));
            }
        } else if let Some((meta, path)) = line.strip_prefix(':').and_then(|s| s.split_once('\t')) {
            let mut parts = meta.split_whitespace();
            let _old_mode = parts.next();
            let new_mode = parts.next();
            let _old_oid = parts.next();
            let Some(new_oid) = parts.next() else {
                continue;
            };
            let Some(status) = parts.next() else {
                continue;
            };
            let path = unquote_git_path(path);
            if status.starts_with('D') || new_mode == Some("120000") {
                live.remove(&path);
            } else {
                live.insert(path, new_oid.to_string());
            }
        }
    }
    if let Some(last) = cur_commit {
        snapshots.push((last, live));
    }
    snapshots.reverse();
    snapshots
}

fn unquote_git_path(path: &str) -> String {
    if let Some(inner) = path.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        inner.replace("\\\\", "\\").replace("\\\"", "\"")
    } else {
        path.to_string()
    }
}

fn extract_plugin_oids(
    tree: &BTreeMap<String, String>,
    prefix: &str,
    tops: &BTreeSet<String>,
) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (path, oid) in tree.range(prefix.to_string()..) {
        let Some(rel) = path.strip_prefix(prefix) else {
            break;
        };
        let top = rel.split('/').next().unwrap_or(rel);
        if tops.contains(top) {
            out.insert(rel.to_string(), oid.clone());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Reads all requested git blobs in ONE `git cat-file --batch` call and returns `oid -> sha256_hex`.
fn batch_sha256_blobs(repo: &Path, oids: &BTreeSet<String>) -> BTreeMap<String, String> {
    if oids.is_empty() {
        return BTreeMap::new();
    }
    let Ok(mut child) = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return BTreeMap::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        for oid in oids {
            let _ = writeln!(stdin, "{oid}");
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return BTreeMap::new();
    };
    if !out.status.success() {
        return BTreeMap::new();
    }
    let buf = out.stdout;
    let mut pos = 0;
    let mut result = BTreeMap::new();
    while pos < buf.len() {
        let Some(nl) = buf[pos..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let header = std::str::from_utf8(&buf[pos..pos + nl]).unwrap_or("");
        pos += nl + 1;
        let parts: Vec<&str> = header.split_whitespace().collect();
        if parts.len() == 3
            && parts[1] == "blob"
            && let Ok(size) = parts[2].parse::<usize>()
        {
            if pos + size > buf.len() {
                break;
            }
            result.insert(parts[0].to_string(), sha256_hex(&buf[pos..pos + size]));
            pos += size;
            if pos < buf.len() && buf[pos] == b'\n' {
                pos += 1;
            }
        }
    }
    result
}

fn app_has_git(project: &Path) -> bool {
    git_stdout(project, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true")
}

/// Returns paths relative to `plugins/` that have uncommitted git edits, in one `git status` call.
fn uncommitted_git_paths(project: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if !app_has_git(project) {
        return out;
    }
    let app_prefix = git_stdout(project, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let strip_prefix = format!("{app_prefix}plugins/");
    let Some(text) = git_stdout(project, &["status", "--porcelain", "--", "plugins"]) else {
        return out;
    };
    for line in text.lines() {
        if line.len() <= 3 {
            continue;
        }
        let path = line[3..].trim();
        let path = path.rsplit_once(" -> ").map_or(path, |(_, to)| to);
        let path = unquote_git_path(path);
        if let Some(rel) = path.strip_prefix(&strip_prefix) {
            out.insert(rel.to_string());
        }
    }
    out
}

fn git_stdout(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    Some(text.trim_end().to_string())
}
