//! Finds the files of an app: the ones that were given, and the ones they use.

mod index;

use drip_compiler::{
    Checked, Edit, Error, IN_TEXTS, Source, Texts, Written, brings_effect, cannot_run,
    check_and_make,
    environment::{self, DotEnv, DotEnvError, Entry, Inputs, Mode},
    ignored, read_once, targets, translate,
    tree::{self, ItemKind},
    typed,
};
pub use index::{Index, Problem, Request, home_of};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub struct File {
    /// As it's shown, beginning like the path that was given.
    pub path: String,
    pub name: String,
    pub text: String,
    pub plugin: bool,
}

/// What an editor has open, which counts instead of what is on the disk.
pub type Open = HashMap<PathBuf, String>;

fn text_of(path: &Path, open: &Open) -> io::Result<String> {
    match open.get(path) {
        Some(text) => Ok(text.clone()),
        None => std::fs::read_to_string(path),
    }
}

fn is_there(path: &Path, open: &Open) -> bool {
    open.contains_key(path) || path.symlink_metadata().is_ok_and(|m| m.is_file())
}

/// File names are module names. Paths belong only to the developer.
#[derive(Default)]
pub struct App {
    pub folder: PathBuf,
    pub index: Index,
    pub files: Vec<File>,
    /// So many of them, at the start, were asked for. The others are only used by those.
    pub given: usize,
    /// The files `texts/hi.txt`, sorted by their names.
    pub texts: Vec<File>,
    /// The warnings that a file of the app or `app.drip` turns off.
    pub ignored: Vec<String>,
    /// What a file of the app or `app.drip` lists after `targets`.
    pub targets: Vec<String>,
    /// What the check had made for types, which counts as files after the others.
    pub made: OnceLock<Vec<Written>>,
}

