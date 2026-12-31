//! `drip release --diff [--full]`: compares the planned release against what phones already run.
//! Needs no signing key and no server, and never prints any environment value.

use crate::release::Kept;
use drip_code::exports::{Constant, Export};
use drip_compiler::Lines;
use drip_engine::release::{Feature, Kind, List, Name, Type, Weight};
use drip_release::{About, Plan, Release, Way, runs};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;

/// Environment changes between the previous release and this build: names only, never values.
#[derive(Default)]
pub struct EnvDiff {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl EnvDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Formats the release diff across all planned over-the-air groups (and any new store build).
pub fn show(
    kept: &Kept,
    plan: &Plan,
    new_lines: &BTreeMap<Name, Vec<u8>>,
    about: &About,
    env: &EnvDiff,
    full: bool,
) -> String {
    let mut out = String::new();
    let mut shown_any = false;

    for group in &plan.groups {
        let Way::Air(release) = &group.way else {
            continue;
        };
        let Some(&first_number) = group.builds.first() else {
            continue;
        };
        let Some(first_build) = kept.builds.iter().find(|it| it.number == first_number) else {
            continue;
        };
        let prev = previous_sent(kept, first_build);
        let builds = join_builds(&group.builds);
        let prev_version = kept.history.version(prev.number);
        let note = prev_note(kept, prev);
        let _ = writeln!(
            out,
            "\nDiff for {builds} (vs release {}, version {prev_version}{note}):",
            prev.number
        );
        diff_lists(
            &mut out,
            kept,
            prev,
            Some(&first_build.app.list),
            release,
            new_lines,
            about,
            env,
            full,
        );
        shown_any = true;
    }

    if let Some(store) = &plan.store {
        if let Some(prev_build) = kept.builds.iter().max_by_key(|it| it.number) {
            let prev = previous_sent(kept, prev_build);
            let prev_version = kept.history.version(prev.number);
            let note = prev_note(kept, prev);
            let _ = writeln!(
                out,
                "\nDiff for store build {} (vs release {}, version {prev_version}{note}):",
                store.build, prev.number
            );
            diff_lists(
                &mut out,
                kept,
                prev,
                Some(&prev_build.app.list),
                &store.inside,
                new_lines,
                about,
                env,
                full,
            );
        } else {
            let _ = writeln!(
                out,
                "\nDiff for store build {} (first release):",
                store.build
            );
            let empty = List::default();
            diff_lists(
                &mut out,
                kept,
                &empty,
                None,
                &store.inside,
                new_lines,
                about,
                env,
                full,
            );
        }
        shown_any = true;
    }

    if !shown_any && (!env.is_empty() || about.weight != Weight::Usual || !about.notes.is_empty()) {
        out.push('\n');
        write_about(&mut out, about);
        write_env(&mut out, env);
    }

    out
}

fn prev_note(kept: &Kept, prev: &List) -> String {
    match (prev.to_app, kept.history.refresh_of(prev.number)) {
        (true, Some(of)) => format!(", refresh of release {of}, back to app"),
        (true, None) => ", back to app".into(),
        (false, Some(of)) => format!(", refresh of release {of}"),
        (false, None) => String::new(),
    }
}

fn previous_sent<'a>(kept: &'a Kept, build: &'a drip_release::Build) -> &'a List {
    let running = runs(build, &kept.sent, &kept.history);
    // `runs` returns `build.app.list` (every capability the build supports) before any OTA release
    // has landed; prefer the matching `sent/<n>-<short>.list` so features and permissions compare
    // what the previous release actually used, not everything the APK supports.
    kept.sent
        .iter()
        .find(|it| it.number == running.number && it.made_for == running.made_for)
        .unwrap_or(running)
}

fn join_builds(builds: &[u32]) -> String {
    let numbers: Vec<String> = builds.iter().map(u32::to_string).collect();
    if numbers.len() == 1 {
        format!("build {}", numbers[0])
    } else {
        format!("builds {}", numbers.join(", "))
    }
}

#[allow(clippy::too_many_arguments)]
fn diff_lists(
    out: &mut String,
    kept: &Kept,
    prev: &List,
    inside: Option<&List>,
    next_release: &Release,
    new_lines: &BTreeMap<Name, Vec<u8>>,
    about: &About,
    env: &EnvDiff,
    full: bool,
) {
    let next = &next_release.list;

    // Sources (from `.lines` files; never includes `.env` values).
    write_sources(out, kept, prev, inside, next, new_lines, full);

    // Module size delta (plain bytes). When `prev` is `to_app`, phones run `inside`'s module.
    let prev_files = match inside {
        Some(build) if prev.to_app => &build.files,
        _ => &prev.files,
    };
    let prev_bytes: u64 = prev_files.iter().map(|it| u64::from(it.size)).sum();
    let next_bytes: u64 = next.files.iter().map(|it| u64::from(it.size)).sum();
    if prev.number == 0 {
        let _ = writeln!(out, "  Size: {next_bytes} bytes");
    } else if prev_bytes == next_bytes {
        let _ = writeln!(out, "  Size: {next_bytes} bytes (unchanged)");
    } else {
        let delta = next_bytes as i64 - prev_bytes as i64;
        let _ = writeln!(
            out,
            "  Size: {prev_bytes} -> {next_bytes} bytes ({delta:+})"
        );
    }

    // Pictures over the air (`air_assets`).
    for (path, asset) in &next.air_assets {
        match prev.air_assets.get(path) {
            None => {
                let _ = writeln!(
                    out,
                    "  + picture: {path} ({} bytes, {}x{})",
                    asset.size, asset.width, asset.height
                );
            }
            Some(old) if old != asset => {
                let delta = i64::from(asset.size) - i64::from(old.size);
                let _ = writeln!(
                    out,
                    "  ~ picture: {path} ({} -> {} bytes, {delta:+})",
                    old.size, asset.size
                );
            }
            _ => {}
        }
    }
    for (path, old) in &prev.air_assets {
        if !next.air_assets.contains_key(path) {
            let _ = writeln!(out, "  - picture: {path} ({} bytes)", old.size);
        }
    }

    // Features.
    for (feature, look) in &next.features {
        match prev.features.get(feature) {
            None => {
                let _ = writeln!(out, "  + feature: {}", format_feature(feature));
            }
            Some(old_look) if old_look != look => {
                let _ = writeln!(out, "  ~ feature: {} (changed)", format_feature(feature));
            }
            _ => {}
        }
    }
    for feature in prev.features.keys() {
        if !next.features.contains_key(feature) {
            let _ = writeln!(out, "  - feature: {}", format_feature(feature));
        }
    }

    // Hosts.
    for host in next.hosts.difference(&prev.hosts) {
        let _ = writeln!(out, "  + host: {host}");
    }
    for host in prev.hosts.difference(&next.hosts) {
        let _ = writeln!(out, "  - host: {host}");
    }

    // Permissions.
    for permission in next.permissions.difference(&prev.permissions) {
        let _ = writeln!(out, "  + permission: {permission}");
    }
    for permission in prev.permissions.difference(&next.permissions) {
        let _ = writeln!(out, "  - permission: {permission}");
    }

    // Saved values.
    for (name, ty) in &next.saved {
        match prev.saved.get(name) {
            None => {
                let _ = writeln!(out, "  + saved: {name} ({})", format_type(ty));
            }
            Some(old_ty) if old_ty != ty => {
                let _ = writeln!(
                    out,
                    "  ~ saved: {name} ({} -> {})",
                    format_type(old_ty),
                    format_type(ty)
                );
            }
            _ => {}
        }
    }
    for (name, ty) in &prev.saved {
        if !next.saved.contains_key(name) {
            let _ = writeln!(out, "  - saved: {name} ({})", format_type(ty));
        }
    }

    // Gone saved values.
    for name in next.gone.difference(&prev.gone) {
        let _ = writeln!(out, "  + gone: {name}");
    }
    for name in prev.gone.difference(&next.gone) {
        let _ = writeln!(out, "  - gone: {name}");
    }

    // What phones put back.
    for (name, (from, to)) in &next.restore {
        if prev.restore.get(name) != Some(&(*from, *to)) {
            let _ = writeln!(out, "  + restore: {name} ({from}-{to})");
        }
    }

    // Exports (switches and other plugin defaults).
    let prev_exports = exports_map(&prev.exports);
    let next_exports = exports_map(&next.exports);
    for (key, value) in &next_exports {
        match prev_exports.get(key) {
            None => {
                let _ = writeln!(
                    out,
                    "  + export: {}.{} = {}",
                    key.0,
                    key.1,
                    format_constant(value)
                );
            }
            Some(old_value) if old_value != value => {
                let _ = writeln!(
                    out,
                    "  ~ export: {}.{}: {} -> {}",
                    key.0,
                    key.1,
                    format_constant(old_value),
                    format_constant(value)
                );
            }
            _ => {}
        }
    }
    for (key, value) in &prev_exports {
        if !next_exports.contains_key(key) {
            let _ = writeln!(
                out,
                "  - export: {}.{} ({})",
                key.0,
                key.1,
                format_constant(value)
            );
        }
    }

    write_about(out, about);
    write_env(out, env);
}

fn write_about(out: &mut String, about: &About) {
    if about.weight != Weight::Usual {
        let word = match about.weight {
            Weight::Usual => "usual",
            Weight::Important => "important",
            Weight::Urgent => "urgent",
        };
        let _ = writeln!(out, "  Weight: {word}");
    }
    for (language, note) in &about.notes {
        let _ = writeln!(out, "  Note ({language}): {note}");
    }
}

fn write_env(out: &mut String, env: &EnvDiff) {
    // Only environment names are ever printed, never values.
    for name in &env.added {
        let _ = writeln!(out, "  + env: {name} (set)");
    }
    for name in &env.changed {
        let _ = writeln!(out, "  ~ env: {name} (changed)");
    }
    for name in &env.removed {
        let _ = writeln!(out, "  - env: {name} (removed)");
    }
}

fn write_sources(
    out: &mut String,
    kept: &Kept,
    prev: &List,
    inside: Option<&List>,
    next: &List,
    new_lines: &BTreeMap<Name, Vec<u8>>,
    full: bool,
) {
    let next_sources = next
        .files
        .first()
        .and_then(|file| new_lines.get(&file.name))
        .and_then(|bytes| Lines::decode(bytes))
        .map(source_map);
    let Some(next_sources) = next_sources else {
        let _ = writeln!(out, "  Sources: unavailable");
        return;
    };
    let prev_sources = if prev.number == 0 {
        Some(BTreeMap::new())
    } else {
        fs::read(kept.lines_of(prev))
            .ok()
            .or_else(|| {
                inside
                    .filter(|_| prev.to_app)
                    .and_then(|build| fs::read(kept.lines_of(build)).ok())
            })
            .and_then(|bytes| Lines::decode(&bytes))
            .map(source_map)
    };
    let Some(prev_sources) = prev_sources else {
        let _ = writeln!(
            out,
            "  Sources: previous lines file (`{}`) is not on disk",
            kept.lines_of(prev).display()
        );
        return;
    };

    let all_paths: BTreeSet<&String> = prev_sources.keys().chain(next_sources.keys()).collect();
    let mut changed_any = false;
    let mut full_hunks = String::new();

    for path in all_paths {
        match (prev_sources.get(path), next_sources.get(path)) {
            (None, Some(new_text)) => {
                changed_any = true;
                let added = split_lines(new_text);
                let _ = writeln!(out, "  + {path} (+{} lines)", added.len());
                if full {
                    write_unified(&mut full_hunks, path, &[], &added);
                }
            }
            (Some(old_text), None) => {
                changed_any = true;
                let removed = split_lines(old_text);
                let _ = writeln!(out, "  - {path} (-{} lines)", removed.len());
                if full {
                    write_unified(&mut full_hunks, path, &removed, &[]);
                }
            }
            (Some(old_text), Some(new_text)) if old_text != new_text => {
                changed_any = true;
                let old_lines = split_lines(old_text);
                let new_lines = split_lines(new_text);
                let ops = diff_lines(&old_lines, &new_lines);
                let added = ops.iter().filter(|it| matches!(it, Op::Add(_))).count();
                let removed = ops.iter().filter(|it| matches!(it, Op::Remove(_))).count();
                let _ = writeln!(out, "  ~ {path} (+{added} -{removed})");
                if full {
                    write_unified_ops(&mut full_hunks, path, &ops);
                }
            }
            _ => {}
        }
    }

    if !changed_any {
        let _ = writeln!(out, "  Sources: no changes");
    } else if full && !full_hunks.is_empty() {
        out.push_str(&full_hunks);
    }
}

fn source_map(lines: Lines) -> BTreeMap<String, String> {
    lines.files().iter().cloned().collect()
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        vec![]
    } else {
        text.lines().collect()
    }
}

