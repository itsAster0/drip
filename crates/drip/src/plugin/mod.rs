//! `drip plugin`: list, add, check status of, and safely sync the plugins that come with Drip.
//! Design and decisions live in `docs/plugins.md`.

pub mod catalog;
pub mod detect;
pub mod record;
pub mod repository;
pub mod safety;

use crate::app::{self, Open};
use crate::cli::{Plugin as PluginCli, PluginAction};
use crate::older;
use crate::paint;
use catalog::{
    Catalog, PluginInfo, RequirementsDiff, file_changes_native, is_native_path, requirements,
    requirements_diff, requirements_from_files,
};
use detect::{
    AppEdit, ConflictKind, FileChange, Inspection, Kind, PluginStatus, inspect, record_raw_hash,
};
use drip_release::outermost;
use record::{Entry, Record, Source, current_commit, short_commit};
use repository::{AddressSpec, looks_like_address, parse_address};
use safety::{Transaction, read_tree_checked, validate_name};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, IsTerminal, Write, stdin};
use std::path::{Path, PathBuf};

pub fn command(asked: &PluginCli) -> bool {
    let catalog = Catalog::builtin();
    let result = match &asked.action {
        None => list(&find_project(), &catalog),
        Some(PluginAction::Add { names, tries, yes }) => match find_app_root() {
            Some(project) => {
                let mut input = stdin().lock();
                let mut output = anstream::stdout().lock();
                add_command(
                    &project,
                    &catalog,
                    names,
                    *tries,
                    *yes,
                    stdin().is_terminal(),
                    true,
                    &mut input,
                    &mut output,
                )
            }
            None => Err(
                "Not inside a Drip app (no `app.drip`, `main.drip`, `drip.commit` or `drip.plugins` found)\n  \
                 Fix: run this inside an app folder, or create one with `drip new`"
                    .into(),
            ),
        },
        Some(PluginAction::Status { names }) => status(&find_project(), &catalog, names),
        Some(PluginAction::Sync { names, tries, yes }) => {
            let mut input = stdin().lock();
            let mut output = anstream::stdout().lock();
            sync_command(
                &find_project(),
                &catalog,
                names,
                *tries,
                *yes,
                stdin().is_terminal(),
                true,
                &mut input,
                &mut output,
            )
        }
    };
    match result {
        Ok(()) => true,
        Err(why) => {
            paint::err(why);
            false
        }
    }
}

fn entry_for(info: &PluginInfo, drip_commit: &str) -> Entry {
    match &info.from {
        Some(src) => Entry {
            commit: src.commit.clone(),
            source: Some(src.clone()),
            files: info.file_hashes(),
        },
        None => Entry {
            commit: drip_commit.to_string(),
            source: None,
            files: info.file_hashes(),
        },
    }
}

/// Installs shipped plugins and writes `drip.plugins` into a newly created app folder (used by `drip new`).
pub fn install_for_new(folder: &Path, names: &[&str]) -> Result<(), String> {
    let catalog = Catalog::builtin();
    let owned: Vec<String> = names.iter().map(|s| (*s).to_string()).collect();
    let closure = catalog.resolve_closure(&owned)?;
    let commit = current_commit().to_string();
    let mut rec = Record::default();
    let mut tx = Transaction::new(folder)?;
    for info in closure {
        for (rel, bytes) in &info.files {
            tx.write_file(rel.clone(), bytes.clone())?;
        }
        rec.plugins
            .insert(info.name.clone(), entry_for(info, &commit));
    }
    tx.set_record(rec.encode());
    tx.commit()
}

/// Plugin names shipped by this Drip, for Tab completion.
pub fn catalog_names() -> Vec<(String, String)> {
    Catalog::builtin()
        .plugins
        .values()
        .map(|p| (p.name.clone(), p.about.clone()))
        .collect()
}

/// Plugin names present in the current project (for Tab completion of `status` and `sync`).
/// Reads only `drip.plugins` and top-level directory names in `plugins/`; never hashes files or runs git.
pub fn installed_names() -> Vec<(String, String)> {
    let catalog = Catalog::builtin();
    let project = find_project();
    let mut names: BTreeSet<String> = BTreeSet::new();
    if let Ok(Some(rec)) = Record::read(&project) {
        names.extend(rec.plugins.into_keys());
    }
    let plugins_dir = project.join("plugins");
    if plugins_dir
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
        && let Ok(entries) = std::fs::read_dir(&plugins_dir)
    {
        for entry in entries.flatten() {
            let os = entry.file_name();
            if let Some(name) = os.to_str()
                && let Some(owner) = catalog.owner_of_entry(name)
            {
                names.insert(owner.to_string());
            }
        }
    }
    names
        .into_iter()
        .map(|name| {
            let about = catalog
                .get(&name)
                .map(|c| c.about.clone())
                .unwrap_or_default();
            (name, about)
        })
        .collect()
}

/// Finds an app root by walking up for real app markers (`app.drip`, `main.drip`, `drip.commit`, `drip.plugins`).
/// A bare `plugins/` directory alone does not count.
pub fn find_app_root() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    let home = std::env::home_dir();
    for dir in cwd.ancestors() {
        let has_marker = [record::FILE, older::FILE, "main.drip", "app.drip"]
            .iter()
            .any(|name| {
                dir.join(name)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
            });
        if has_marker {
            return Some(dir.to_path_buf());
        }
        if Some(dir) == home.as_deref() || dir.join(".git").exists() || dir.join(".jj").exists() {
            break;
        }
    }
    None
}

/// Finds the app root for read/sync commands: prefers [`find_app_root`], then a nearby `plugins/` folder, else cwd.
pub fn find_project() -> PathBuf {
    if let Some(root) = find_app_root() {
        return root;
    }
    let Ok(cwd) = std::env::current_dir() else {
        return PathBuf::from(".");
    };
    let home = std::env::home_dir();
    for dir in cwd.ancestors() {
        if dir
            .join("plugins")
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
        {
            return dir.to_path_buf();
        }
        if Some(dir) == home.as_deref() || dir.join(".git").exists() || dir.join(".jj").exists() {
            break;
        }
    }
    cwd
}