impl App {
    pub fn sources(&self) -> Vec<Source<'_>> {
        self.files
            .iter()
            .map(|file| Source {
                name: &file.name,
                text: &file.text,
                plugin: file.plugin,
            })
            .collect()
    }

    /// Paths and texts, to show errors with.
    pub fn shown(&self) -> Vec<(&str, &str)> {
        let files = self.files.iter().map(|file| (&*file.path, &*file.text));
        let made = self.made.get().into_iter().flatten();
        files.chain(made.map(|it| (&*it.name, &*it.text))).collect()
    }

    /// The same for this error. A mistake of a translator counts the files of the texts after the sources.
    pub fn shown_for(&self, error: &Error) -> Vec<(&str, &str)> {
        let mut all = self.shown();
        if error.code == IN_TEXTS {
            all.extend(self.texts.iter().map(|file| (&*file.path, &*file.text)));
        }
        all
    }

    pub fn languages(&self) -> Vec<Texts<'_>> {
        let all = self.texts.iter().map(|file| Texts {
            language: &file.name,
            text: &file.text,
        });
        all.collect()
    }

    /// Environment inputs for this app: process env + `.env` in Build mode, isolated in Test mode.
    pub fn env_inputs(&self, mode: Mode, deny_missing: bool) -> Inputs {
        if mode == Mode::Test {
            return Inputs {
                mode,
                deny_missing,
                ..Inputs::default()
            };
        }
        let process = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok())))
            .collect();
        let dotenv = match std::fs::read(self.folder.join(".env")) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => Some(DotEnv::Text(text)),
                Err(_) => Some(DotEnv::InvalidUtf8),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => Some(DotEnv::Unreadable(e.to_string())),
        };
        Inputs {
            mode,
            process,
            dotenv,
            deny_missing,
        }
    }

    /// Declared environment entries and any `.env` parse errors, without printing values.
    pub fn env_entries(
        &self,
        mode: Mode,
        deny_missing: bool,
    ) -> (Vec<Entry>, Vec<DotEnvError>, Vec<Error>) {
        environment::inspect(&self.sources(), &self.env_inputs(mode, deny_missing))
    }

    /// The app with its types when nothing is wrong, and what is.
    pub fn typed(&self) -> (Option<typed::App>, Vec<Error>) {
        let checked = environment::with_inputs(self.env_inputs(Mode::Build, false), || {
            check_and_make(&self.sources(), &crate::maker::run)
        });
        let _ = self.made.set(checked.made);
        let mut errors = checked.errors;
        self.suggest(&mut errors);
        (checked.app, errors)
    }

    /// The same with its translations.
    pub fn check(&self) -> (Option<typed::App>, Vec<Error>) {
        self.check_with(Mode::Build, false)
    }

    /// Checks with explicit environment mode and optional `W09` promotion.
    pub fn check_with(&self, mode: Mode, deny_missing: bool) -> (Option<typed::App>, Vec<Error>) {
        let checked = environment::with_inputs(self.env_inputs(mode, deny_missing), || {
            check_and_make(&self.sources(), &crate::maker::run)
        });
        self.translated(checked)
    }

    pub fn translated(&self, checked: Checked) -> (Option<typed::App>, Vec<Error>) {
        let _ = self.made.set(checked.made);
        let mut all = checked.errors;
        self.suggest(&mut all);
        let Some(mut app) = checked.app else {
            return (None, all);
        };
        let errors = translate(&mut app, &self.languages());
        let good = errors.is_empty();
        all.extend(errors);
        (good.then_some(app), all)
    }

    // An unused file isn't a compiler input. Offer its name without checking its contents.
    fn close(&self, file: usize, name: &str) -> Option<&str> {
        let own = &self.files.get(file)?.name;
        let names = self.index.files.keys().chain(self.index.plugins.keys());
        drip_compiler::closest(name, names.filter(|it| *it != own).map(String::as_str))
    }

    fn suggest(&self, errors: &mut [Error]) {
        for error in errors.iter_mut().filter(|e| e.code == "E002") {
            let Some(file) = self.files.get(error.file) else {
                continue;
            };
            let read = read_once(&file.text);
            let mut names = read.file.items.iter().filter_map(used);
            let Some(name) = names.find(|n| n.span == error.span) else {
                continue;
            };
            if let Some(close) = self.close(error.file, &name.text)
                && let Some((path, _)) = self.index.find(close)
            {
                error.fix = Some(format!("write `use {close}` for `{}`", path.display()));
                error.edits.push(Edit {
                    file: error.file,
                    span: name.span,
                    text: close.into(),
                });
            }
        }
    }

    /// A corrected use may reach more files. Let the normal fixes see those too.
    pub fn fixed(&mut self, open: &Open) -> Result<Vec<String>, String> {
        let mut originals = vec![];
        let mut at = 0;
        while at < self.files.len() {
            let before = originals.len();
            while at < self.files.len() {
                let file = &self.files[at];
                if !file.plugin {
                    let read = read_once(&file.text);
                    let names = read.file.items.iter().rev().filter_map(used);
                    let mut new = None;
                    for name in names {
                        if self.index.find(&name.text).is_none()
                            && let Some(close) = self.close(at, &name.text)
                        {
                            let text = new.get_or_insert_with(|| file.text.clone());
                            text.replace_range(name.span.start..name.span.end, close);
                        }
                    }
                    if let Some(new) = new {
                        originals.push((at, std::mem::replace(&mut self.files[at].text, new)));
                    }
                }
                at += 1;
            }
            if originals.len() != before {
                self.add_reached(open)?;
            }
        }
        let texts = environment::with_inputs(self.env_inputs(Mode::Build, false), || {
            drip_compiler::fix(&self.sources(), &self.ignored, &crate::maker::run)
        });
        for (file, text) in originals {
            self.files[file].text = text;
        }
        Ok(texts)
    }

    /// What else there is to say when nothing is wrong: what can't run yet, missing bundled files, and what plugins warn about.
    pub fn more(&self, app: &typed::App) -> Vec<Error> {
        let mut all = cannot_run(app, self.given);
        all.extend(self.missing_assets(app));
        all.extend(crate::needs::unsaid(self, app));
        all.extend(self.warnings(app));
        all
    }

    /// Named fonts, pictures and icons that do not exist in the app's folder, plus `release/air_assets` checks.
    fn missing_assets(&self, app: &typed::App) -> Vec<Error> {
        let mut out = vec![];
        for used in drip_compiler::named_assets(app) {
            let Some(raw) = used.name else { continue };
            let rel = used.kind.path(&raw);
            let exists =
                crate::assets::is_valid_name(&raw) && crate::assets::has(&self.folder, &rel);
            if !exists {
                out.push(Error {
                    code: "E002".into(),
                    file: used.place.file,
                    span: used.place.span,
                    message: format!("There is no `{rel}` in the app's folder"),
                    fix: Some(crate::assets::fix(&self.folder, &rel)),
                    ..Error::default()
                });
            }
        }
        match crate::assets::read_air_config(&self.folder) {
            Ok(config) if !config.paths.is_empty() => {
                if let Err(problems) = crate::assets::read_air_files(&self.folder, &config) {
                    for message in problems {
                        out.push(Error {
                            code: "E002".into(),
                            message,
                            ..Error::default()
                        });
                    }
                }
                for used in drip_compiler::non_image_pictures(app) {
                    if config.paths.contains(&used.path) {
                        out.push(Error {
                            code: "E002".into(),
                            file: used.place.file,
                            span: used.place.span,
                            message: format!(
                                "`{}` is in `release/air_assets`, so {} can't read it; only `image` on a screen loads pictures over the air",
                                used.path, used.where_used
                            ),
                            fix: Some(format!(
                                "take `{}` out of `release/air_assets` so it stays in the app",
                                used.path
                            )),
                            ..Error::default()
                        });
                    }
                }
            }
            Ok(_) => {}
            Err(problems) => {
                for message in problems {
                    out.push(Error {
                        code: "E002".into(),
                        message,
                        ..Error::default()
                    });
                }
            }
        }
        out
    }

    /// What the plugins warn about, when nothing is wrong.
    pub fn warnings(&self, app: &typed::App) -> Vec<Error> {
        let made = self.made.get().map_or(&[][..], |all| all);
        let run = &crate::maker::run;
        drip_compiler::warnings(app, &self.sources(), made, &self.ignored, run)
    }

    /// `app.drip` counts also when no file uses it. It isn't checked then.
    fn add_settings(&mut self, open: &Open) {
        let own = self.files.iter().filter(|it| !it.plugin);
        self.ignored = own.clone().flat_map(|it| ignored(&it.text)).collect();
        self.targets = own.flat_map(|it| targets(&it.text)).collect();
        if !self.files.iter().any(|it| it.name == "app")
            && let Some(path) = self.index.files.get("app")
            && let Ok(text) = text_of(path, open)
        {
            self.ignored.extend(ignored(&text));
            self.targets.extend(targets(&text));
        }
    }

    fn add_texts(&mut self, open: &Open) -> Result<(), String> {
        let Ok(files) = std::fs::read_dir(self.folder.join("texts")) else {
            return Ok(());
        };
        let paths = files.filter_map(|entry| Some(entry.ok()?.path()));
        let mut paths: Vec<PathBuf> = paths
            .filter(|path| path.extension().is_some_and(|it| it == "txt"))
            .collect();
        paths.sort();
        for path in paths {
            self.texts.push(file(&path, false, open)?);
        }
        Ok(())
    }

    fn add(&mut self, path: &Path, plugin: bool, open: &Open) -> Result<(), String> {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if self.files.iter().any(|file| file.name == name) {
            return Ok(());
        }
        self.files.push(file(path, plugin, open)?);
        Ok(())
    }

    /// Adds what the files use, and the plugins that do the work of the effects in there, which nobody has to name. A plugin that only lies in
    /// the folder stays out: what it does by itself, its code for the phone and its permissions belong to apps that use it.
    fn add_reached(&mut self, open: &Open) -> Result<(), String> {
        let app = self.folder.join("app.drip");
        let settings = self
            .index
            .files
            .get("app")
            .and_then(|path| text_of(path, open).ok());
        if !self.files.iter().all(|file| file.plugin)
            && let Some(text) = &settings
            && read_once(text).file.items.iter().any(|i| {
                matches!(
                    i.kind,
                    ItemKind::Limit(..)
                        | ItemKind::SourcePlace(..)
                        | ItemKind::Settings(..)
                        | ItemKind::Env { .. }
                        | ItemKind::TestEnv(..)
                )
            })
        {
            self.add(&app, false, open)?;
            // A part of the app, such as a file with tests, doesn't use every plugin that the settings are for.
            let begins = |file: &File| {
                let items = &read_once(&file.text).file.items;
                items
                    .iter()
                    .any(|it| matches!(&it.kind, ItemKind::Fn(it) if it.name.text == "main"))
            };
            if !self.files.iter().any(begins) {
                for item in &read_once(text).file.items {
                    if let ItemKind::Settings(Some(plugin), _) = &item.kind
                        && let Some(path) = self.index.plugins.get(&plugin.text).cloned()
                    {
                        self.add(&path, true, open)?;
                    }
                }
            }
        }
        let mut at = 0;
        self.add_used(&mut at, open)?;
        if self.index.plugins.is_empty() && settings.is_none() {
            return Ok(());
        }
        let doers = doers(&self.index, open);
        let picks_of_app = settings.as_deref().map_or_else(Vec::new, answers);
        // One of them can use an effect that another one does.
        loop {
            let before = self.files.len();
            let effects = self.files.iter().flat_map(|it| effects(&it.text));
            let effects: HashSet<String> = effects.collect();
            let known = |name: &String| effects.contains(name) || brings_effect(name);
            let own = self.files.iter().flat_map(|it| answers(&it.text));
            let picks = own.chain(picks_of_app.iter().cloned());
            let picks = picks.filter_map(|(effect, with)| Some((effect, with?)));
            let picks: Vec<(String, String)> = picks.filter(|it| known(&it.0)).collect();
            let mut found: Vec<PathBuf> = picks
                .iter()
                .filter_map(|(_, plugin)| self.index.plugins.get(plugin).cloned())
                .collect();
            let picked = |effect: &String| picks.iter().any(|it| it.0 == *effect);
            let does = |effect: &String| known(effect) && !picked(effect);
            let others = doers.iter().filter(|(_, all)| all.iter().any(does));
            found.extend(others.map(|it| it.0.clone()));
            for path in &found {
                self.add(path, true, open)?;
            }
            // It picks between them.
            if (!found.is_empty() || !picks.is_empty()) && settings.is_some() {
                self.add(&app, false, open)?;
            }
            self.add_used(&mut at, open)?;
            if self.files.len() == before {
                return Ok(());
            }
        }
    }

    /// Adds every file that is used. One that isn't there is a mistake of the file that uses it, which the check finds.
    fn add_used(&mut self, at: &mut usize, open: &Open) -> Result<(), String> {
        while *at < self.files.len() {
            let read = read_once(&self.files[*at].text);
            for item in &read.file.items {
                if let Some(name) = used(item)
                    && let Some((path, plugin)) = self.index.find(&name.text)
                {
                    let path = path.to_owned();
                    self.add(&path, plugin, open)?;
                }
            }
            *at += 1;
        }
        Ok(())
    }

    fn finish(&mut self, open: &Open) -> Result<(), String> {
        self.given = self.files.len();
        self.add_reached(open)?;
        self.add_texts(open)?;
        self.add_settings(open);
        Ok(())
    }
}

