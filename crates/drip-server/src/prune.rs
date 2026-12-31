//! Reclaims old unreferenced module files from a store without breaking any app, channel or build.
//!
//! Only `files/<sha256>` and its paired `files/<sha256>.gz` entries that no app needs and whose
//! modification date is older than `max(older_than, GRACE)` are removed, with patches using either end. Logs, `state`, `papers/`,
//! `sessions/`, `counts/` and `damaged/` are never deleted.
//!
//! The pin set is worked out over all apps in `apps/` before the first file is removed. If any
//! app, log entry, state file, paper, list or file entry cannot be read or understood, `prune`
//! stops and deletes nothing.
//!
//! ## Concurrency with a running server
//!
//! A server may accept releases while `prune` runs. Every order in which a release `R` (needing
//! file `F`) and `prune` `P` can meet:
//!
//! 1. `P` scans `apps/` after `R` writes `log/<n>`: `F` is in `P`'s pin set and is never a
//!    candidate.
//! 2. `P` scans `apps/` before `R` writes `log/<n>`; `R` runs `lacks`, `put` or `take`, which
//!    creates or touches `F` (setting a fresh date in a folder, or putting `F` again in a bucket);
//!    `P` checks `F`'s date again right before removing it and spares `F` because its age is below
//!    `grace` (at least 1 hour).
//! 3. `P` deletes old unpinned `F` before `R` runs `lacks`: `lacks` sees `F` is missing, the
//!    developer uploads `F` fresh, and `R` lands normally.
//! 4. `P` checks `F`'s old date, then `R` runs `lacks` (seeing `F` and touching it), then `P`
//!    removes `F` before `R` runs `take`: `take` fails to read `F` and refuses `R` before any log
//!    entry is written. Retrying `drip release --send` uploads `F` and succeeds.
//! 5. `P` checks `F`'s old date, then all of `lacks`, `take` and `log/<n>` finish while `P` is
//!    paused right before `remove(F)`: `remove(F)` would delete a file needed by the new release.
//!    User confirmation happens before the pre-delete date check so waiting for a person never
//!    widens this gap; only the single `meta` -> `remove` step remains (neither POSIX nor S3 has
//!    an atomic conditional delete on mtime). After the last removal, `apply` reads all app books
//!    once more; if any just-removed file is now needed by an app, it reports the file name and
//!    release loudly and ends with an error telling the operator to run `drip sync` or send the
//!    release again.
//! 6. `R` runs `lacks` (touching `F`), stalls longer than `grace`, `P` deletes `F`, then `R` runs
//!    `take`: `take` fails cleanly before writing the log entry.
//! 7. `R` uploads a new file `G` while `P` runs: either `G` is not in `P`'s listing, or its age is
//!    below `grace`, so `P` spares it.
//! 8. A new app is added after `P` lists `apps/`: its `lacks`/`put`/`take` creates or touches
//!    every file it needs, so `P`'s pre-delete date check spares them.
//! 9. `P` stops mid-way (power loss or signal): no log or state is modified, and running `prune`
//!    again finishes the remaining candidates.
//! 10. Two `prune` runs at once: if one removes `F` first, the other sees `meta == None` (or
//!     `NotFound` ignored by `remove`) and skips it.

use std::collections::{BTreeMap, BTreeSet};

use drip_engine::release::{List, MAX_SIGNATURE, Name, file_path, packed_file_path, sha256};
use drip_release::{BackTo, Went};

use crate::state::{Book, State, is_app};
use crate::store::{Meta, Store};

/// Default number of newest distinct code releases kept per app.
pub const DEFAULT_KEEP: usize = 10;
/// Default age threshold (30 days) before an unpinned module may be removed.
pub const DEFAULT_OLDER_THAN: u64 = 30 * 86_400;
/// Shortest allowed `--older-than` (1 day).
pub const MIN_OLDER_THAN: u64 = 86_400;
/// Minimum age (1 hour) before an unpinned file may be deleted, protecting in-flight uploads.
pub const GRACE: u64 = 3_600;
/// Papers read per batch so buckets don't make one request per paper.
const BATCH: usize = 64;

