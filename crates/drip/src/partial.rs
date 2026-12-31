//! `drip release --partial`: the part of a change that an older app build can run. It gets the new files that fit, together with the
//! others as they were in the release that it runs now: `docs/release.md`.

use crate::app::{self, App, Open};
use crate::lists::{add_saved, all_sources, saved_names};
use crate::needs;
use crate::release::{Kept, Scripts, Stuck};
use crate::run::{Quiet, quiet_tests};
use drip_compiler::environment::Mode;
use drip_compiler::{Lines, saved};
use drip_engine::release::{List, Name, sha256};
use drip_release::{Build, Made, Manifest, Part, runs};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// What every mix of a release is made from.
pub(crate) struct Mixer<'a> {
    pub(crate) file: &'a str,
    /// The app as it is now.
    pub(crate) app: &'a App,
    pub(crate) manifest: &'a Manifest,
    pub(crate) kept: &'a Kept,
    pub(crate) deny_missing: bool,
}

/// New files together with older ones, which fit each other and the build that they are for.
pub(crate) struct Mix {
    pub(crate) made: Made,
    /// Which line each instruction comes from, for each module.
    pub(crate) lines: BTreeMap<Name, Vec<u8>>,
    /// The names of the saved values in these files.
    pub(crate) there: BTreeSet<String>,
    who: String,
    open: Open,
    index: app::Index,
}

/// A file as it was in the release that a build runs.
struct Older {
    /// Where it was, below the folder of the app.
    path: PathBuf,
    text: String,
}

/// The older files by their names, which are those of their modules.
struct Before {
    release: u64,
    files: BTreeMap<String, Older>,
    modules: BTreeSet<Name>,
}