fn used(item: &tree::Item) -> Option<&tree::Name> {
    match &item.kind {
        ItemKind::Use(name) => Some(name),
        ItemKind::UseMade(it) => Some(&it.file),
        _ => None,
    }
}

/// The names of the files that this one uses.
pub fn uses(text: &str) -> Vec<String> {
    let read = read_once(text);
    let names = read.file.items.iter().filter_map(used);
    names.map(|it| it.text.clone()).collect()
}

/// Whether there is a test in it.
pub fn has_tests(text: &str) -> bool {
    let read = read_once(text);
    let mut items = read.file.items.iter();
    items.any(|it| matches!(it.kind, ItemKind::Test(_) | ItemKind::Always(_)))
}

fn file(path: &Path, plugin: bool, open: &Open) -> Result<File, String> {
    let name = path.file_stem().unwrap_or_default();
    let shown = path.display().to_string();
    let text = text_of(path, open).map_err(|error| format!("{shown}: {error}"))?;
    Ok(File {
        path: shown,
        name: name.to_string_lossy().into_owned(),
        text,
        plugin,
    })
}

/// The names of the effects that a file brings.
fn effects(text: &str) -> Vec<String> {
    let read = read_once(text);
    let names = read.file.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Effect(it) => Some(it.name.text.clone()),
        _ => None,
    });
    names.collect()
}