fn exports_map(exports: &[Export]) -> BTreeMap<(&str, &str), &Constant> {
    exports
        .iter()
        .map(|it| ((it.plugin.as_str(), it.name.as_str()), &it.value))
        .collect()
}

fn format_feature(feature: &Feature) -> String {
    let label = match feature.kind {
        Kind::Code => "code format",
        Kind::Effect | Kind::Tell => "effect",
        Kind::Part => "part",
        Kind::Event => "event",
        Kind::Asset => "asset",
        Kind::Engine => "engine",
        Kind::Android => "android",
        Kind::Extends => "extends",
    };
    format!("{label} {}", feature.name)
}

fn format_type(ty: &Type) -> String {
    match ty {
        Type::Nil => "nil".into(),
        Type::Int => "int".into(),
        Type::Num => "num".into(),
        Type::Bool => "bool".into(),
        Type::Text => "text".into(),
        Type::Duration => "duration".into(),
        Type::Time => "time".into(),
        Type::Date => "date".into(),
        Type::List(inner) => format!("[{}]", format_type(inner)),
        Type::Opt(inner) => format!("{}?", format_type(inner)),
        Type::Private(inner) => format!("private {}", format_type(inner)),
        Type::Map(key, value) => format!("[{}: {}]", format_type(key), format_type(value)),
        Type::Fail(ok, err) => format!("{}!{}", format_type(ok), format_type(err)),
        Type::Func(inputs, result) => {
            let parts: Vec<String> = inputs.iter().map(format_type).collect();
            format!("({}) -> {}", parts.join(", "), format_type(result))
        }
        Type::Named(name) => name.clone(),
    }
}