/// Settings for a `prune` run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PruneOptions {
    /// Newest distinct code releases to keep per app (must be at least 1).
    pub keep: usize,
    /// Age threshold in seconds (releases newer than this and files newer than `max(this, GRACE)` are kept).
    pub older_than: u64,
}

impl Default for PruneOptions {
    fn default() -> Self {
        PruneOptions {
            keep: DEFAULT_KEEP,
            older_than: DEFAULT_OLDER_THAN,
        }
    }
}

/// One module or patch (plain file, packed `.gz`, or both) chosen for deletion by [`plan`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub name: Name,
    /// A patch goes with either of the two modules it joins.
    pub from: Option<Name>,
    /// Plain `files/<sha256>`, or `files/<sha256>.gz` when only the packed copy exists.
    pub path: String,
    /// Paired `files/<sha256>.gz` when both plain and packed copies exist.
    pub packed: Option<String>,
    pub size: u64,
}

/// Read-only result of scanning all apps and `files/` before any deletion.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PrunePlan {
    pub options: PruneOptions,
    pub apps: usize,
    pub kept_files: usize,
    pub kept_bytes: u64,
    pub recent_files: usize,
    pub recent_bytes: u64,
    pub remove: Vec<Candidate>,
    pub grace: u64,
}

impl PrunePlan {
    /// Total bytes that would be freed if every candidate is still old when removed.
    pub fn remove_bytes(&self) -> u64 {
        self.remove
            .iter()
            .fold(0u64, |sum, it| sum.saturating_add(it.size))
    }
}

/// Result of carrying out a [`PrunePlan`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PruneDone {
    pub removed: usize,
    pub freed_bytes: u64,
    /// Candidates spared because a concurrent release refreshed their date before deletion.
    pub spared: usize,
}