/// The effects that a file does or picks a plugin for, each with the name of that plugin.
fn answers(text: &str) -> Vec<(String, Option<String>)> {
    let read = read_once(text);
    let last = |path: &tree::Path| path.names.last().map(|it| it.text.clone());
    let items = read.file.items.iter();
    let all = items.filter_map(|item| match &item.kind {
        ItemKind::Answer {
            effect,
            with,
            test: false,
            ..
        } => Some((last(effect)?, with.as_ref().and_then(last))),
        _ => None,
    });
    all.collect()
}

/// The plugins of an app that do the work of another file's effects, in order, and which effects.
fn doers(index: &Index, open: &Open) -> Vec<(PathBuf, Vec<String>)> {
    let mut paths: Vec<_> = index.plugins.values().cloned().collect();
    paths.sort();
    let all = paths.into_iter().filter_map(|path| {
        let text = text_of(&path, open).ok()?;
        let own = effects(&text);
        let all = answers(&text).into_iter();
        let all = all.filter(|(effect, with)| with.is_none() && !own.contains(effect));
        Some((path, all.map(|it| it.0).collect()))
    });
    all.collect()
}

/// One index per app. Keep the order of the arguments, then follow uses in source order.
pub fn load(paths: &[&String]) -> (Vec<App>, Vec<String>) {
    load_with(paths, &Open::new())
}