fn list(project: &Path, catalog: &Catalog) -> Result<(), String> {
    let info = inspect(project, catalog)?;
    if let Some(warn) = &info.commit_mismatch {
        paint::out(format!("warning: {warn}"));
    }
    let wide = catalog
        .plugins
        .keys()
        .map(|k| k.len())
        .max()
        .unwrap_or(0)
        .max(10);

    anstream::println!("{}", paint::head("Available plugins"));
    for p in catalog.plugins.values() {
        let badge = match info.plugins.get(&p.name) {
            Some(st) => format!(" [{}]", styled_kind(&st.kind)),
            None => String::new(),
        };
        let pad = " ".repeat(wide + 2 - p.name.len());
        anstream::println!("  {}{pad}{}{badge}", p.name, p.about);
    }

    let extra: Vec<&PluginStatus> = info
        .plugins
        .values()
        .filter(|p| {
            p.source.is_some() || matches!(p.kind, Kind::Own | Kind::Removed | Kind::Renamed(_))
        })
        .collect();
    if !extra.is_empty() {
        anstream::println!("\n{}", paint::head("Only in this app"));
        for st in extra {
            let pad = " ".repeat(wide.saturating_sub(st.name.len()) + 2);
            let detail = if let Some(src) = &st.source {
                let local = if src.is_local() {
                    " (only on this computer)"
                } else {
                    ""
                };
                format!("from {}{local}", src.address)
            } else {
                st.notes.first().cloned().unwrap_or_default()
            };
            anstream::println!("  {}{pad}[{}] {detail}", st.name, styled_kind(&st.kind));
        }
    }

    paint::next(&[
        ("drip plugin add <name>", "copies a plugin and what it uses"),
        (
            "drip plugin status",
            "shows which plugins changed or are older",
        ),
    ]);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn add_command(
    project: &Path,
    builtin: &Catalog,
    args: &[String],
    tries: bool,
    yes: bool,
    interactive: bool,
    color: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), String> {
    let Some((first, rest)) = args.split_first() else {
        return Err("Missing plugin name or repository address".into());
    };
    if !looks_like_address(first, builtin) {
        return add_with_io(
            project,
            builtin,
            args,
            None,
            tries,
            yes,
            interactive,
            color,
            input,
            output,
        );
    }

    let spec = parse_address(first)?;
    let fetched = repository::fetch(&spec, builtin)?;

    let target_names: Vec<String> = if rest.is_empty() {
        fetched.plugins.keys().cloned().collect()
    } else {
        let mut picked = Vec::new();
        for name in rest {
            validate_name(name)?;
            if builtin.plugins.contains_key(name)
                || builtin.companions.contains_key(name)
                || fetched.skipped_builtins.contains(name)
            {
                return Err(format!(
                    "Plugin `{name}` belongs to Drip itself, not to this repository\n  Fix: run `drip plugin add {name}`"
                ));
            }
            if let Some(parent) = fetched.companions.get(name) {
                return Err(format!(
                    "`{name}` is part of `{parent}`\n  Fix: add `{parent}` instead"
                ));
            }
            if !fetched.plugins.contains_key(name) {
                let known = fetched.plugins.keys().map(String::as_str);
                let fix = match drip_compiler::closest(name, known) {
                    Some(close) => format!("\n  Fix: did you mean `{close}`?"),
                    None => {
                        let available: Vec<&str> =
                            fetched.plugins.keys().map(String::as_str).collect();
                        format!("\n  Fix: this repository has: {}", available.join(", "))
                    }
                };
                return Err(format!(
                    "There is no plugin called `{name}` in `{}`{fix}",
                    spec.address
                ));
            }
            if !picked.contains(name) {
                picked.push(name.clone());
            }
        }
        picked
    };

    fetched.check_unresolved(&target_names)?;

    let mut combined = builtin.clone();
    combined
        .fetched_sources
        .insert((spec.address.clone(), spec.wanted.clone()));
    for (name, info) in fetched.plugins {
        combined.plugins.insert(name, info);
    }
    for (comp, parent) in fetched.companions {
        combined.companions.entry(comp).or_insert(parent);
    }

    add_with_io(
        project,
        &combined,
        &target_names,
        Some(&fetched.source),
        tries,
        yes,
        interactive,
        color,
        input,
        output,
    )
}

#[cfg(test)]
pub fn add(project: &Path, catalog: &Catalog, names: &[String], tries: bool) -> Result<(), String> {
    let mut input = std::io::Cursor::new(b"" as &[u8]);
    let mut output = anstream::stdout().lock();
    add_with_io(
        project,
        catalog,
        names,
        None,
        tries,
        false,
        false,
        true,
        &mut input,
        &mut output,
    )
}

#[allow(clippy::too_many_arguments)]
fn add_with_io(
    project: &Path,
    catalog: &Catalog,
    names: &[String],
    repo_source: Option<&Source>,
    tries: bool,
    yes: bool,
    interactive: bool,
    color: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), String> {
    let say = |out: &mut dyn Write, text: &str| {
        if color {
            let _ = writeln!(out, "{}", paint::marked(text));
        } else {
            let _ = writeln!(out, "{text}");
        }
    };
    let head = |text: &str| {
        if color {
            paint::head(text)
        } else {
            format!("{text}:")
        }
    };

    let closure = catalog.resolve_closure(names)?;
    let info = inspect(project, catalog)?;

    // Check collisions with the app's own `.drip` files (which would shadow plugins).
    check_app_name_collisions(project, &closure)?;

    let mut to_copy: Vec<&PluginInfo> = Vec::new();
    let mut to_adopt: Vec<&PluginInfo> = Vec::new();
    let mut already: Vec<(&PluginInfo, &PluginStatus)> = Vec::new();
    let mut conflicts: Vec<String> = Vec::new();

    for p in &closure {
        match info.plugins.get(&p.name) {
            Some(st) if st.tracked => {
                let existing_addr = st.source.as_ref().map(|s| s.address.as_str());
                let new_addr = p.from.as_ref().map(|s| s.address.as_str());
                if existing_addr != new_addr {
                    let owner = existing_addr.unwrap_or("Drip");
                    let incoming = new_addr.unwrap_or("Drip");
                    conflicts.push(format!(
                        "Plugin `{}` already belongs to {owner}, not to {incoming}",
                        p.name
                    ));
                } else if st.kind == Kind::Gone {
                    to_copy.push(p);
                } else {
                    already.push((p, st));
                }
            }
            Some(st) if p.from.is_some() => {
                let files: Vec<&str> = st.disk.keys().map(String::as_str).collect();
                let list = if files.is_empty() {
                    format!("plugins/{}.drip", p.name)
                } else {
                    files
                        .iter()
                        .map(|f| format!("plugins/{f}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                conflicts.push(format!(
                    "Plugin `{}` already belongs to this app ({list})",
                    p.name
                ));
            }
            Some(st) if st.kind == Kind::Same && !st.tracked => to_adopt.push(p),
            // An interrupted `add` leaves some files matching Drip and the rest missing: finish it cleanly.
            Some(st) if st.is_incomplete_add() => to_copy.push(p),
            Some(st) => {
                let files: Vec<&str> = st
                    .files
                    .iter()
                    .filter(|f| f.change != FileChange::Same)
                    .map(|f| f.rel.as_str())
                    .collect();
                let list = if files.is_empty() {
                    format!("plugins/{}.drip", p.name)
                } else {
                    files
                        .iter()
                        .map(|f| format!("plugins/{f}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                conflicts.push(format!(
                    "`{}` already has untracked files that differ from this Drip: {list}",
                    p.name
                ));
            }
            None => to_copy.push(p),
        }
    }

    if !conflicts.is_empty() {
        let fix = if repo_source.is_some() {
            "remove or rename the existing plugin first if you want to replace it"
        } else {
            "run `drip plugin status` or `drip plugin sync` instead of overwriting them"
        };
        return Err(format!("{}\n  Fix: {fix}", conflicts.join("\n")));
    }

    if let Some(warn) = &info.commit_mismatch {
        say(output, &format!("warning: {warn}"));
    }

    if to_copy.is_empty() && to_adopt.is_empty() {
        for (p, st) in &already {
            let note = match st.kind {
                Kind::Same => String::new(),
                _ => format!(
                    " ({}; run `drip plugin sync {}`)",
                    kind_label(&st.kind),
                    p.name
                ),
            };
            let _ = writeln!(output, "{} is already in this app{note}", p.name);
        }
        return Ok(());
    }

    let requested: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let added_names: Vec<&str> = to_copy
        .iter()
        .chain(&to_adopt)
        .map(|p| p.name.as_str())
        .collect();
    let deps_added: Vec<&str> = added_names
        .iter()
        .copied()
        .filter(|n| !requested.contains(n))
        .collect();

    if let Some(src) = repo_source {
        let local = if src.is_local() {
            " (only on this computer)"
        } else {
            ""
        };
        let _ = writeln!(output, "From: {}{local}", src.format_spec());
        let _ = writeln!(output, "Commit: {}", src.commit);
        let _ = writeln!(output, "Plugins: {}", added_names.join(", "));
        if !deps_added.is_empty() {
            let _ = writeln!(output, "  Dependencies included: {}", deps_added.join(", "));
        }
        for p in &to_copy {
            let tag = if p.from.is_none() { " (from Drip)" } else { "" };
            for rel in p.files.keys() {
                let _ = writeln!(output, "  + plugins/{rel}{tag}");
            }
        }
        for p in &to_adopt {
            let _ = writeln!(
                output,
                "  = {} (already matches this Drip; would record in {})",
                p.name,
                record::FILE
            );
        }
        write_requirements(output, &to_copy, true, color, &head);

        if tries {
            let _ = writeln!(output, "This was only a try: nothing was written");
            return Ok(());
        }

        if !yes {
            if !interactive {
                return Err(
                    "Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`"
                        .into(),
                );
            }
            if !confirm_yes("Add these?", input, output)? {
                return Err("Nothing was done".into());
            }
        }
    } else if tries {
        let _ = writeln!(output, "Would add: {}", added_names.join(", "));
        if !deps_added.is_empty() {
            let _ = writeln!(output, "  Dependencies included: {}", deps_added.join(", "));
        }
        for p in &to_copy {
            for rel in p.files.keys() {
                let _ = writeln!(output, "  + plugins/{rel}");
            }
        }
        for p in &to_adopt {
            let _ = writeln!(
                output,
                "  = {} (already matches this Drip; would record in {})",
                p.name,
                record::FILE
            );
        }
        write_requirements(output, &to_copy, false, color, &head);
        let _ = writeln!(output, "This was only a try: nothing was written");
        return Ok(());
    }

    let touched: Vec<&str> = to_copy
        .iter()
        .chain(&to_adopt)
        .map(|p| p.name.as_str())
        .collect();
    verify_unchanged(project, catalog, &info, &touched)?;

    let commit = current_commit().to_string();
    let mut rec = info.record.clone().unwrap_or_default();
    let mut tx = Transaction::new(project)?;
    for p in &to_copy {
        for (rel, bytes) in &p.files {
            tx.write_file(rel.clone(), bytes.clone())?;
        }
        rec.plugins.insert(p.name.clone(), entry_for(p, &commit));
    }
    for p in &to_adopt {
        rec.plugins.insert(p.name.clone(), entry_for(p, &commit));
    }
    tx.set_record(rec.encode());
    tx.commit()?;

    if !to_copy.is_empty() {
        let list: Vec<&str> = to_copy.iter().map(|p| p.name.as_str()).collect();
        let _ = writeln!(output, "Added {}", list.join(", "));
        if repo_source.is_none() {
            if !deps_added.is_empty() {
                let _ = writeln!(
                    output,
                    "  Also added dependencies: {}",
                    deps_added.join(", ")
                );
            }
            for p in &to_copy {
                for rel in p.files.keys() {
                    let _ = writeln!(output, "  plugins/{rel}");
                }
            }
        }
    }
    for p in &to_adopt {
        let _ = writeln!(
            output,
            "Recorded {} in {} (already matched this Drip)",
            p.name,
            record::FILE
        );
    }
    for (p, st) in &already {
        if st.kind != Kind::Same {
            let _ = writeln!(
                output,
                "Note: {} is already here ({}); run `drip plugin sync {}` to review it",
                p.name,
                kind_label(&st.kind),
                p.name
            );
        }
    }

    if repo_source.is_none() {
        let need_for: Vec<&PluginInfo> = to_copy.into_iter().chain(to_adopt).collect();
        write_requirements(output, &need_for, false, color, &head);
    }
    Ok(())
}

fn check_app_name_collisions(project: &Path, plugins: &[&PluginInfo]) -> Result<(), String> {
    let index =
        app::Index::read(project, &Open::new(), app::Request::App).map_err(|p| p.message)?;
    for p in plugins {
        for module in p.module_names() {
            if let Some(app_file) = index.files.get(&module) {
                return Err(format!(
                    "{} is already called `{module}`, which hides plugin `{}`\n  Fix: rename {} before adding `{}`",
                    app_file.display(),
                    p.name,
                    app_file.display(),
                    p.name
                ));
            }
        }
    }
    Ok(())
}

/// Re-checks `drip.plugins` and every file of `plugin_names` right before writing so edits made while a
/// prompt was open are never overwritten unasked.
fn verify_unchanged(
    project: &Path,
    catalog: &Catalog,
    info: &Inspection,
    plugin_names: &[&str],
) -> Result<(), String> {
    let now_record = record_raw_hash(project)?;
    if now_record != info.record_hash {
        return Err(format!(
            "{} changed on disk while waiting. Nothing was written\n  Fix: run the command again",
            record::FILE
        ));
    }
    let empty = BTreeMap::new();
    for &name in plugin_names {
        let mut tops: BTreeSet<String> = BTreeSet::new();
        if let Some(p) = catalog.get(name) {
            tops.extend(p.top_entries());
        }
        if let Some(rec) = &info.record
            && let Some(entry) = rec.plugins.get(name)
        {
            tops.extend(
                entry
                    .files
                    .keys()
                    .map(|rel| rel.split('/').next().unwrap_or(rel).to_string()),
            );
        }
        let mut now_disk = BTreeMap::new();
        for top in &tops {
            now_disk.extend(read_tree_checked(project, top)?);
        }
        let before_disk = info.plugins.get(name).map_or(&empty, |st| &st.disk);
        if &now_disk != before_disk {
            return Err(format!(
                "Files for plugin `{name}` changed on disk while waiting. Nothing was written\n  Fix: run the command again"
            ));
        }
    }
    Ok(())
}

fn write_requirements(
    output: &mut dyn Write,
    plugins: &[&PluginInfo],
    external: bool,
    color: bool,
    head: &dyn Fn(&str) -> String,
) {
    let mut hosts = Vec::new();
    let mut fixed_addresses = Vec::new();
    let mut own_perms = Vec::new();
    let mut seen_perms = BTreeSet::new();
    let mut merged = BTreeSet::new();
    let mut settings = Vec::new();
    let mut notes = BTreeSet::new();
    let mut android = BTreeSet::new();
    let mut has_native = false;
    let mut repo_has_native = false;
    let mut repo_native_kinds = BTreeSet::new();

    for p in plugins {
        let req = requirements(p);
        has_native |= req.has_native;
        if p.from.is_some() && req.has_native {
            repo_has_native = true;
            repo_native_kinds.extend(req.native_kinds.iter().cloned());
        }
        for h in req.hosts {
            hosts.push((p.name.as_str(), h));
        }
        if !req.fixed_addresses.is_empty() {
            fixed_addresses.push((p.name.as_str(), req.fixed_addresses));
        }
        for perm in req.own_permissions {
            if seen_perms.insert(perm.xml_line.clone()) {
                own_perms.push(perm);
            }
        }
        for item in req.manifest_merged {
            merged.insert(item);
        }
        if !req.settings.is_empty() {
            settings.push((p.name.as_str(), req.settings));
        }
        for note in req.notes {
            notes.insert(note);
        }
        android.extend(req.android);
    }

    if !external
        && hosts.is_empty()
        && fixed_addresses.is_empty()
        && own_perms.is_empty()
        && merged.is_empty()
        && settings.is_empty()
        && notes.is_empty()
        && android.is_empty()
        && !has_native
    {
        return;
    }

    let _ = writeln!(output, "\n{}", head("What the app needs"));
    for (plugin, addrs) in &fixed_addresses {
        let list: Vec<&str> = addrs.iter().map(String::as_str).collect();
        let _ = writeln!(output, "  Addresses ({plugin}): {}", list.join(", "));
    }
    for (plugin, effect) in &hosts {
        let _ = writeln!(
            output,
            "  Host ({plugin}): add `needs {effect}(\"example.com\")` in each file that calls {effect}"
        );
    }
    if !own_perms.is_empty() {
        let _ = writeln!(output, "  Permissions for the app's AndroidManifest.xml:");
        for perm in &own_perms {
            let ask = if perm.asks_user { ", asks user" } else { "" };
            let uses = perm.uses.join(", ");
            let _ = writeln!(output, "    {}  (for {uses}{ask})", perm.xml_line);
        }
    }
    if !merged.is_empty() {
        let items: Vec<&str> = merged.iter().map(String::as_str).collect();
        let _ = writeln!(output, "  Merged by `drip native`: {}", items.join(", "));
    }
    for (plugin, fields) in &settings {
        let _ = writeln!(
            output,
            "  Settings ({plugin}): optional `settings {plugin} {{ {} }}` in app.drip",
            fields.join(", ")
        );
    }
    if !android.is_empty() {
        let all = outermost(&android);
        let _ = writeln!(
            output,
            "  Android: these plugins may use {}",
            all.join(", ")
        );
    }
    for note in &notes {
        let _ = writeln!(output, "  Note: {note}");
    }
    if external {
        if repo_has_native {
            let kinds: Vec<&str> = repo_native_kinds.iter().map(String::as_str).collect();
            let detail = if kinds.is_empty() {
                String::new()
            } else {
                format!(" ({})", kinds.join(", "))
            };
            let line =
                format!("  Native code: yes{detail}. Native code can do all that the app can");
            if color {
                let _ = writeln!(output, "{}", paint::marked(&line));
            } else {
                let _ = writeln!(output, "{line}");
            }
        } else {
            let _ = writeln!(output, "  Native code: none");
        }
    }
    if has_native {
        let warn = "  Warning: Needs a new APK — native code was added. Run `drip native` and rebuild the APK";
        if color {
            let _ = writeln!(output, "{}", paint::marked(warn));
        } else {
            let _ = writeln!(output, "{warn}");
        }
    }
}

fn write_requirements_diff(
    output: &mut dyn Write,
    name: &str,
    diff: &RequirementsDiff,
    color: bool,
) {
    if diff.is_empty() {
        return;
    }
    let _ = writeln!(output, "  New requirements in `{name}`:");
    if !diff.fixed_addresses.is_empty() {
        let list: Vec<&str> = diff.fixed_addresses.iter().map(String::as_str).collect();
        let _ = writeln!(output, "    Addresses: {}", list.join(", "));
    }
    for effect in &diff.hosts {
        let _ = writeln!(
            output,
            "    Host: add `needs {effect}(\"example.com\")` in each file that calls {effect}"
        );
    }
    for perm in &diff.own_permissions {
        let ask = if perm.asks_user { ", asks user" } else { "" };
        let uses = perm.uses.join(", ");
        let _ = writeln!(
            output,
            "    Permission: {}  (for {uses}{ask})",
            perm.xml_line
        );
    }
    if !diff.manifest_merged.is_empty() {
        let items: Vec<&str> = diff.manifest_merged.iter().map(String::as_str).collect();
        let _ = writeln!(output, "    Merged by `drip native`: {}", items.join(", "));
    }
    if !diff.android.is_empty() {
        let all = outermost(&diff.android);
        let _ = writeln!(output, "    Android: it may use {}", all.join(", "));
    }
    if diff.added_native {
        let kinds: Vec<&str> = diff.native_kinds.iter().map(String::as_str).collect();
        let detail = if kinds.is_empty() {
            String::new()
        } else {
            format!(" ({})", kinds.join(", "))
        };
        let line = format!(
            "    Warning: Native code added{detail}. Native code can do all that the app can"
        );
        if color {
            let _ = writeln!(output, "{}", paint::marked(&line));
        } else {
            let _ = writeln!(output, "{line}");
        }
    }
}

pub fn status(project: &Path, catalog: &Catalog, names: &[String]) -> Result<(), String> {
    let info = inspect(project, catalog)?;
    if let Some(warn) = &info.commit_mismatch {
        paint::out(format!("warning: {warn}"));
    }
    let selected = select_installed(&info, catalog, names, true)?;
    if selected.is_empty() {
        println!("No plugins in this app yet");
        paint::next(&[("drip plugin", "lists plugins you can add")]);
        return Ok(());
    }

    let wide = selected
        .iter()
        .map(|s| s.name.len())
        .max()
        .unwrap_or(0)
        .max(10);
    let mut needs_sync = false;
    for st in &selected {
        let pad = " ".repeat(wide + 2 - st.name.len());
        let origin = match (&st.source, &st.commit) {
            (Some(src), Some(c)) => {
                let local = if src.is_local() {
                    " — only on this computer"
                } else {
                    ""
                };
                format!(" (from {} {}){local}", src.address, short_commit(c))
            }
            (None, Some(c)) if st.proven_from_git => {
                format!(" (from Drip {} via git)", short_commit(c))
            }
            (None, Some(c)) => format!(" (from Drip {})", short_commit(c)),
            _ => String::new(),
        };
        let apk = if matches!(st.kind, Kind::Older | Kind::Both) && st.needs_new_apk(catalog) {
            " — needs a new APK"
        } else {
            ""
        };
        anstream::println!("  {}{pad}{}{origin}{apk}", st.name, styled_kind(&st.kind));
        if matches!(
            st.kind,
            Kind::Older | Kind::Both | Kind::Unknown | Kind::Gone
        ) || (!st.tracked && st.kind == Kind::Same)
        {
            needs_sync = true;
        }
        for note in &st.notes {
            println!("    {note}");
        }
        let origin_label = st.source.as_ref().map(|s| s.address.as_str());
        for f in &st.files {
            if let Some(line) = describe_file_change(f, origin_label) {
                println!("    {line}");
            }
        }
    }

    if needs_sync {
        paint::next(&[
            ("drip plugin sync --try", "shows what updating would change"),
            ("drip plugin sync", "updates plugins from this Drip"),
        ]);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn sync_command(
    project: &Path,
    builtin: &Catalog,
    names: &[String],
    tries: bool,
    yes: bool,
    interactive: bool,
    color: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), String> {
    let say = |out: &mut dyn Write, text: &str| {
        if color {
            let _ = writeln!(out, "{}", paint::marked(text));
        } else {
            let _ = writeln!(out, "{text}");
        }
    };

    let mut catalog = builtin.clone();
    let mut unreachable_sources: BTreeSet<(String, Option<String>)> = BTreeSet::new();

    if let Some(rec) = Record::read(project)? {
        // Group tracked repository plugins selected for sync by `(address, wanted)` so each is fetched once.
        let mut by_source: BTreeMap<(String, Option<String>), Vec<String>> = BTreeMap::new();
        for (name, entry) in &rec.plugins {
            if !names.is_empty() && !names.iter().any(|n| n == name) {
                continue;
            }
            if let Some(src) = &entry.source {
                // A ref that is a full commit never moves; skip network.
                if src.is_pinned_commit() {
                    continue;
                }
                by_source
                    .entry((src.address.clone(), src.wanted.clone()))
                    .or_default()
                    .push(name.clone());
            }
        }

        for ((address, wanted), tracked_names) in by_source {
            let spec = AddressSpec {
                is_local: repository::is_local_address(&address),
                address: address.clone(),
                wanted: wanted.clone(),
            };
            match repository::fetch(&spec, builtin) {
                Ok(fetched) => {
                    catalog
                        .fetched_sources
                        .insert((address.clone(), wanted.clone()));
                    let present: Vec<String> = tracked_names
                        .iter()
                        .filter(|n| fetched.plugins.contains_key(n.as_str()))
                        .cloned()
                        .collect();
                    fetched.check_unresolved(&present)?;

                    // Insert the tracked plugins for this source and their transitive repo-local dependencies.
                    let mut needed: BTreeSet<String> = BTreeSet::new();
                    let mut stack = present;
                    while let Some(name) = stack.pop() {
                        if !needed.insert(name.clone()) {
                            continue;
                        }
                        if let Some(info) = fetched.plugins.get(&name) {
                            for dep in &info.deps {
                                if fetched.plugins.contains_key(dep) && !needed.contains(dep) {
                                    stack.push(dep.clone());
                                }
                            }
                        }
                    }

                    for name in needed {
                        if catalog.plugins.contains_key(&name) {
                            continue;
                        }
                        if let Some(existing) = rec.plugins.get(&name) {
                            let same_origin = existing
                                .source
                                .as_ref()
                                .is_some_and(|s| s.address == address && s.wanted == wanted);
                            if !same_origin {
                                continue;
                            }
                        }
                        if let Some(info) = fetched.plugins.get(&name) {
                            catalog.plugins.insert(name.clone(), info.clone());
                        }
                    }
                    for (comp, parent) in fetched.companions {
                        if catalog.plugins.contains_key(&parent) {
                            catalog.companions.entry(comp).or_insert(parent);
                        }
                    }
                }
                Err(why) => {
                    let first_line = why.lines().next().unwrap_or(&why);
                    say(
                        output,
                        &format!("warning: could not reach {address}: {first_line}"),
                    );
                    unreachable_sources.insert((address, wanted));
                }
            }
        }
    }

    sync_inner(
        project,
        &catalog,
        &unreachable_sources,
        names,
        tries,
        yes,
        interactive,
        color,
        input,
        output,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn sync(
    project: &Path,
    catalog: &Catalog,
    names: &[String],
    tries: bool,
    yes: bool,
    interactive: bool,
    color: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), String> {
    let unreachable = BTreeSet::new();
    sync_inner(
        project,
        catalog,
        &unreachable,
        names,
        tries,
        yes,
        interactive,
        color,
        input,
        output,
    )
}

#[allow(clippy::too_many_arguments)]
fn sync_inner(
    project: &Path,
    catalog: &Catalog,
    unreachable_sources: &BTreeSet<(String, Option<String>)>,
    names: &[String],
    tries: bool,
    yes: bool,
    interactive: bool,
    color: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), String> {
    let say = |out: &mut dyn Write, text: &str| {
        if color {
            let _ = writeln!(out, "{}", paint::marked(text));
        } else {
            let _ = writeln!(out, "{text}");
        }
    };
    let info = inspect(project, catalog)?;
    if let Some(warn) = &info.commit_mismatch {
        say(output, &format!("warning: {warn}"));
    }
    let selected: Vec<&PluginStatus> = select_installed(&info, catalog, names, false)?
        .into_iter()
        .filter(|st| {
            st.source.as_ref().is_none_or(|src| {
                !unreachable_sources.contains(&(src.address.clone(), src.wanted.clone()))
            })
        })
        .collect();
    if selected.is_empty() {
        if unreachable_sources.is_empty() {
            let _ = writeln!(output, "No Drip plugins in this app to sync");
        }
        return Ok(());
    }

    // Determine which plugins are required by remaining (non-`Gone`) installed plugins in the app.
    let mut required_by_others: BTreeSet<String> = BTreeSet::new();
    for st in info.plugins.values() {
        if st.kind == Kind::Gone || st.kind == Kind::Own {
            continue;
        }
        if let Some(p) = catalog.get(&st.name)
            && let Ok(closure) = catalog.resolve_closure(std::slice::from_ref(&p.name))
        {
            for dep in closure {
                if dep.name != st.name {
                    required_by_others.insert(dep.name.clone());
                }
            }
        }
    }

    // Collect missing dependencies of selected non-`Gone` plugins (including any `Gone` plugin that another needs).
    let mut missing_deps: Vec<&PluginInfo> = Vec::new();
    let mut seen_present: BTreeSet<String> = info
        .plugins
        .values()
        .filter(|p| p.kind != Kind::Gone)
        .map(|p| p.name.clone())
        .collect();
    for st in &selected {
        if st.kind == Kind::Gone {
            if required_by_others.contains(&st.name)
                && let Some(p) = catalog.get(&st.name)
                && seen_present.insert(p.name.clone())
            {
                missing_deps.push(p);
            }
            continue;
        }
        if let Some(p) = catalog.get(&st.name)
            && let Ok(closure) = catalog.resolve_closure(std::slice::from_ref(&p.name))
        {
            for dep in closure {
                if seen_present.insert(dep.name.clone()) {
                    missing_deps.push(dep);
                }
            }
        }
    }
    if !missing_deps.is_empty() {
        check_app_name_collisions(project, &missing_deps)?;
    }

    // Separate plugins by what needs to happen.
    let mut clean_updates: Vec<&PluginStatus> = Vec::new();
    let mut untracked_same: Vec<&PluginStatus> = Vec::new();
    let mut app_only: Vec<&PluginStatus> = Vec::new();
    let mut needing_choice: Vec<&PluginStatus> = Vec::new();
    let mut removed_or_renamed: Vec<&PluginStatus> = Vec::new();
    let mut to_forget: Vec<&PluginStatus> = Vec::new();

    for st in &selected {
        match st.kind {
            Kind::Same if st.tracked => {}
            Kind::Same => untracked_same.push(st),
            Kind::Older => clean_updates.push(st),
            Kind::Changed => app_only.push(st),
            Kind::Gone => {
                if !required_by_others.contains(&st.name) {
                    to_forget.push(st);
                }
            }
            Kind::Both | Kind::Unknown => needing_choice.push(st),
            Kind::Removed | Kind::Renamed(_) => removed_or_renamed.push(st),
            Kind::Own => {}
        }
    }

    for st in &removed_or_renamed {
        let msg = st.notes.join("; ");
        say(output, &format!("Warning: `{}`: {msg}", st.name));
    }
    for st in &app_only {
        let upstream = match &st.source {
            Some(src) if src.is_pinned_commit() => {
                format!("pinned commit {}", short_commit(&src.commit))
            }
            Some(src) => src.address.clone(),
            None => "this Drip".to_string(),
        };
        let _ = writeln!(
            output,
            "Keeping `{}` as-is (only changed by this app; {upstream} has no newer version)",
            st.name
        );
    }

    if clean_updates.is_empty()
        && untracked_same.is_empty()
        && needing_choice.is_empty()
        && missing_deps.is_empty()
        && to_forget.is_empty()
    {
        if unreachable_sources.is_empty() {
            let _ = writeln!(output, "Plugins are up to date");
        }
        return Ok(());
    }

    // Print the full preview before asking or writing anything.
    let mut any_native_change = false;
    let mut any_drip_file_change = false;

    for st in &clean_updates {
        let header = match (
            &st.source,
            catalog.get(&st.name).and_then(|p| p.from.as_ref()),
        ) {
            (Some(old), Some(new)) => format!(
                "Update `{}` (from {}, {} -> {}):",
                st.name,
                new.address,
                short_commit(&old.commit),
                short_commit(&new.commit)
            ),
            _ => format!("Update `{}`:", st.name),
        };
        let _ = writeln!(output, "{header}");
        if st.needs_new_apk(catalog) {
            any_native_change = true;
        }
        any_drip_file_change = true;
        let origin_label = st.source.as_ref().map(|s| s.address.as_str());
        for f in &st.files {
            if let Some(line) = describe_file_change(f, origin_label) {
                let _ = writeln!(output, "  {line}");
            }
        }
        if let Some(new_info) = catalog.get(&st.name) {
            let old_req = requirements_from_files(&st.name, &st.disk, &[]);
            let new_req = requirements(new_info);
            let diff = requirements_diff(&old_req, &new_req);
            write_requirements_diff(output, &st.name, &diff, color);
        }
    }
    for dep in &missing_deps {
        let _ = writeln!(output, "Add missing dependency `{}`:", dep.name);
        if dep.has_native() {
            any_native_change = true;
        }
        any_drip_file_change = true;
        for rel in dep.files.keys() {
            let _ = writeln!(output, "  + plugins/{rel}");
        }
        let empty = catalog::Requirements::default();
        let new_req = requirements(dep);
        let diff = requirements_diff(&empty, &new_req);
        write_requirements_diff(output, &dep.name, &diff, color);
    }
    for st in &to_forget {
        let _ = writeln!(
            output,
            "Remove `{}` from {} (all its files were deleted from plugins/)",
            st.name,
            record::FILE
        );
    }
    for st in &untracked_same {
        let _ = writeln!(
            output,
            "Record `{}` in {} (already matches this Drip)",
            st.name,
            record::FILE
        );
    }
    for st in &needing_choice {
        let origin_label = st.source.as_ref().map(|s| s.address.as_str());
        let label = if st.kind == Kind::Unknown {
            "Untracked copy differs from this Drip".to_string()
        } else if let Some(addr) = origin_label {
            format!("Both this app and {addr} changed")
        } else {
            "Both this app and Drip changed".to_string()
        };
        let _ = writeln!(output, "{label} `{}`:", st.name);
        if st.needs_new_apk(catalog) {
            any_native_change = true;
        }
        for note in &st.notes {
            let _ = writeln!(output, "  {note}");
        }
        for f in &st.files {
            if let Some(line) = describe_file_change(f, origin_label) {
                let _ = writeln!(output, "  {line}");
            }
        }
        if let Some(new_info) = catalog.get(&st.name) {
            let old_req = requirements_from_files(&st.name, &st.disk, &[]);
            let new_req = requirements(new_info);
            let diff = requirements_diff(&old_req, &new_req);
            write_requirements_diff(output, &st.name, &diff, color);
        }
    }

    if any_native_change {
        say(
            output,
            "Warning: Needs a new APK — native code changes. Run `drip native` and rebuild the APK after syncing",
        );
    } else if any_drip_file_change {
        let _ = writeln!(
            output,
            "No native plugin files changed here (run `drip release --try` to check whether phones need a new APK)"
        );
    }

    if tries {
        let _ = writeln!(output, "This was only a try: nothing was written");
        return Ok(());
    }

    // Resolve conflicts/unknowns: NEVER overwrite unasked.
    let mut decisions: BTreeMap<String, PluginDecision> = BTreeMap::new();
    if !needing_choice.is_empty() {
        if yes || !interactive {
            let names_list: Vec<&str> = needing_choice.iter().map(|s| s.name.as_str()).collect();
            return Err(format!(
                "Refusing to overwrite local or unknown changes in {} without asking\n  \
                 Fix: run `drip plugin sync` in a terminal to choose `keep mine` or `take theirs` for each file",
                names_list.join(", ")
            ));
        }
        for st in &needing_choice {
            let p = catalog
                .get(&st.name)
                .expect("conflict plugin is in catalog");
            let dec = resolve_plugin_interactively(st, p, input, output)?;
            decisions.insert(st.name.clone(), dec);
        }
    }

    // Check if anything remains to write after interactive skips.
    let has_resolved_writes = decisions
        .values()
        .any(|d| !matches!(d, PluginDecision::Skip));
    if clean_updates.is_empty()
        && untracked_same.is_empty()
        && missing_deps.is_empty()
        && to_forget.is_empty()
        && !has_resolved_writes
    {
        let _ = writeln!(output, "Nothing was changed");
        return Ok(());
    }

    // Confirm before writing when not `--yes`.
    if !yes {
        if !interactive {
            return Err(
                "Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`".into(),
            );
        }
        if !confirm_yes("Apply these changes?", input, output)? {
            return Err("Nothing was done".into());
        }
    }

    // Verify nothing on disk changed while waiting for answers.
    let mut touched: Vec<&str> = Vec::new();
    for st in &clean_updates {
        touched.push(st.name.as_str());
    }
    for dep in &missing_deps {
        touched.push(dep.name.as_str());
    }
    for st in &to_forget {
        touched.push(st.name.as_str());
    }
    for st in &untracked_same {
        touched.push(st.name.as_str());
    }
    for st in &needing_choice {
        if !matches!(decisions.get(&st.name), Some(PluginDecision::Skip)) {
            touched.push(st.name.as_str());
        }
    }
    verify_unchanged(project, catalog, &info, &touched)?;

    // Build and commit one staged transaction.
    let commit = current_commit().to_string();
    let mut rec = info.record.clone().unwrap_or_default();
    let mut tx = Transaction::new(project)?;
    let mut native_written = false;
    let mut updated_names: Vec<String> = Vec::new();

    for st in &clean_updates {
        let p = catalog.get(&st.name).expect("in catalog");
        for f in &st.files {
            match f.change {
                FileChange::DripUpdated | FileChange::DripAdded => {
                    let bytes = p.files.get(&f.rel).expect("in catalog").clone();
                    let old = st.disk.get(&f.rel).map(Vec::as_slice);
                    if file_changes_native(&f.rel, old, Some(&bytes)) {
                        native_written = true;
                    }
                    tx.write_file(f.rel.clone(), bytes)?;
                }
                FileChange::DripRemoved => {
                    let old = st.disk.get(&f.rel).map(Vec::as_slice);
                    if file_changes_native(&f.rel, old, None) {
                        native_written = true;
                    }
                    tx.delete_file(f.rel.clone())?;
                }
                _ => {}
            }
        }
        rec.plugins.insert(p.name.clone(), entry_for(p, &commit));
        updated_names.push(p.name.clone());
    }

    for dep in &missing_deps {
        if dep.has_native() {
            native_written = true;
        }
        for (rel, bytes) in &dep.files {
            tx.write_file(rel.clone(), bytes.clone())?;
        }
        rec.plugins
            .insert(dep.name.clone(), entry_for(dep, &commit));
        updated_names.push(dep.name.clone());
    }

    for st in &to_forget {
        rec.plugins.remove(&st.name);
        updated_names.push(st.name.clone());
    }

    for st in &untracked_same {
        let p = catalog.get(&st.name).expect("in catalog");
        rec.plugins.insert(p.name.clone(), entry_for(p, &commit));
        updated_names.push(p.name.clone());
    }

    for st in &needing_choice {
        let p = catalog.get(&st.name).expect("in catalog");
        let Some(PluginDecision::Files(choices)) = decisions.get(&st.name) else {
            continue;
        };
        for f in &st.files {
            let old = st.disk.get(&f.rel).map(Vec::as_slice);
            match f.change {
                FileChange::DripUpdated | FileChange::DripAdded => {
                    let bytes = p.files.get(&f.rel).expect("in catalog").clone();
                    if file_changes_native(&f.rel, old, Some(&bytes)) {
                        native_written = true;
                    }
                    tx.write_file(f.rel.clone(), bytes)?;
                }
                FileChange::DripRemoved => {
                    if file_changes_native(&f.rel, old, None) {
                        native_written = true;
                    }
                    tx.delete_file(f.rel.clone())?;
                }
                FileChange::Conflict(_) => {
                    if choices.get(&f.rel) == Some(&FileChoice::TakeTheirs) {
                        let new_bytes = p.files.get(&f.rel).map(Vec::as_slice);
                        if file_changes_native(&f.rel, old, new_bytes) {
                            native_written = true;
                        }
                        if let Some(bytes) = p.files.get(&f.rel) {
                            tx.write_file(f.rel.clone(), bytes.clone())?;
                        } else {
                            tx.delete_file(f.rel.clone())?;
                        }
                    }
                }
                FileChange::Same | FileChange::AppChanged(_) => {}
            }
        }
        // Recording the upstream hashes as the new base means files where the user chose "keep mine"
        // now show as `changed` (app edit only) until a future update changes them again.
        rec.plugins.insert(p.name.clone(), entry_for(p, &commit));
        updated_names.push(p.name.clone());
    }

    tx.set_record(rec.encode());
    tx.commit()?;

    let _ = writeln!(output, "Synced {}", updated_names.join(", "));
    if native_written {
        let _ = writeln!(
            output,
            "Reminder: native code changed — run `drip native` and rebuild the APK"
        );
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileChoice {
    KeepMine,
    TakeTheirs,
}

enum PluginDecision {
    Skip,
    Files(BTreeMap<String, FileChoice>),
}

fn resolve_plugin_interactively(
    st: &PluginStatus,
    info: &PluginInfo,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<PluginDecision, String> {
    let mut choices = BTreeMap::new();
    let conflicting: Vec<&detect::FileStatus> = st
        .files
        .iter()
        .filter(|f| matches!(f.change, FileChange::Conflict(_)))
        .collect();

    if conflicting.is_empty() {
        // Plugin had non-overlapping Drip updates and app edits on different files.
        loop {
            let _ = write!(
                output,
                "Plugin `{}` has both app edits and Drip updates on separate files. [u]pdate Drip files (keep app edits), [s]kip: ",
                st.name
            );
            let _ = output.flush();
            let line = read_answer(input)?;
            match line.as_str() {
                "u" | "update" => return Ok(PluginDecision::Files(choices)),
                "s" | "skip" => return Ok(PluginDecision::Skip),
                _ => {
                    let _ = writeln!(output, "Type `u` to update or `s` to skip");
                }
            }
        }
    }

    for f in conflicting {
        loop {
            let old = st.disk.get(&f.rel).map(Vec::as_slice);
            let new = info.files.get(&f.rel).map(Vec::as_slice);
            let native_tag = if is_native_path(&f.rel) || file_changes_native(&f.rel, old, new) {
                " (native — new APK if taken)"
            } else {
                ""
            };
            let _ = write!(
                output,
                "Conflict in plugins/{}{native_tag} — [k]eep mine, [t]ake theirs, [d]iff, [s]kip plugin: ",
                f.rel
            );
            let _ = output.flush();
            let line = read_answer(input)?;
            match line.as_str() {
                "k" | "keep" => {
                    choices.insert(f.rel.clone(), FileChoice::KeepMine);
                    break;
                }
                "t" | "take" => {
                    choices.insert(f.rel.clone(), FileChoice::TakeTheirs);
                    break;
                }
                "s" | "skip" => return Ok(PluginDecision::Skip),
                "d" | "diff" => {
                    let mine = st.disk.get(&f.rel).map(Vec::as_slice);
                    let theirs = info.files.get(&f.rel).map(Vec::as_slice);
                    let _ = write!(output, "{}", simple_diff(&f.rel, mine, theirs));
                }
                _ => {
                    let _ = writeln!(
                        output,
                        "Type `k` (keep mine), `t` (take theirs), `d` (diff), or `s` (skip)"
                    );
                }
            }
        }
    }
    Ok(PluginDecision::Files(choices))
}

fn read_answer(input: &mut dyn BufRead) -> Result<String, String> {
    let mut line = String::new();
    let n = input
        .read_line(&mut line)
        .map_err(|e| format!("could not read answer: {e}"))?;
    if n == 0 {
        return Err("Nothing was done".into());
    }
    Ok(line.trim().to_ascii_lowercase())
}

fn confirm_yes(
    question: &str,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<bool, String> {
    let _ = write!(output, "{question} Type `yes`: ");
    let _ = output.flush();
    let answer = read_answer(input)?;
    Ok(matches!(answer.as_str(), "yes" | "y"))
}

fn select_installed<'a>(
    info: &'a Inspection,
    catalog: &Catalog,
    names: &[String],
    include_own: bool,
) -> Result<Vec<&'a PluginStatus>, String> {
    if names.is_empty() {
        return Ok(info
            .plugins
            .values()
            .filter(|p| include_own || p.kind != Kind::Own)
            .collect());
    }
    let mut out = Vec::new();
    for name in names {
        validate_name(name)?;
        if let Some(st) = info.plugins.get(name) {
            out.push(st);
        } else if let Some(parent) = catalog.companions.get(name) {
            return Err(format!(
                "`{name}` is part of `{parent}`\n  Fix: use `{parent}` instead"
            ));
        } else if catalog.plugins.contains_key(name) {
            return Err(format!(
                "Plugin `{name}` is not in this app\n  Fix: run `drip plugin add {name}`"
            ));
        } else {
            return Err(format!(
                "There is no plugin called `{name}` in this app\n  Fix: run `drip plugin` to list available plugins"
            ));
        }
    }
    Ok(out)
}

fn kind_label(kind: &Kind) -> &str {
    match kind {
        Kind::Same => "same",
        Kind::Older => "older",
        Kind::Changed => "changed",
        Kind::Both => "both",
        Kind::Gone => "gone",
        Kind::Unknown => "unknown",
        Kind::Removed => "removed",
        Kind::Renamed(_) => "renamed",
        Kind::Own => "own",
    }
}

fn styled_kind(kind: &Kind) -> String {
    match kind {
        Kind::Same => paint::paint(paint::GOOD, "same"),
        Kind::Older => paint::paint(paint::WARN, "older"),
        Kind::Changed => paint::paint(paint::WARN, "changed"),
        Kind::Both => paint::paint(paint::BAD, "both"),
        Kind::Gone => paint::paint(paint::WARN, "gone"),
        Kind::Unknown => paint::paint(paint::WARN, "unknown"),
        Kind::Removed => paint::paint(paint::WARN, "removed"),
        Kind::Renamed(to) => paint::paint(paint::WARN, format!("renamed -> {to}")),
        Kind::Own => "own".into(),
    }
}

fn describe_file_change(f: &detect::FileStatus, origin: Option<&str>) -> Option<String> {
    let native = if f.native { " [native]" } else { "" };
    let source = origin.unwrap_or("this Drip");
    let source_short = origin.unwrap_or("Drip");
    let text = match &f.change {
        FileChange::Same => return None,
        FileChange::DripUpdated => format!("~ plugins/{}{native} (updated in {source})", f.rel),
        FileChange::DripAdded => format!("+ plugins/{}{native} (new in {source})", f.rel),
        FileChange::DripRemoved => format!("- plugins/{}{native} (removed in {source})", f.rel),
        FileChange::AppChanged(AppEdit::Modified) => {
            format!("M plugins/{}{native} (changed by this app)", f.rel)
        }
        FileChange::AppChanged(AppEdit::Deleted) => {
            format!("D plugins/{}{native} (deleted by this app)", f.rel)
        }
        FileChange::AppChanged(AppEdit::Extra) => {
            format!("A plugins/{}{native} (added by this app)", f.rel)
        }
        FileChange::Conflict(ConflictKind::BothModified) => {
            format!(
                "! plugins/{}{native} (changed by both this app and {source_short})",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::AppDeletedDripModified) => {
            format!(
                "! plugins/{}{native} (deleted by app, updated by {source_short})",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::AppModifiedDripRemoved) => {
            format!(
                "! plugins/{}{native} (changed by app, removed by {source_short})",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::AppAddedDripAdded) => {
            format!(
                "! plugins/{}{native} (added by both app and {source_short})",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::UntrackedDiffers) => {
            format!("? plugins/{}{native} (differs from {source})", f.rel)
        }
        FileChange::Conflict(ConflictKind::UntrackedMissing) => {
            format!("? plugins/{}{native} (missing in this app)", f.rel)
        }
        FileChange::Conflict(ConflictKind::UntrackedExtra) => {
            format!("? plugins/{}{native} (extra file in this app)", f.rel)
        }
    };
    Some(text)
}

/// Compact line diff between the app's file (`mine`) and this Drip's file (`theirs`).
fn simple_diff(rel: &str, mine: Option<&[u8]>, theirs: Option<&[u8]>) -> String {
    let mut out = format!("--- mine:   plugins/{rel}\n+++ theirs: drip/{rel}\n");
    let (Some(a), Some(b)) = (
        mine.and_then(|b| std::str::from_utf8(b).ok()),
        theirs.and_then(|b| std::str::from_utf8(b).ok()),
    ) else {
        match (mine, theirs) {
            (None, Some(b)) => {
                out.push_str(&format!("(missing in app; {} bytes in Drip)\n", b.len()))
            }
            (Some(a), None) => {
                out.push_str(&format!("({} bytes in app; removed in Drip)\n", a.len()))
            }
            _ => out.push_str("(binary files differ)\n"),
        }
        return out;
    };
    let a_lines: Vec<&str> = a.lines().collect();
    let b_lines: Vec<&str> = b.lines().collect();
    if a_lines.len().saturating_mul(b_lines.len()) > 400_000 {
        for line in &a_lines {
            out.push_str(&format!("-{line}\n"));
        }
        for line in &b_lines {
            out.push_str(&format!("+{line}\n"));
        }
        return out;
    }
    let (m, n) = (a_lines.len(), b_lines.len());
    let mut dp = vec![vec![0u32; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i][j] = if a_lines[i] == b_lines[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut ops: Vec<(char, &str)> = Vec::new();
    while i < m && j < n {
        if a_lines[i] == b_lines[j] {
            ops.push((' ', a_lines[i]));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            ops.push(('-', a_lines[i]));
            i += 1;
        } else {
            ops.push(('+', b_lines[j]));
            j += 1;
        }
    }
    while i < m {
        ops.push(('-', a_lines[i]));
        i += 1;
    }
    while j < n {
        ops.push(('+', b_lines[j]));
        j += 1;
    }
    let changed: Vec<bool> = ops.iter().map(|(c, _)| *c != ' ').collect();
    let mut show = vec![false; ops.len()];
    for (idx, is_chg) in changed.iter().enumerate() {
        if *is_chg {
            let start = idx.saturating_sub(2);
            let end = (idx + 3).min(ops.len());
            for flag in &mut show[start..end] {
                *flag = true;
            }
        }
    }
    let mut prev = false;
    for (idx, (tag, line)) in ops.iter().enumerate() {
        if show[idx] {
            if !prev && idx > 0 {
                out.push_str("...\n");
            }
            out.push_str(&format!("{tag}{line}\n"));
            prev = true;
        } else {
            prev = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{self, Cursor, Read};

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("drip-plugin-unit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_catalog(v: u8) -> Catalog {
        let mut cat = Catalog::default();
        let mut http_files = BTreeMap::new();
        http_files.insert("http.drip".into(), format!("// http v{v}\n").into_bytes());
        http_files.insert(
            "http_android/http_android.drip".into(),
            b"use http\nanswer Http\n".to_vec(),
        );
        http_files.insert(
            "http_android/native/HttpAnswer.kt".into(),
            format!("// kt v{v}\n").into_bytes(),
        );
        if v >= 2 {
            http_files.insert(
                "http_android/native/Extra.kt".into(),
                b"// new helper\n".to_vec(),
            );
        }
        cat.plugins.insert(
            "http".into(),
            PluginInfo {
                name: "http".into(),
                about: "HTTP requests".into(),
                deps: vec![],
                notes: vec![],
                files: http_files,
                from: None,
            },
        );
        cat.companions.insert("http_android".into(), "http".into());

        let mut json_files = BTreeMap::new();
        json_files.insert("json.drip".into(), format!("// json v{v}\n").into_bytes());
        cat.plugins.insert(
            "json".into(),
            PluginInfo {
                name: "json".into(),
                about: "JSON".into(),
                deps: vec![],
                notes: vec![],
                files: json_files,
                from: None,
            },
        );
        cat
    }

    #[test]
    fn three_way_sync_handles_older_changed_both_and_interactive_choices() {
        let dir = temp_dir("3way");
        let cat1 = fake_catalog(1);
        let cat2 = fake_catalog(2);

        add(&dir, &cat1, &["http".into(), "json".into()], false).unwrap();

        fs::write(dir.join("plugins/json.drip"), "// json app edit\n").unwrap();

        let st1 = inspect(&dir, &cat1).unwrap();
        assert_eq!(st1.plugins["http"].kind, Kind::Same);
        assert_eq!(st1.plugins["json"].kind, Kind::Changed);

        let st2 = inspect(&dir, &cat2).unwrap();
        assert_eq!(st2.plugins["http"].kind, Kind::Older);
        assert!(st2.plugins["http"].needs_new_apk(&cat2));
        assert_eq!(st2.plugins["json"].kind, Kind::Both);

        let mut out = Vec::new();
        let err = sync(
            &dir,
            &cat2,
            &[],
            false,
            true,
            false,
            false,
            &mut Cursor::new(b""),
            &mut out,
        )
        .unwrap_err();
        assert!(err.contains("json"), "{err}");
        assert_eq!(
            fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
            "// json app edit\n"
        );

        out.clear();
        sync(
            &dir,
            &cat2,
            &["http".into()],
            false,
            true,
            false,
            false,
            &mut Cursor::new(b""),
            &mut out,
        )
        .unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains("Needs a new APK"), "{said}");
        assert!(dir.join("plugins/http_android/native/Extra.kt").is_file());
        assert_eq!(
            inspect(&dir, &cat2).unwrap().plugins["http"].kind,
            Kind::Same
        );

        let mut out = Vec::new();
        sync(
            &dir,
            &cat2,
            &["json".into()],
            false,
            false,
            true,
            false,
            &mut Cursor::new(b"d\nk\nyes\n"),
            &mut out,
        )
        .unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(
            said.contains("-// json app edit") && said.contains("+// json v2"),
            "{said}"
        );
        assert_eq!(
            fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
            "// json app edit\n"
        );
        assert_eq!(
            inspect(&dir, &cat2).unwrap().plugins["json"].kind,
            Kind::Changed
        );

        let cat3 = fake_catalog(3);
        assert_eq!(
            inspect(&dir, &cat3).unwrap().plugins["json"].kind,
            Kind::Both
        );
        let mut out = Vec::new();
        sync(
            &dir,
            &cat3,
            &["json".into()],
            false,
            false,
            true,
            false,
            &mut Cursor::new(b"t\nyes\n"),
            &mut out,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
            "// json v3\n"
        );
        assert_eq!(
            inspect(&dir, &cat3).unwrap().plugins["json"].kind,
            Kind::Same
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn removed_and_renamed_plugins_never_delete_app_files() {
        let dir = temp_dir("removed-renamed");
        let cat1 = fake_catalog(1);
        add(&dir, &cat1, &["http".into(), "json".into()], false).unwrap();

        let mut cat2 = Catalog::default();
        cat2.renamed.insert("http".into(), "web".into());
        let st = inspect(&dir, &cat2).unwrap();
        assert_eq!(st.plugins["http"].kind, Kind::Renamed("web".into()));
        assert_eq!(st.plugins["json"].kind, Kind::Removed);

        let mut out = Vec::new();
        sync(
            &dir,
            &cat2,
            &[],
            false,
            true,
            false,
            false,
            &mut Cursor::new(b""),
            &mut out,
        )
        .unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(
            said.contains("renamed to `web`") && said.contains("no longer shipped"),
            "{said}"
        );
        assert!(dir.join("plugins/http.drip").is_file());
        assert!(dir.join("plugins/json.drip").is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    /// Simulates a `sync` killed after replacing one file of a multi-file plugin before updating `drip.plugins`.
    #[test]
    fn halfway_killed_sync_is_finished_cleanly_by_next_sync() {
        let dir = temp_dir("halfway-sync");
        let cat1 = fake_catalog(1);
        let cat2 = fake_catalog(2);
        add(&dir, &cat1, &["http".into()], false).unwrap();

        // Simulate kill after `http.drip` was renamed to v2, while `HttpAnswer.kt` is still v1 and `drip.plugins` is still v1.
        fs::write(dir.join("plugins/http.drip"), "// http v2\n").unwrap();
        assert_eq!(
            inspect(&dir, &cat2).unwrap().plugins["http"].kind,
            Kind::Older
        );

        let mut out = Vec::new();
        sync(
            &dir,
            &cat2,
            &["http".into()],
            false,
            true,
            false,
            false,
            &mut Cursor::new(b""),
            &mut out,
        )
        .unwrap();
        assert_eq!(
            inspect(&dir, &cat2).unwrap().plugins["http"].kind,
            Kind::Same
        );
        assert_eq!(
            fs::read_to_string(dir.join("plugins/http_android/native/HttpAnswer.kt")).unwrap(),
            "// kt v2\n"
        );
        assert!(dir.join("plugins/http_android/native/Extra.kt").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A `BufRead` that mutates a file on disk right while an interactive prompt is waiting for user input.
    struct MutatingInput {
        inner: Cursor<Vec<u8>>,
        on_read: Option<Box<dyn FnOnce()>>,
    }

    impl Read for MutatingInput {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.inner.read(buf)
        }
    }

    impl BufRead for MutatingInput {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if let Some(f) = self.on_read.take() {
                f();
            }
            self.inner.fill_buf()
        }

        fn consume(&mut self, amt: usize) {
            self.inner.consume(amt);
        }
    }

    #[test]
    fn file_edited_while_prompt_is_open_stops_without_overwriting() {
        let dir = temp_dir("toctou");
        let cat1 = fake_catalog(1);
        let cat2 = fake_catalog(2);
        add(&dir, &cat1, &["http".into()], false).unwrap();

        // Case 1: user edits `plugins/http.drip` while `Apply these changes?` is open.
        let file = dir.join("plugins/http.drip");
        let file_clone = file.clone();
        let mut input = MutatingInput {
            inner: Cursor::new(b"yes\n".to_vec()),
            on_read: Some(Box::new(move || {
                fs::write(&file_clone, "// saved in editor mid-prompt\n").unwrap();
            })),
        };
        let mut out = Vec::new();
        let err = sync(
            &dir,
            &cat2,
            &["http".into()],
            false,
            false,
            true,
            false,
            &mut input,
            &mut out,
        )
        .unwrap_err();
        assert!(err.contains("changed on disk while waiting"), "{err}");
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "// saved in editor mid-prompt\n"
        );
        // `Extra.kt` was NOT written either.
        assert!(!dir.join("plugins/http_android/native/Extra.kt").exists());

        // Case 2: a previously missing file (`Extra.kt`) appears on disk while prompt is open.
        fs::write(&file, "// http v1\n").unwrap();
        let extra = dir.join("plugins/http_android/native/Extra.kt");
        let extra_clone = extra.clone();
        let mut input2 = MutatingInput {
            inner: Cursor::new(b"yes\n".to_vec()),
            on_read: Some(Box::new(move || {
                fs::write(&extra_clone, "// created mid-prompt\n").unwrap();
            })),
        };
        let err2 = sync(
            &dir,
            &cat2,
            &["http".into()],
            false,
            false,
            true,
            false,
            &mut input2,
            &mut out,
        )
        .unwrap_err();
        assert!(err2.contains("changed on disk while waiting"), "{err2}");
        assert_eq!(
            fs::read_to_string(&extra).unwrap(),
            "// created mid-prompt\n"
        );

        // Case 3: `drip.plugins` itself changes while prompt is open.
        fs::remove_file(&extra).unwrap();
        let rec_path = dir.join(record::FILE);
        let rec_clone = rec_path.clone();
        let mut input3 = MutatingInput {
            inner: Cursor::new(b"yes\n".to_vec()),
            on_read: Some(Box::new(move || {
                let mut s = fs::read_to_string(&rec_clone).unwrap();
                s.push_str("# concurrent edit\n");
                fs::write(&rec_clone, s).unwrap();
            })),
        };
        let err3 = sync(
            &dir,
            &cat2,
            &["http".into()],
            false,
            false,
            true,
            false,
            &mut input3,
            &mut out,
        )
        .unwrap_err();
        assert!(err3.contains("drip.plugins changed on disk"), "{err3}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn take_theirs_on_effect_interface_change_warns_new_apk() {
        let dir = temp_dir("effect-apk");
        let mut cat1 = Catalog::default();
        cat1.plugins.insert(
            "ping".into(),
            PluginInfo {
                name: "ping".into(),
                about: "Ping".into(),
                deps: vec![],
                notes: vec![],
                files: BTreeMap::from([(
                    "ping.drip".into(),
                    b"pub effect Ping { go() -> int }\n".to_vec(),
                )]),
                from: None,
            },
        );
        let mut cat2 = Catalog::default();
        cat2.plugins.insert(
            "ping".into(),
            PluginInfo {
                name: "ping".into(),
                about: "Ping".into(),
                deps: vec![],
                notes: vec![],
                files: BTreeMap::from([(
                    "ping.drip".into(),
                    b"pub effect Ping { go(ms: int) -> int }\n".to_vec(),
                )]),
                from: None,
            },
        );
        add(&dir, &cat1, &["ping".into()], false).unwrap();
        // App edits a comment so it's a `Both` conflict.
        fs::write(
            dir.join("plugins/ping.drip"),
            "// mine\npub effect Ping { go() -> int }\n",
        )
        .unwrap();

        let mut out = Vec::new();
        sync(
            &dir,
            &cat2,
            &["ping".into()],
            false,
            false,
            true,
            false,
            &mut Cursor::new(b"t\nyes\n"),
            &mut out,
        )
        .unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains("Reminder: native code changed"), "{said}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repo_add_asks_confirm_yes_and_respects_no_and_yes() {
        let dir = temp_dir("repo-confirm");
        fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
        let src = Source {
            address: "https://github.com/somebody/charts".into(),
            wanted: None,
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
        };
        let mut cat = Catalog::default();
        cat.plugins.insert(
            "charts".into(),
            PluginInfo {
                name: "charts".into(),
                about: "Charts".into(),
                deps: vec![],
                notes: vec![],
                files: BTreeMap::from([(
                    "charts.drip".into(),
                    b"pub fn a() -> int { 1 }\n".to_vec(),
                )]),
                from: Some(src.clone()),
            },
        );

        // Answering "no" writes nothing.
        let mut out = Vec::new();
        let err = add_with_io(
            &dir,
            &cat,
            &["charts".into()],
            Some(&src),
            false,
            false,
            true,
            false,
            &mut Cursor::new(b"no\n"),
            &mut out,
        )
        .unwrap_err();
        assert!(err.contains("Nothing was done"), "{err}");
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains("Add these?"), "{said}");
        assert!(said.contains("Native code: none"), "{said}");
        assert!(!dir.join("plugins").exists());

        // Answering "yes" writes the plugin and records the source.
        let mut out = Vec::new();
        add_with_io(
            &dir,
            &cat,
            &["charts".into()],
            Some(&src),
            false,
            false,
            true,
            false,
            &mut Cursor::new(b"yes\n"),
            &mut out,
        )
        .unwrap();
        assert!(dir.join("plugins/charts.drip").is_file());
        let rec = fs::read_to_string(dir.join(record::FILE)).unwrap();
        assert!(
            rec.contains("plugin charts 0123456789abcdef0123456789abcdef01234567 https://github.com/somebody/charts\n"),
            "{rec}"
        );

        // Interactive `both` conflict resolution on a repository plugin keeps source & updates commit.
        fs::write(dir.join("plugins/charts.drip"), "pub fn a() -> int { 9 }\n").unwrap();
        let src2 = Source {
            address: "https://github.com/somebody/charts".into(),
            wanted: None,
            commit: "fedcba9876543210fedcba9876543210fedcba98".into(),
        };
        let mut cat2 = Catalog::default();
        cat2.fetched_sources.insert((src2.address.clone(), None));
        cat2.plugins.insert(
            "charts".into(),
            PluginInfo {
                name: "charts".into(),
                about: "Charts".into(),
                deps: vec![],
                notes: vec![],
                files: BTreeMap::from([(
                    "charts.drip".into(),
                    b"pub fn a() -> int { 2 }\n".to_vec(),
                )]),
                from: Some(src2.clone()),
            },
        );
        let mut out = Vec::new();
        sync(
            &dir,
            &cat2,
            &["charts".into()],
            false,
            false,
            true,
            false,
            &mut Cursor::new(b"d\nt\nyes\n"),
            &mut out,
        )
        .unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(
            said.contains("Both this app and https://github.com/somebody/charts changed"),
            "{said}"
        );
        assert_eq!(
            fs::read_to_string(dir.join("plugins/charts.drip")).unwrap(),
            "pub fn a() -> int { 2 }\n"
        );
        let rec2 = fs::read_to_string(dir.join(record::FILE)).unwrap();
        assert!(
            rec2.contains("plugin charts fedcba9876543210fedcba9876543210fedcba98 https://github.com/somebody/charts\n"),
            "{rec2}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