fn format_constant(constant: &Constant) -> String {
    match constant {
        Constant::Bool(yes) => if *yes { "true" } else { "false" }.into(),
        Constant::Int(number) => number.to_string(),
        Constant::Num(bits) => format!("{}", f64::from_bits(*bits)),
        Constant::Text(text) => format!("{text:?}"),
        Constant::Choice { ty, case, .. } => format!("{ty}.{case}"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op<'a> {
    Same(&'a str),
    Remove(&'a str),
    Add(&'a str),
}

/// Computes a minimal line diff using Myers' O(ND) shortest edit script algorithm.
/// Falls back to a coarse replace if edits exceed the cap so huge generated files stay fast.
fn diff_lines<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Op<'a>> {
    // Strip common prefix and suffix first so small edits in large files stay tiny.
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let old_mid_end = old.len();
    let new_mid_end = new.len();
    let suffix = old[prefix..old_mid_end]
        .iter()
        .rev()
        .zip(new[prefix..new_mid_end].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();

    let mut ops = Vec::with_capacity(old.len().max(new.len()));
    for line in &old[..prefix] {
        ops.push(Op::Same(line));
    }
    let old_slice = &old[prefix..old.len() - suffix];
    let new_slice = &new[prefix..new.len() - suffix];
    ops.extend(myers(old_slice, new_slice));
    for line in &old[old.len() - suffix..] {
        ops.push(Op::Same(line));
    }
    ops
}

fn myers<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Op<'a>> {
    let old_len = old.len();
    let new_len = new.len();
    if old_len == 0 {
        return new.iter().copied().map(Op::Add).collect();
    }
    if new_len == 0 {
        return old.iter().copied().map(Op::Remove).collect();
    }
    let max_edit = (old_len + new_len).min(2_048);
    let offset = max_edit as isize;
    let width = 2 * max_edit + 1;
    let mut frontier = vec![0usize; width];
    let mut trace: Vec<Vec<usize>> = Vec::new();

    'search: for distance in 0..=max_edit {
        trace.push(frontier.clone());
        let dist = distance as isize;
        let mut diag = -dist;
        while diag <= dist {
            let slot = (diag + offset) as usize;
            let mut x =
                if diag == -dist || (diag != dist && frontier[slot - 1] < frontier[slot + 1]) {
                    frontier[slot + 1]
                } else {
                    frontier[slot - 1] + 1
                };
            let mut y = (x as isize - diag) as usize;
            while x < old_len && y < new_len && old[x] == new[y] {
                x += 1;
                y += 1;
            }
            frontier[slot] = x;
            if x >= old_len && y >= new_len {
                break 'search;
            }
            diag += 2;
        }
    }

    // If edits exceeded `max_edit`, fall back cleanly to remove-all + add-all.
    let final_diag = old_len as isize - new_len as isize;
    let reached = final_diag.unsigned_abs() <= max_edit
        && frontier[(final_diag + offset) as usize] == old_len;
    if !reached {
        let mut out = Vec::with_capacity(old_len + new_len);
        out.extend(old.iter().copied().map(Op::Remove));
        out.extend(new.iter().copied().map(Op::Add));
        return out;
    }

    let mut reversed = Vec::new();
    let mut x = old_len;
    let mut y = new_len;
    for (distance, prev_frontier) in trace.iter().enumerate().rev() {
        let dist = distance as isize;
        let diag = x as isize - y as isize;
        let slot = (diag + offset) as usize;
        let prev_diag = if diag == -dist
            || (diag != dist && prev_frontier[slot - 1] < prev_frontier[slot + 1])
        {
            diag + 1
        } else {
            diag - 1
        };
        let prev_x = prev_frontier[(prev_diag + offset) as usize];
        let prev_y = (prev_x as isize - prev_diag) as usize;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            reversed.push(Op::Same(old[x]));
        }
        if distance > 0 {
            if x == prev_x {
                y -= 1;
                reversed.push(Op::Add(new[y]));
            } else {
                x -= 1;
                reversed.push(Op::Remove(old[x]));
            }
        }
    }
    reversed.reverse();
    reversed
}

fn write_unified(out: &mut String, path: &str, old: &[&str], new: &[&str]) {
    let ops = diff_lines(old, new);
    write_unified_ops(out, path, &ops);
}

fn write_unified_ops(out: &mut String, path: &str, ops: &[Op<'_>]) {
    const CONTEXT: usize = 3;
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(at, op)| (!matches!(op, Op::Same(_))).then_some(at))
        .collect();
    if changed.is_empty() {
        return;
    }
    let _ = writeln!(out, "  --- {path}");
    let _ = writeln!(out, "  +++ {path}");

    // Group nearby changes into unified diff hunks with up to 3 lines of context.
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for at in changed {
        let start = at.saturating_sub(CONTEXT);
        let end = (at + CONTEXT + 1).min(ops.len());
        match hunks.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => hunks.push((start, end)),
        }
    }

    for (start, end) in hunks {
        let old_before = ops[..start]
            .iter()
            .filter(|op| !matches!(op, Op::Add(_)))
            .count();
        let new_before = ops[..start]
            .iter()
            .filter(|op| !matches!(op, Op::Remove(_)))
            .count();
        let old_count = ops[start..end]
            .iter()
            .filter(|op| !matches!(op, Op::Add(_)))
            .count();
        let new_count = ops[start..end]
            .iter()
            .filter(|op| !matches!(op, Op::Remove(_)))
            .count();
        let old_start = if old_count == 0 {
            old_before
        } else {
            old_before + 1
        };
        let new_start = if new_count == 0 {
            new_before
        } else {
            new_before + 1
        };
        let _ = writeln!(
            out,
            "  @@ -{old_start},{old_count} +{new_start},{new_count} @@"
        );
        for op in &ops[start..end] {
            match op {
                Op::Same(line) => {
                    let _ = writeln!(out, "   {line}");
                }
                Op::Remove(line) => {
                    let _ = writeln!(out, "  -{line}");
                }
                Op::Add(line) => {
                    let _ = writeln!(out, "  +{line}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn myers_diff_finds_minimal_edits_and_reconstructs_new() {
        let old = vec!["a", "b", "c", "d", "e"];
        let new = vec!["a", "b", "x", "d", "y", "e"];
        let ops = diff_lines(&old, &new);
        let rebuilt_old: Vec<&str> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Same(line) | Op::Remove(line) => Some(*line),
                Op::Add(_) => None,
            })
            .collect();
        let rebuilt_new: Vec<&str> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Same(line) | Op::Add(line) => Some(*line),
                Op::Remove(_) => None,
            })
            .collect();
        assert_eq!(rebuilt_old, old);
        assert_eq!(rebuilt_new, new);
        let added = ops.iter().filter(|it| matches!(it, Op::Add(_))).count();
        let removed = ops.iter().filter(|it| matches!(it, Op::Remove(_))).count();
        assert_eq!((added, removed), (2, 1));
    }
}
