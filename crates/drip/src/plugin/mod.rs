//! `drip plugin`: list, add, check status of, and safely sync the plugins that come with Drip.
//! Design and decisions live in `docs/plugins.md`.

pub mod catalog;
pub mod detect;
pub mod record;
pub mod safety;

use crate::app::{self, Open};
use crate::cli::{Plugin as PluginCli, PluginAction};
use crate::older;
use crate::paint;
use catalog::{Catalog, PluginInfo, is_native_path, requirements};
use detect::{AppEdit, ConflictKind, FileChange, Inspection, Kind, PluginStatus, inspect};
use record::{Entry, Record, current_commit, short_commit};
use safety::{Transaction, validate_name};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, IsTerminal, Write, stdin};
use std::path::{Path, PathBuf};

pub fn command(asked: &PluginCli) -> bool {
    let catalog = Catalog::builtin();
    let project = find_project();
    let result = match &asked.action {
        None => list(&project, &catalog),
        Some(PluginAction::Add { names, tries }) => add(&project, &catalog, names, *tries),
        Some(PluginAction::Status { names }) => status(&project, &catalog, names),
        Some(PluginAction::Sync { names, tries, yes }) => {
            let mut input = stdin().lock();
            let mut output = anstream::stdout().lock();
            sync(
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
    };
    match result {
        Ok(()) => true,
        Err(why) => {
            paint::err(why);
            false
        }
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
        rec.plugins.insert(
            info.name.clone(),
            Entry {
                commit: commit.clone(),
                files: info.file_hashes(),
            },
        );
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
pub fn installed_names() -> Vec<(String, String)> {
    let catalog = Catalog::builtin();
    let project = find_project();
    let Ok(info) = inspect(&project, &catalog) else {
        return vec![];
    };
    info.plugins
        .values()
        .filter(|p| p.kind != Kind::Own)
        .map(|p| {
            let about = catalog
                .get(&p.name)
                .map(|c| c.about.clone())
                .unwrap_or_else(|| kind_label(&p.kind).to_string());
            (p.name.clone(), about)
        })
        .collect()
}

/// Finds the app root by walking up from the working directory until a project marker is found.
pub fn find_project() -> PathBuf {
    let Ok(cwd) = std::env::current_dir() else {
        return PathBuf::from(".");
    };
    let home = std::env::home_dir();
    for dir in cwd.ancestors() {
        let has_marker = ["drip.plugins", older::FILE, "main.drip", "app.drip"]
            .iter()
            .any(|name| dir.join(name).symlink_metadata().is_ok_and(|m| m.is_file()));
        let has_plugins = dir
            .join("plugins")
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir());
        if has_marker || has_plugins {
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
        .filter(|p| matches!(p.kind, Kind::Own | Kind::Removed | Kind::Renamed(_)))
        .collect();
    if !extra.is_empty() {
        anstream::println!("\n{}", paint::head("Only in this app"));
        for st in extra {
            let pad = " ".repeat(wide.saturating_sub(st.name.len()) + 2);
            let note = st.notes.first().map(String::as_str).unwrap_or("");
            anstream::println!("  {}{pad}[{}] {note}", st.name, styled_kind(&st.kind));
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

pub fn add(project: &Path, catalog: &Catalog, names: &[String], tries: bool) -> Result<(), String> {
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
            Some(st) if st.tracked => already.push((p, st)),
            Some(st) if st.kind == Kind::Same && !st.tracked => to_adopt.push(p),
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
        return Err(format!(
            "{}\n  Fix: run `drip plugin status` or `drip plugin sync` instead of overwriting them",
            conflicts.join("\n")
        ));
    }

    if let Some(warn) = &info.commit_mismatch {
        paint::out(format!("warning: {warn}"));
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
            println!("{} is already in this app{note}", p.name);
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

    if tries {
        println!("Would add: {}", added_names.join(", "));
        if !deps_added.is_empty() {
            println!("  Dependencies included: {}", deps_added.join(", "));
        }
        for p in &to_copy {
            for rel in p.files.keys() {
                println!("  + plugins/{rel}");
            }
        }
        for p in &to_adopt {
            println!(
                "  = {} (already matches this Drip; would record in {})",
                p.name,
                record::FILE
            );
        }
        print_requirements(&to_copy);
        println!("This was only a try: nothing was written");
        return Ok(());
    }

    let commit = current_commit().to_string();
    let mut rec = info.record.unwrap_or_default();
    let mut tx = Transaction::new(project)?;
    for p in &to_copy {
        for (rel, bytes) in &p.files {
            tx.write_file(rel.clone(), bytes.clone())?;
        }
        rec.plugins.insert(
            p.name.clone(),
            Entry {
                commit: commit.clone(),
                files: p.file_hashes(),
            },
        );
    }
    for p in &to_adopt {
        rec.plugins.insert(
            p.name.clone(),
            Entry {
                commit: commit.clone(),
                files: p.file_hashes(),
            },
        );
    }
    tx.set_record(rec.encode());
    tx.commit()?;

    if !to_copy.is_empty() {
        let list: Vec<&str> = to_copy.iter().map(|p| p.name.as_str()).collect();
        println!("Added {}", list.join(", "));
        if !deps_added.is_empty() {
            println!("  Also added dependencies: {}", deps_added.join(", "));
        }
        for p in &to_copy {
            for rel in p.files.keys() {
                println!("  plugins/{rel}");
            }
        }
    }
    for p in &to_adopt {
        println!(
            "Recorded {} in {} (already matched this Drip)",
            p.name,
            record::FILE
        );
    }
    for (p, st) in &already {
        if st.kind != Kind::Same {
            println!(
                "Note: {} is already here ({}); run `drip plugin sync {}` to review it",
                p.name,
                kind_label(&st.kind),
                p.name
            );
        }
    }

    let need_for: Vec<&PluginInfo> = to_copy.into_iter().chain(to_adopt).collect();
    print_requirements(&need_for);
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

fn print_requirements(plugins: &[&PluginInfo]) {
    let mut hosts = Vec::new();
    let mut own_perms = Vec::new();
    let mut seen_perms = BTreeSet::new();
    let mut merged = BTreeSet::new();
    let mut settings = Vec::new();
    let mut notes = BTreeSet::new();
    let mut has_native = false;

    for p in plugins {
        let req = requirements(p);
        has_native |= req.has_native;
        for h in req.hosts {
            hosts.push((p.name.as_str(), h));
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
    }

    if hosts.is_empty()
        && own_perms.is_empty()
        && merged.is_empty()
        && settings.is_empty()
        && notes.is_empty()
        && !has_native
    {
        return;
    }

    anstream::println!("\n{}", paint::head("What the app needs"));
    for (plugin, effect) in &hosts {
        println!(
            "  Host ({plugin}): add `needs {effect}(\"example.com\")` in each file that calls {effect}"
        );
    }
    if !own_perms.is_empty() {
        println!("  Permissions for the app's AndroidManifest.xml:");
        for perm in &own_perms {
            let ask = if perm.asks_user { ", asks user" } else { "" };
            let uses = perm.uses.join(", ");
            println!("    {}  (for {uses}{ask})", perm.xml_line);
        }
    }
    if !merged.is_empty() {
        let items: Vec<&str> = merged.iter().map(String::as_str).collect();
        println!("  Merged by `drip native`: {}", items.join(", "));
    }
    for (plugin, fields) in &settings {
        println!(
            "  Settings ({plugin}): optional `settings {plugin} {{ {} }}` in app.drip",
            fields.join(", ")
        );
    }
    for note in &notes {
        println!("  Note: {note}");
    }
    if has_native {
        paint::out(
            "  Warning: Needs a new APK — native code was added. Run `drip native` and rebuild the APK",
        );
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
        let origin = match &st.commit {
            Some(c) if st.proven_from_git => format!(" (from Drip {} via git)", short_commit(c)),
            Some(c) => format!(" (from Drip {})", short_commit(c)),
            None => String::new(),
        };
        let apk = if matches!(st.kind, Kind::Older | Kind::Both) && st.needs_new_apk(catalog) {
            " — needs a new APK"
        } else {
            ""
        };
        anstream::println!("  {}{pad}{}{origin}{apk}", st.name, styled_kind(&st.kind));
        if matches!(st.kind, Kind::Older | Kind::Both | Kind::Unknown)
            || !st.tracked && st.kind == Kind::Same
        {
            needs_sync = true;
        }
        for note in &st.notes {
            println!("    {note}");
        }
        for f in &st.files {
            if let Some(line) = describe_file_change(f) {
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
    let selected = select_installed(&info, catalog, names, false)?;
    if selected.is_empty() {
        let _ = writeln!(output, "No Drip plugins in this app to sync");
        return Ok(());
    }

    // Check if any selected plugin that exists in the catalog needs a dependency not yet installed.
    let mut missing_deps: Vec<&PluginInfo> = Vec::new();
    let mut seen_deps: BTreeSet<String> = info.plugins.keys().cloned().collect();
    for st in &selected {
        if let Some(p) = catalog.get(&st.name)
            && let Ok(closure) = catalog.resolve_closure(std::slice::from_ref(&p.name))
        {
            for dep in closure {
                if seen_deps.insert(dep.name.clone()) {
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

    for st in &selected {
        match st.kind {
            Kind::Same if st.tracked => {}
            Kind::Same => untracked_same.push(st),
            Kind::Older => clean_updates.push(st),
            Kind::Changed => app_only.push(st),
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
        let _ = writeln!(
            output,
            "Keeping `{}` as-is (only changed by this app; this Drip has no newer version)",
            st.name
        );
    }

    if clean_updates.is_empty()
        && untracked_same.is_empty()
        && needing_choice.is_empty()
        && missing_deps.is_empty()
    {
        let _ = writeln!(output, "Plugins are up to date");
        return Ok(());
    }

    // Print the full preview before asking or writing anything.
    let mut any_native_change = false;
    let mut any_drip_file_change = false;

    for st in &clean_updates {
        let _ = writeln!(output, "Update `{}`:", st.name);
        if st.needs_new_apk(catalog) {
            any_native_change = true;
        }
        any_drip_file_change = true;
        for f in &st.files {
            if let Some(line) = describe_file_change(f) {
                let _ = writeln!(output, "  {line}");
            }
        }
    }
    for dep in &missing_deps {
        let _ = writeln!(output, "Add new dependency `{}`:", dep.name);
        if dep.has_native() {
            any_native_change = true;
        }
        any_drip_file_change = true;
        for rel in dep.files.keys() {
            let _ = writeln!(output, "  + plugins/{rel}");
        }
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
        let label = if st.kind == Kind::Unknown {
            "Untracked copy differs from this Drip"
        } else {
            "Both this app and Drip changed"
        };
        let _ = writeln!(output, "{label} `{}`:", st.name);
        if st.needs_new_apk(catalog) {
            any_native_change = true;
        }
        for note in &st.notes {
            let _ = writeln!(output, "  {note}");
        }
        for f in &st.files {
            if let Some(line) = describe_file_change(f) {
                let _ = writeln!(output, "  {line}");
            }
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
            "No new APK needed (Drip code only; can go out over the air)"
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

    // Build and commit one atomic transaction.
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
                    if f.native
                        || f.rel.ends_with(".drip")
                            && st
                                .disk
                                .get(&f.rel)
                                .is_some_and(|old| catalog::drip_interface_changed(old, &bytes))
                    {
                        native_written = true;
                    }
                    tx.write_file(f.rel.clone(), bytes)?;
                }
                FileChange::DripRemoved => {
                    if f.native {
                        native_written = true;
                    }
                    tx.delete_file(f.rel.clone())?;
                }
                _ => {}
            }
        }
        rec.plugins.insert(
            p.name.clone(),
            Entry {
                commit: commit.clone(),
                files: p.file_hashes(),
            },
        );
        updated_names.push(p.name.clone());
    }

    for dep in &missing_deps {
        if dep.has_native() {
            native_written = true;
        }
        for (rel, bytes) in &dep.files {
            tx.write_file(rel.clone(), bytes.clone())?;
        }
        rec.plugins.insert(
            dep.name.clone(),
            Entry {
                commit: commit.clone(),
                files: dep.file_hashes(),
            },
        );
        updated_names.push(dep.name.clone());
    }

    for st in &untracked_same {
        let p = catalog.get(&st.name).expect("in catalog");
        rec.plugins.insert(
            p.name.clone(),
            Entry {
                commit: commit.clone(),
                files: p.file_hashes(),
            },
        );
        updated_names.push(p.name.clone());
    }

    for st in &needing_choice {
        let p = catalog.get(&st.name).expect("in catalog");
        let Some(PluginDecision::Files(choices)) = decisions.get(&st.name) else {
            continue;
        };
        for f in &st.files {
            match f.change {
                FileChange::DripUpdated | FileChange::DripAdded => {
                    let bytes = p.files.get(&f.rel).expect("in catalog").clone();
                    if f.native {
                        native_written = true;
                    }
                    tx.write_file(f.rel.clone(), bytes)?;
                }
                FileChange::DripRemoved => {
                    if f.native {
                        native_written = true;
                    }
                    tx.delete_file(f.rel.clone())?;
                }
                FileChange::Conflict(_) => {
                    if choices.get(&f.rel) == Some(&FileChoice::TakeTheirs) {
                        if f.native {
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
        // Recording Drip's current hashes as the new base means files where the user chose "keep mine"
        // now show as `changed` (app edit only) until a future Drip changes them again.
        rec.plugins.insert(
            p.name.clone(),
            Entry {
                commit: commit.clone(),
                files: p.file_hashes(),
            },
        );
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
            let native_tag = if is_native_path(&f.rel) {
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
        Kind::Unknown => paint::paint(paint::WARN, "unknown"),
        Kind::Removed => paint::paint(paint::WARN, "removed"),
        Kind::Renamed(to) => paint::paint(paint::WARN, format!("renamed -> {to}")),
        Kind::Own => "own".into(),
    }
}

fn describe_file_change(f: &detect::FileStatus) -> Option<String> {
    let native = if f.native { " [native]" } else { "" };
    let text = match &f.change {
        FileChange::Same => return None,
        FileChange::DripUpdated => format!("~ plugins/{}{native} (updated in this Drip)", f.rel),
        FileChange::DripAdded => format!("+ plugins/{}{native} (new in this Drip)", f.rel),
        FileChange::DripRemoved => format!("- plugins/{}{native} (removed in this Drip)", f.rel),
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
                "! plugins/{}{native} (changed by both this app and Drip)",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::AppDeletedDripModified) => {
            format!(
                "! plugins/{}{native} (deleted by app, updated by Drip)",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::AppModifiedDripRemoved) => {
            format!(
                "! plugins/{}{native} (changed by app, removed by Drip)",
                f.rel
            )
        }
        FileChange::Conflict(ConflictKind::AppAddedDripAdded) => {
            format!("! plugins/{}{native} (added by both app and Drip)", f.rel)
        }
        FileChange::Conflict(ConflictKind::UntrackedDiffers) => {
            format!("? plugins/{}{native} (differs from this Drip)", f.rel)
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
    // Bound DP table size so huge files stay instant.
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
    // Print hunks with 2 lines of context.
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
    use std::io::Cursor;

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

        // App edits `json.drip`, leaves `http` untouched.
        fs::write(dir.join("plugins/json.drip"), "// json app edit\n").unwrap();

        let st1 = inspect(&dir, &cat1).unwrap();
        assert_eq!(st1.plugins["http"].kind, Kind::Same);
        assert_eq!(st1.plugins["json"].kind, Kind::Changed);

        // Now Drip upgrades to v2: `http` is Older (needs new APK), `json` is Both.
        let st2 = inspect(&dir, &cat2).unwrap();
        assert_eq!(st2.plugins["http"].kind, Kind::Older);
        assert!(st2.plugins["http"].needs_new_apk(&cat2));
        assert_eq!(st2.plugins["json"].kind, Kind::Both);

        // Non-interactive `--yes` sync across all must refuse to overwrite `json`.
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

        // `--yes` on just `http` updates cleanly and adds Extra.kt.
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

        // Interactive conflict on `json`: inspect diff, choose `keep mine`, confirm `yes`.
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
        // App edit is preserved, and status is now `Changed` (not `Both`) on v2!
        assert_eq!(
            fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
            "// json app edit\n"
        );
        assert_eq!(
            inspect(&dir, &cat2).unwrap().plugins["json"].kind,
            Kind::Changed
        );

        // When Drip v3 arrives, `json` becomes `Both` again; choosing `take theirs` adopts v3.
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
        // `json` is completely gone from cat2.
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
        // Files stay untouched so the app keeps building.
        assert!(dir.join("plugins/http.drip").is_file());
        assert!(dir.join("plugins/json.drip").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