impl Mixer<'_> {
    /// Takes files back to how they were until everything fits. `stuck` says what doesn't fit in the app as it is now. Gives the reason when
    /// nothing new is left.
    pub(crate) fn mix(&self, can: &List, who: &str, stuck: Stuck) -> Result<Mix, String> {
        let before = self.before(can)?;
        let mut back: BTreeMap<String, String> = BTreeMap::new();
        if !before.take_back(self.app, &stuck.parts, &mut back) {
            return Err(alone(&stuck));
        }
        loop {
            let open = self.open(&before, &back);
            let (apps, problems) = app::load_with(&[&self.file.to_string()], &open);
            if let Some(problem) = problems.first() {
                return Err(problem.clone());
            }
            let app = apps.into_iter().next().ok_or("there is no app")?;
            let is_new = |file: &app::File| {
                let old = before.files.get(&file.name);
                old.is_none_or(|old| old.text != file.text)
            };
            if !app.files.iter().any(is_new) {
                return Err("the files that would be left are those that it has already".into());
            }
            let stuck = match self.compile(&app, can, who)? {
                Ok((made, lines, there)) => {
                    if made
                        .modules
                        .iter()
                        .all(|it| before.modules.contains(&sha256(it)))
                    {
                        return Err("what would be left does the same as what it has".into());
                    }
                    let files = back.iter().map(|(name, why)| {
                        let path = before.files[name].path.display();
                        format!("{path}: {why}")
                    });
                    let part = Part {
                        from: before.release,
                        files: files.collect(),
                        lacks: vec![],
                    };
                    return Ok(Mix {
                        made: Made {
                            part: Some(part),
                            ..made
                        },
                        lines,
                        there,
                        who: who.into(),
                        open,
                        index: app.index,
                    });
                }
                Err(stuck) => stuck,
            };
            if !before.take_back(&app, &stuck.parts, &mut back) {
                return Err(alone(&stuck));
            }
        }
    }

    /// Checks and makes this app for the build. Outside is what no older file helps with, and inside what doesn't fit.
    #[allow(clippy::type_complexity)]
    fn compile(
        &self,
        app: &App,
        can: &List,
        who: &str,
    ) -> Result<Result<(Made, BTreeMap<Name, Vec<u8>>, BTreeSet<String>), Stuck>, String> {
        let (typed, errors) = app.check_with(Mode::Build, self.deny_missing);
        let Some(mut typed) = typed else {
            let wrong = errors.iter().filter(|it| !it.warning);
            let parts: Vec<_> = wrong
                .map(|it| (Some(it.file), it.message.clone()))
                .collect();
            return Ok(Err(Stuck {
                why: String::new(),
                parts,
            }));
        };
        let joined = |all: Vec<String>| all.join("\n");
        typed.asks_user = needs::asked(app, &typed).map_err(joined)?;
        let scripts = Scripts::older(app, &typed, self.manifest).map_err(joined)?;
        let mut compiled = match scripts.compile(can, who) {
            Ok(it) => it,
            Err(stuck) => return Ok(Err(stuck)),
        };
        if let Some(stuck) = scripts.stuck(can, &compiled) {
            return Ok(Err(stuck));
        }
        let all_saved = saved(&typed);
        let mut in_source = List::default();
        add_saved(&mut in_source, &typed, &all_saved);
        // One file still saves under the older name, and another one would take the value away from there.
        let own: BTreeMap<String, usize> = all_saved
            .iter()
            .filter_map(|it| {
                let name = saved_names(&typed, it.id).into_iter().next()?;
                Some((name, typed.decls[it.id].file))
            })
            .collect();
        let mut twice = vec![];
        for it in &all_saved {
            for name in saved_names(&typed, it.id).into_iter().skip(1) {
                if own.contains_key(&name) {
                    let file = typed.decls[it.id].file;
                    let why = format!("it takes over `{name}`, which an older file still saves");
                    twice.push((Some(file), why));
                }
            }
        }
        if !twice.is_empty() {
            return Ok(Err(Stuck {
                why: String::new(),
                parts: twice,
            }));
        }
        let there = in_source.saved.into_keys().chain(all_sources(&typed));
        let there = there.collect();
        let made = std::mem::take(&mut compiled.made);
        Ok(Ok((made, scripts.lines.take(), there)))
    }

    /// The files of the release that the builds with this list run now.
    fn before(&self, can: &List) -> Result<Before, String> {
        let short_name = can.short_name();
        let same = self.kept.builds.iter();
        let same = same.filter(|it| it.app.list.short_name() == short_name);
        let build: &Build = same
            .max_by_key(|it| it.number)
            .ok_or("no such build is in `release/builds`")?;
        let mut list = runs(build, &self.kept.sent, &self.kept.history);
        if list.to_app {
            list = &build.app.list;
        }
        let path = self.kept.lines_of(list);
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("{} has the older files: {error}", path.display()))?;
        let lines = Lines::decode(&bytes)
            .ok_or_else(|| format!("{} isn't what `drip release` wrote", path.display()))?;
        let all = lines.files().iter();
        let all = all.map(|(path, text)| (plain(Path::new(path)), text));
        // A release from another folder has other paths. Both begin with the same file.
        let mut all = all.filter(|it| it.0.extension().is_some_and(|it| it == "drip"));
        let main = self.below(&self.app.files[0].path);
        let first = all.next().ok_or("the older release has no files")?;
        if !first.0.ends_with(&main) {
            return Err(format!(
                "the older release begins with `{}`, and this one with `{}`",
                first.0.display(),
                main.display()
            ));
        }
        let root: PathBuf = {
            let more = first.0.components().count() - main.components().count();
            first.0.components().take(more).collect()
        };
        let files = std::iter::once(first)
            .chain(all)
            .filter_map(|(path, text)| {
                let path = path.strip_prefix(&root).ok()?.to_path_buf();
                let name = path.file_stem()?.to_string_lossy().into_owned();
                let text = text.clone();
                Some((name, Older { path, text }))
            });
        Ok(Before {
            release: list.number,
            files: files.collect(),
            modules: list.files.iter().map(|it| it.name).collect(),
        })
    }

    /// This path below the folder of the app.
    fn below(&self, path: &str) -> PathBuf {
        let path = plain(Path::new(path));
        let folder = plain(&self.app.folder);
        path.strip_prefix(folder)
            .map_or(path.clone(), Path::to_path_buf)
    }

    /// The older texts in place of the new ones, and the files that aren't there any more.
    fn open(&self, before: &Before, back: &BTreeMap<String, String>) -> Open {
        let mut open = Open::new();
        for (name, old) in &before.files {
            let used = self.app.files.iter().find(|it| it.name == *name);
            if used.is_some() && !back.contains_key(name) {
                continue;
            }
            // It keeps its place when it's still there, because two files can't have the same name.
            let path = self.app.index.find(name).map(|it| it.0.to_path_buf());
            let path = path.unwrap_or_else(|| self.app.folder.join(&old.path));
            open.insert(path, old.text.clone());
            if let Some(used) = used {
                open.insert(PathBuf::from(&used.path), old.text.clone());
            }
        }
        open
    }
}