/// Computes the complete pin set across every app in the store and lists what may be deleted.
/// Strictly read-only: never modifies the store and aborts on any unreadable or unknown file.
pub fn plan(store: &dyn Store, options: PruneOptions, now: u64) -> Result<PrunePlan, String> {
    if options.keep < 1 {
        return Err("`--keep` must be at least 1".into());
    }
    let apps = store.list("apps").map_err(|error| at("apps", error))?;
    for app in &apps {
        if !is_app(app) {
            return Err(format!(
                "Unrecognized entry `apps/{app}`; refusing to prune"
            ));
        }
    }
    let mut pinned = BTreeSet::new();
    for app in &apps {
        let book = read_book(store, app)?;
        pin_app(store, &book.state, options, now, &mut pinned)?;
    }
    let grace = options.older_than.max(GRACE);
    let entries = store
        .list_meta("files")
        .map_err(|error| at("files", error))?;
    let mut grouped: BTreeMap<Name, (Option<Meta>, Option<Meta>)> = BTreeMap::new();
    for (name, meta) in entries {
        let Some((hash, is_packed)) = parse_file_entry(&name) else {
            return Err(format!(
                "Unrecognized file `files/{name}`; refusing to prune"
            ));
        };
        let pair = grouped.entry(hash).or_default();
        if is_packed {
            pair.1 = Some(meta);
        } else {
            pair.0 = Some(meta);
        }
    }
    let mut remaining: BTreeSet<Name> = grouped.keys().copied().collect();
    let mut kept_files = 0usize;
    let mut kept_bytes = 0u64;
    let mut recent_files = 0usize;
    let mut recent_bytes = 0u64;
    let mut remove = vec![];
    for (hash, (plain, packed)) in grouped {
        let size = plain
            .map_or(0, |it| it.size)
            .saturating_add(packed.map_or(0, |it| it.size));
        // Plain and `.gz` stay and go together: if either is within `grace`, spare both.
        let newest = match (plain, packed) {
            (Some(a), Some(b)) => a.modified.max(b.modified),
            (Some(a), None) | (None, Some(a)) => a.modified,
            (None, None) => continue,
        };
        if pinned.contains(&hash) {
            kept_files += 1;
            kept_bytes = kept_bytes.saturating_add(size);
        } else if now.saturating_sub(newest) < grace {
            recent_files += 1;
            recent_bytes = recent_bytes.saturating_add(size);
        } else {
            let (path, packed_path) = match (plain, packed) {
                (Some(_), Some(_)) => (file_path(hash), Some(packed_file_path(hash))),
                (Some(_), None) => (file_path(hash), None),
                (None, Some(_)) => (packed_file_path(hash), None),
                (None, None) => continue,
            };
            remaining.remove(&hash);
            remove.push(Candidate {
                name: hash,
                from: None,
                path,
                packed: packed_path,
                size,
            });
        }
    }
    // Scan before any deletion. A previous prune may have stopped between a module
    // and its patches. Pair a lone plain or packed file with its missing half too.
    for folder in store
        .list("patches")
        .map_err(|error| at("patches", error))?
    {
        let from = Name::read(&folder)
            .filter(|it| it.to_string() == folder)
            .ok_or_else(|| {
                format!("Unrecognized patch folder `patches/{folder}`; refusing to prune")
            })?;
        let folder = format!("patches/{folder}");
        let mut patches = BTreeMap::new();
        for (name, meta) in store
            .list_meta(&folder)
            .map_err(|error| at(&folder, error))?
        {
            let path = format!("{folder}/{name}");
            let (to, packed) = parse_file_entry(&name)
                .filter(|(hash, _)| hash.to_string() == name.trim_end_matches(".gz"))
                .ok_or_else(|| format!("Unrecognized patch `{path}`; refusing to prune"))?;
            let pair = patches.entry(to).or_insert(Candidate {
                name: to,
                from: Some(from),
                path: String::new(),
                packed: None,
                size: 0,
            });
            if packed {
                pair.packed = Some(path);
            } else {
                pair.path = path;
            }
            pair.size = pair.size.saturating_add(meta.size);
        }
        for (to, mut patch) in patches {
            if remaining.contains(&from) && remaining.contains(&to) {
                kept_files += 1;
                kept_bytes = kept_bytes.saturating_add(patch.size);
            } else {
                if patch.path.is_empty() {
                    patch.path = patch.packed.take().expect("one of the two");
                }
                remove.push(patch);
            }
        }
    }
    Ok(PrunePlan {
        options,
        apps: apps.len(),
        kept_files,
        kept_bytes,
        recent_files,
        recent_bytes,
        remove,
        grace,
    })
}

/// Deletes the candidates in `plan`, checking each file's date again right before removing it.
/// After the last removal, re-reads every app's book; if a release landed in the narrow gap
/// between the date check and removal and now needs a just-removed file, returns a loud error
/// naming the file and release.
pub fn apply(
    store: &dyn Store,
    plan: &PrunePlan,
    now: &dyn Fn() -> u64,
) -> Result<PruneDone, String> {
    let mut done = PruneDone::default();
    let mut removed_hashes = BTreeSet::new();
    for candidate in &plan.remove {
        let packed_meta = match &candidate.packed {
            Some(path) => store.meta(path).map_err(|error| at(path, error))?,
            None => None,
        };
        let plain_meta = store
            .meta(&candidate.path)
            .map_err(|error| at(&candidate.path, error))?;
        if plain_meta.is_none() && packed_meta.is_none() {
            continue;
        }
        let current = now();
        let is_recent = |meta: Meta| current.saturating_sub(meta.modified) < plan.grace;
        let spare = if let Some(from) = candidate.from {
            // A concurrent release may have saved a module from removal. A patch
            // needs no grace period of its own once one end has gone.
            let here = |name| {
                let path = file_path(name);
                store
                    .meta(&path)
                    .map(|it| it.is_some())
                    .map_err(|error| at(&path, error))
            };
            here(from)? && here(candidate.name)?
        } else {
            plain_meta.is_some_and(is_recent) || packed_meta.is_some_and(is_recent)
        };
        if spare {
            done.spared += 1;
            continue;
        }
        // Remove `.gz` before the plain file so a power loss mid-way never leaves only `.gz`.
        let mut freed = 0u64;
        if let (Some(path), Some(meta)) = (&candidate.packed, packed_meta) {
            store.remove(path).map_err(|error| at(path, error))?;
            freed = freed.saturating_add(meta.size);
        }
        if let Some(meta) = plain_meta {
            store
                .remove(&candidate.path)
                .map_err(|error| at(&candidate.path, error))?;
            freed = freed.saturating_add(meta.size);
        }
        if candidate.from.is_none() {
            removed_hashes.insert(candidate.name);
        }
        done.removed += 1;
        done.freed_bytes = done.freed_bytes.saturating_add(freed);
    }
    if !removed_hashes.is_empty() {
        verify_after_remove(store, plan.options, now(), &removed_hashes)?;
    }
    Ok(done)
}