/// The same with these texts instead of what is on the disk.
pub fn load_with(paths: &[&String], open: &Open) -> (Vec<App>, Vec<String>) {
    let (mut groups, mut problems) = (BTreeMap::<PathBuf, App>::new(), vec![]);
    for path in paths {
        let path = Path::new(path);
        let (home, plugin) = home_of(path, open);
        let app = groups.entry(home).or_default();
        problems.extend(app.add(path, plugin, open).err());
    }
    let mut apps = vec![];
    for (folder, mut app) in groups {
        if app.files.is_empty() {
            continue;
        }
        let request = if app.files.iter().all(|file| file.plugin) {
            Request::Plugins
        } else {
            Request::App
        };
        match Index::read(&folder, open, request) {
            Ok(index) => app.index = index,
            Err(problem) => {
                problems.push(problem.message);
                continue;
            }
        }
        app.folder = folder;
        problems.extend(app.finish(open).err());
        apps.push(app);
    }
    (apps, problems)
}

/// All app files, plus open plugins and whatever these files use.
pub fn load_open(home: &Path, open: &Open) -> Result<App, Problem> {
    let plugins = home.join("plugins");
    let plugin_only = open
        .keys()
        .filter(|p| p.starts_with(home))
        .all(|p| p.starts_with(&plugins));
    let request = if plugin_only {
        Request::Plugins
    } else {
        Request::App
    };
    let index = Index::read(home, open, request)?;
    let mut app = App {
        folder: home.to_owned(),
        ..App::default()
    };
    let own = index.files.values().map(|p| (p, false));
    let plugins = index
        .plugins
        .values()
        .filter(|p| open.contains_key(*p))
        .map(|p| (p, true));
    for (path, plugin) in own.chain(plugins) {
        let source = file(path, plugin, open).map_err(|message| Problem {
            paths: vec![path.clone()],
            message,
        })?;
        app.files.push(source);
    }
    app.index = index;
    app.finish(open).map_err(|message| Problem {
        paths: vec![home.to_owned()],
        message,
    })?;
    Ok(app)
}

/// Look up a bare name for `drip docs` just as a `use` here would.
pub fn named(name: &str) -> Result<Option<App>, String> {
    let open = Open::new();
    let folder = home_of(Path::new("main.drip"), &open).0;
    let index =
        Index::read(&folder, &open, Request::Docs(name)).map_err(|problem| problem.message)?;
    let Some((path, plugin)) = index.find(name) else {
        return Ok(None);
    };
    let mut app = App {
        folder,
        ..App::default()
    };
    app.add(path, plugin, &open)?;
    app.index = index;
    app.finish(&open)?;
    Ok(Some(app))
}

/// Every `.drip` file belonging to this folder (following app folder rules), sorted by path.
pub fn files_in(dir: &Path) -> Result<Vec<String>, String> {
    let open = Open::new();
    let canon_dir = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let probe_name = canon_dir
        .file_name()
        .and_then(|it| it.to_str())
        .filter(|it| !it.is_empty())
        .unwrap_or("_");
    let target = if dir == Path::new(".") {
        Path::new("")
    } else {
        dir
    };
    let (home, plugin) = home_of(&target.join(format!("{probe_name}.drip")), &open);
    let request = if plugin {
        Request::Plugins
    } else {
        Request::App
    };
    let index = Index::read(&home, &open, request).map_err(|problem| problem.message)?;
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let pool = if plugin { &index.plugins } else { &index.files };
    let mut found = Vec::new();
    for path in pool.values() {
        let Ok(canon) = std::fs::canonicalize(path) else {
            continue;
        };
        if canon.starts_with(&canon_dir) {
            let shown = cwd
                .as_deref()
                .and_then(|cwd| canon.strip_prefix(cwd).ok())
                .map_or_else(|| path.display().to_string(), |p| p.display().to_string());
            found.push(shown);
        }
    }
    found.sort();
    Ok(found)
}

/// The names that a `use` here could take, and whether each is a plugin.
pub fn names() -> Vec<(String, bool)> {
    let open = Open::new();
    let folder = home_of(Path::new("main.drip"), &open).0;
    let index = Index::read(&folder, &open, Request::App).unwrap_or_default();
    let files = index.files.into_keys().map(|it| (it, false));
    files
        .chain(index.plugins.into_keys().map(|it| (it, true)))
        .collect()
}