impl Before {
    /// Takes back the files that don't fit, or for one that can't go back those that it uses, or that use it. Says whether there was one.
    fn take_back(
        &self,
        app: &App,
        parts: &[(Option<usize>, String)],
        back: &mut BTreeMap<String, String>,
    ) -> bool {
        let names: BTreeSet<&str> = app.files.iter().map(|it| &*it.name).collect();
        let all_uses: BTreeMap<&str, Vec<String>> = app
            .files
            .iter()
            .map(|it| {
                let mut uses = app::uses(&it.text);
                uses.retain(|it| names.contains(&**it));
                (&*it.name, uses)
            })
            .collect();
        let is_new = |name: &str| !self.files.contains_key(name);
        let changed = |name: &str| {
            let text = app.files.iter().find(|it| it.name == name);
            let old = self.files.get(name);
            old.is_some_and(|old| text.is_some_and(|it| it.text != old.text))
        };
        let mut found: Vec<(String, String)> = vec![];
        for (file, why) in parts {
            let Some(file) = file.and_then(|at| app.files.get(at)) else {
                continue;
            };
            if changed(&file.name) {
                found.push((file.name.clone(), why.clone()));
                continue;
            }
            let up = is_new(&file.name);
            // Step by step away from it, until there are some that can go back.
            let mut seen = BTreeSet::from([file.name.as_str()]);
            let mut step = vec![file.name.as_str()];
            while !step.is_empty() {
                let mut next: Vec<&str> = vec![];
                for (name, uses) in &all_uses {
                    if up && uses.iter().any(|it| step.contains(&&**it)) {
                        next.push(name);
                    } else if !up && step.contains(name) {
                        next.extend(uses.iter().map(String::as_str));
                    }
                }
                next.retain(|it| seen.insert(it));
                let can: Vec<&&str> = next.iter().filter(|it| changed(it)).collect();
                if !can.is_empty() {
                    let why = if up {
                        format!("it uses `{}`: {why}", file.name)
                    } else {
                        format!("`{}` uses it and stays as it was: {why}", file.name)
                    };
                    found.extend(can.iter().map(|it| (it.to_string(), why.clone())));
                    break;
                }
                // What is new can only be left out by a file that is there in both.
                next.retain(|it| !up || is_new(it));
                step = next;
            }
        }
        let mut more = false;
        for (name, why) in found {
            if let std::collections::btree_map::Entry::Vacant(entry) = back.entry(name) {
                entry.insert(why);
                more = true;
            }
        }
        more
    }
}

/// Without a `.` at the start or between.
fn plain(path: &Path) -> PathBuf {
    let parts = path.components();
    parts.filter(|it| *it != Component::CurDir).collect()
}

/// Why nothing can be taken back.
fn alone(stuck: &Stuck) -> String {
    let why = stuck.parts.first();
    let why = why.map_or("nothing says which file doesn't fit", |it| &it.1);
    why.to_string()
}

/// What the tests of the app say about a mix.
#[derive(Default)]
pub(crate) struct Tried {
    who: String,
    passed: usize,
    pub(crate) failed: Vec<String>,
    /// Files with tests that don't fit the older files.
    not: Vec<String>,
}

impl Mix {
    /// Runs all tests of the app with these files.
    pub(crate) fn try_tests(&self) -> Tried {
        let mut tried = Tried {
            who: self.who.clone(),
            ..Tried::default()
        };
        let paths = self.index.files.values();
        let with_tests = |path: &&PathBuf| {
            let text = self.open.get(*path).cloned();
            let text = text.or_else(|| std::fs::read_to_string(path).ok());
            text.is_some_and(|it| app::has_tests(&it))
        };
        let files = paths.filter(with_tests).map(|it| it.display().to_string());
        let files: Vec<String> = files.collect();
        if files.is_empty() || tried.add(&files, &self.open) {
            return tried;
        }
        // One of them doesn't fit. The others still can.
        for file in files {
            if !tried.add(std::slice::from_ref(&file), &self.open) {
                tried.not.push(file);
            }
        }
        tried
    }
}

impl Tried {
    /// Runs the tests of these files, or none of them when one can't be built.
    fn add(&mut self, files: &[String], open: &Open) -> bool {
        let paths: Vec<&String> = files.iter().collect();
        let (apps, problems) = app::load_with(&paths, open);
        let Some(app) = apps.first().filter(|_| problems.is_empty()) else {
            return false;
        };
        let Some(Quiet { passed, failed }) = quiet_tests(app) else {
            return false;
        };
        self.passed += passed;
        self.failed.extend(failed);
        true
    }
}

impl fmt::Display for Tried {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Tried {
            who,
            passed,
            failed,
            not,
        } = self;
        if passed + failed.len() == 0 {
            writeln!(f, "No test ran with the files for {who}")?;
        } else {
            write!(
                f,
                "The tests with the files for {who}: {passed} passed, {} failed",
                failed.len()
            )?;
            writeln!(f)?;
        }
        for name in failed {
            writeln!(f, "  failed: {name}")?;
        }
        for file in not {
            writeln!(f, "  not tried, because it needs the new files: {file}")?;
        }
        Ok(())
    }
}