/// Re-reads all apps after removals to detect race #5 (a release landing between `meta` and `remove`).
fn verify_after_remove(
    store: &dyn Store,
    options: PruneOptions,
    now: u64,
    removed: &BTreeSet<Name>,
) -> Result<(), String> {
    let apps = store.list("apps").map_err(|error| at("apps", error))?;
    let mut affected: BTreeSet<(String, u64, Name)> = BTreeSet::new();
    for app in &apps {
        if !is_app(app) {
            return Err(format!(
                "Post-prune check found unrecognized entry `apps/{app}`"
            ));
        }
        let book = read_book(store, app)?;
        let mut pinned_by_release = BTreeMap::new();
        collect_app_pins(store, &book.state, options, now, &mut pinned_by_release)?;
        for (hash, releases) in pinned_by_release {
            if removed.contains(&hash) {
                for release in releases {
                    affected.insert((app.clone(), release, hash));
                }
            }
        }
    }
    if affected.is_empty() {
        return Ok(());
    }
    let mut lines = Vec::new();
    for (app, release, hash) in affected {
        lines.push(format!(
            "ERROR: removed files/{hash}, which {app} release {release} now needs (a release landed during prune)"
        ));
    }
    lines.push(
        "  Fix: run `drip sync` from a computer that has the release, or send the release again to restore the missing file(s)"
            .into(),
    );
    Err(lines.join("\n"))
}

/// Adds every module and air-asset hash referenced by one decoded release list to `pinned`.
fn pin_list(list: &List, pinned: &mut BTreeSet<Name>) {
    pinned.extend(list.files.iter().map(|it| it.name));
    pinned.extend(list.air_assets.values().map(|it| it.name));
}

/// Adds every module hash needed by one app to `pinned`.
fn pin_app(
    store: &dyn Store,
    state: &State,
    options: PruneOptions,
    now: u64,
    pinned: &mut BTreeSet<Name>,
) -> Result<(), String> {
    let mut by_release = BTreeMap::new();
    collect_app_pins(store, state, options, now, &mut by_release)?;
    pinned.extend(by_release.into_keys());
    Ok(())
}

fn collect_app_pins(
    store: &dyn Store,
    state: &State,
    options: PruneOptions,
    now: u64,
    pinned: &mut BTreeMap<Name, BTreeSet<u64>>,
) -> Result<(), String> {
    let app = &state.app;
    let live_signed = state.live_papers();
    let cutoff = now.saturating_sub(options.older_than);

    let mut distinct_codes = BTreeSet::new();
    let mut kept_slips = vec![];
    for (_, slip) in state.slips.values().rev() {
        // Active previews stay pinned via `live_papers`; ended previews may be pruned like any
        // other unreferenced module without consuming the `--keep` rollback window.
        if slip.preview.is_some() {
            continue;
        }
        let code = match (slip.back_to, slip.refresh_of) {
            (Some(BackTo::Release(to)), _) => Some(to),
            (Some(BackTo::App), _) => None,
            (_, Some(of)) => {
                if state.is_to_app(of) {
                    None
                } else {
                    Some(state.base_release(of))
                }
            }
            (None, None) => Some(slip.number),
        };
        let in_keep = match code {
            Some(code) => distinct_codes.len() < options.keep || distinct_codes.contains(&code),
            None => true,
        };
        let in_age = slip.at >= cutoff;
        if in_keep && let Some(code) = code {
            distinct_codes.insert(code);
        }
        if in_keep || in_age {
            kept_slips.push(slip);
        }
    }

    // Collect every paper we need so buckets can read them in batches.
    let mut needed_papers: BTreeSet<Name> = live_signed.clone();
    for (_, slip) in state.slips.values() {
        if let Some((_, build_list, _)) = slip.build {
            needed_papers.insert(build_list);
        }
    }
    for slip in &kept_slips {
        for listed in &slip.lists {
            match listed.went {
                Went::Air(signed) => {
                    needed_papers.insert(signed);
                }
                Went::Inside | Went::Past => {
                    needed_papers.insert(listed.list);
                }
            }
        }
    }

    let papers = read_papers(store, app, &needed_papers)?;

    // 1 & 2. Every list served to phones (`shown`) or scheduled (`waiting`).
    for signed in &live_signed {
        let bytes = &papers[signed];
        let list = decode_signed_list(app, *signed, bytes)?;
        let mut names = BTreeSet::new();
        pin_list(&list, &mut names);
        for name in names {
            pinned.entry(name).or_default().insert(list.number);
        }
    }

    // 3. Every app build recorded in `slips`.
    for (_, slip) in state.slips.values() {
        if let Some((_, build_list, _)) = slip.build {
            let bytes = &papers[&build_list];
            let list = List::decode(bytes).map_err(|why| {
                format!("apps/{app}/papers/{build_list} cannot be read as a list: {why}")
            })?;
            let mut names = BTreeSet::new();
            pin_list(&list, &mut names);
            for name in names {
                pinned.entry(name).or_default().insert(list.number);
            }
        }
    }

    // 4. Every list of the newest `keep` distinct code releases or within `older_than`.
    for slip in kept_slips {
        for listed in &slip.lists {
            let bytes = slip.list(listed.list, |name| {
                papers
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| format!("apps/{app}/papers/{name} is missing"))
            })?;
            let list = List::decode(&bytes).map_err(|why| {
                format!(
                    "The list {} of release {} in {app} cannot be read: {why}",
                    listed.list, slip.number
                )
            })?;
            let mut names = BTreeSet::new();
            pin_list(&list, &mut names);
            for name in names {
                pinned.entry(name).or_default().insert(list.number);
            }
        }
    }

    Ok(())
}

/// Reads and verifies SHA-256 for every requested paper of an app.
fn read_papers(
    store: &dyn Store,
    app: &str,
    names: &BTreeSet<Name>,
) -> Result<BTreeMap<Name, Vec<u8>>, String> {
    let names: Vec<Name> = names.iter().copied().collect();
    let mut out = BTreeMap::new();
    for chunk in names.chunks(BATCH) {
        let paths: Vec<String> = chunk
            .iter()
            .map(|name| format!("apps/{app}/papers/{name}"))
            .collect();
        let all = store
            .read_all(&paths)
            .map_err(|error| at(&paths[0], error))?;
        for ((name, path), bytes) in chunk.iter().zip(&paths).zip(all) {
            let bytes = bytes.ok_or_else(|| format!("{path} is missing; refusing to prune"))?;
            if sha256(&bytes) != *name {
                return Err(format!("{path} is damaged; refusing to prune"));
            }
            out.insert(*name, bytes);
        }
    }
    Ok(out)
}

fn decode_signed_list(app: &str, paper: Name, bytes: &[u8]) -> Result<List, String> {
    let wrong = |why: &str| format!("apps/{app}/papers/{paper} {why}; refusing to prune");
    let (length, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or_else(|| wrong("is truncated"))?;
    let length = u32::from_le_bytes(*length) as usize;
    if length > MAX_SIGNATURE {
        return Err(wrong("has an invalid signature length"));
    }
    let unsigned = rest.get(length..).ok_or_else(|| wrong("is truncated"))?;
    List::decode(unsigned).map_err(|why| wrong(&format!("cannot be read as a list: {why}")))
}

/// Reads an app's complete `Book` without writing or mending anything in the store.
fn read_book(store: &dyn Store, app: &str) -> Result<Book, String> {
    let log_dir = format!("apps/{app}/log");
    let names = store.list(&log_dir).map_err(|error| at(&log_dir, error))?;
    let mut last = 0u64;
    for name in &names {
        let number = name
            .parse::<u64>()
            .ok()
            .filter(|n| *n >= 1 && n.to_string() == *name)
            .ok_or_else(|| {
                format!("Unrecognized log file `{log_dir}/{name}`; refusing to prune")
            })?;
        last = last.max(number);
    }
    if last == 0 {
        return Err(format!("`{log_dir}` has no log entries; refusing to prune"));
    }

    let state_path = format!("apps/{app}/state");
    let state_bytes = store
        .read(&state_path)
        .map_err(|error| at(&state_path, error))?;
    let mut book = if let Some(bytes) = state_bytes {
        let book = Book::read(&bytes)
            .filter(|it| it.state.app == app)
            .ok_or_else(|| format!("{state_path} is damaged; refusing to prune"))?;
        if book.count() > last {
            return Err(format!(
                "{state_path} is ahead of `{log_dir}`; refusing to prune"
            ));
        }
        let anchor_path = format!("{log_dir}/{}", book.count());
        let anchor = store
            .read(&anchor_path)
            .map_err(|error| at(&anchor_path, error))?
            .ok_or_else(|| format!("{anchor_path} is missing; refusing to prune"))?;
        if sha256(&anchor) != book.last() {
            return Err(format!(
                "{state_path} does not match {anchor_path}; refusing to prune"
            ));
        }
        Some(book)
    } else {
        None
    };

    let start = book.as_ref().map_or(1, |it| it.count() + 1);
    if start <= last {
        let paths: Vec<String> = (start..=last).map(|n| format!("{log_dir}/{n}")).collect();
        for chunk in paths.chunks(BATCH) {
            let texts = store
                .read_all(chunk)
                .map_err(|error| at(&chunk[0], error))?;
            for (path, bytes) in chunk.iter().zip(texts) {
                let bytes = bytes.ok_or_else(|| format!("{path} is missing; refusing to prune"))?;
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| format!("{path} is damaged; refusing to prune"))?;
                append_entry(&mut book, app, path, text)?;
            }
        }
    }

    // Also pick up any log entry written right after `list(log_dir)` finished.
    let mut next_number = last + 1;
    loop {
        let path = format!("{log_dir}/{next_number}");
        let Some(bytes) = store.read(&path).map_err(|error| at(&path, error))? else {
            break;
        };
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| format!("{path} is damaged; refusing to prune"))?;
        append_entry(&mut book, app, &path, text)?;
        next_number += 1;
    }

    book.ok_or_else(|| format!("`{log_dir}` could not be read; refusing to prune"))
}

fn append_entry(book: &mut Option<Book>, app: &str, path: &str, text: &str) -> Result<(), String> {
    match book {
        None => {
            let first = Book::new(text)
                .filter(|it| it.state.app == app)
                .ok_or_else(|| format!("{path} is damaged; refusing to prune"))?;
            *book = Some(first);
        }
        Some(existing) => {
            existing
                .add(text)
                .ok_or_else(|| format!("{path} is damaged; refusing to prune"))?;
        }
    }
    Ok(())
}

fn parse_file_entry(name: &str) -> Option<(Name, bool)> {
    if let Some(stem) = name.strip_suffix(".gz") {
        Name::read(stem).map(|hash| (hash, true))
    } else {
        Name::read(name).map(|hash| (hash, false))
    }
}

fn at(path: &str, error: std::io::Error) -> String {
    format!("{path}: {error}")
}
