//! Finds the files of an app: the ones that were given, and the ones they use.

use drip_compiler::{
    Checked, Error, IN_TEXTS, Source, Texts, Written, brings_effect, cannot_run, check_and_make,
    environment::{self, DotEnv, DotEnvError, Entry, Inputs, Mode},
    ignored, read_once, targets, translate,
    tree::{self, ItemKind},
    typed,
};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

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
    open.contains_key(path) || path.is_file()
}

/// Files of one folder belong to one app, and the plugins are in its folder `plugins`.
#[derive(Default)]
pub struct App {
    pub folder: PathBuf,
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
    pub made: OnceCell<Vec<Written>>,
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
        (checked.app, checked.errors)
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
        let Some(mut app) = checked.app else {
            return (None, all);
        };
        let errors = translate(&mut app, &self.languages());
        let good = errors.is_empty();
        all.extend(errors);
        (good.then_some(app), all)
    }

    /// What else there is to say when nothing is wrong: what can't run yet, and what plugins warn about.
    pub fn more(&self, app: &typed::App) -> Vec<Error> {
        let mut all = cannot_run(app, self.given);
        all.extend(self.warnings(app));
        all
    }

    /// What the plugins warn about, when nothing is wrong.
    pub fn warnings(&self, app: &typed::App) -> Vec<Error> {
        let made = self.made.get().map_or(&[][..], |all| all);
        let run = &crate::maker::run;
        drip_compiler::warnings(app, &self.sources(), made, &self.ignored, run)
    }

    /// `app.drip` counts also when no file uses it. It isn't checked then.
    fn add_settings(&mut self, folder: &Path, open: &Open) {
        let own = self.files.iter().filter(|it| !it.plugin);
        self.ignored = own.clone().flat_map(|it| ignored(&it.text)).collect();
        self.targets = own.flat_map(|it| targets(&it.text)).collect();
        if !self.files.iter().any(|it| it.name == "app")
            && let Ok(text) = text_of(&folder.join("app.drip"), open)
        {
            self.ignored.extend(ignored(&text));
            self.targets.extend(targets(&text));
        }
    }

    fn add_texts(&mut self, folder: &Path, open: &Open) -> Result<(), String> {
        let Ok(files) = std::fs::read_dir(folder.join("texts")) else {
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
    fn add_reached(&mut self, folder: &Path, open: &Open) -> Result<(), String> {
        let app = folder.join("app.drip");
        if !self.files.iter().all(|file| file.plugin)
            && let Ok(text) = text_of(&app, open)
            && read_once(&text).file.items.iter().any(|i| {
                matches!(
                    i.kind,
                    ItemKind::Limit(..)
                        | ItemKind::Settings(..)
                        | ItemKind::Env { .. }
                        | ItemKind::TestEnv(..)
                )
            })
        {
            self.add(&app, false, open)?;
        }
        self.add_used(folder, open)?;
        let doers = doers(folder, open);
        let app = folder.join("app.drip");
        let picks_of_app = text_of(&app, open).map_or(vec![], |text| answers(&text));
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
                .filter_map(|(_, plugin)| plugin_at(folder, plugin, open))
                .collect();
            let picked = |effect: &String| picks.iter().any(|it| it.0 == *effect);
            let does = |effect: &String| known(effect) && !picked(effect);
            let others = doers.iter().filter(|(_, all)| all.iter().any(does));
            found.extend(others.map(|it| it.0.clone()));
            for path in &found {
                self.add(path, true, open)?;
            }
            // It picks between them.
            if (!found.is_empty() || !picks.is_empty()) && is_there(&app, open) {
                self.add(&app, false, open)?;
            }
            self.add_used(folder, open)?;
            if self.files.len() == before {
                return Ok(());
            }
        }
    }

    /// Adds every file that is used. One that isn't there is a mistake of the file that uses it, which the check finds.
    fn add_used(&mut self, folder: &Path, open: &Open) -> Result<(), String> {
        let mut at = 0;
        while at < self.files.len() {
            let read = read_once(&self.files[at].text);
            for item in &read.file.items {
                let name = match &item.kind {
                    ItemKind::Use(name) => name,
                    ItemKind::UseMade(it) => &it.file,
                    _ => continue,
                };
                let beside = folder.join(format!("{}.drip", name.text));
                if is_there(&beside, open) {
                    self.add(&beside, false, open)?;
                } else if let Some(plugin) = plugin_at(folder, &name.text, open) {
                    self.add(&plugin, true, open)?;
                }
            }
            at += 1;
        }
        Ok(())
    }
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

/// A plugin is one file, or a folder with a file of its name and its native half.
fn plugin_file(path: PathBuf) -> PathBuf {
    match path.file_name() {
        Some(name) if path.is_dir() => {
            let file = format!("{}.drip", name.to_string_lossy());
            path.join(file)
        }
        _ => path,
    }
}

/// The plugin with this name, in a folder of its own or not.
fn plugin_at(folder: &Path, name: &str, open: &Open) -> Option<PathBuf> {
    let plugins = folder.join("plugins");
    let all = [
        plugin_file(plugins.join(name)),
        plugins.join(format!("{name}.drip")),
    ];
    all.into_iter().find(|path| is_there(path, open))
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
fn doers(folder: &Path, open: &Open) -> Vec<(PathBuf, Vec<String>)> {
    let Ok(plugins) = std::fs::read_dir(folder.join("plugins")) else {
        return vec![];
    };
    let paths = plugins.filter_map(|entry| Some(plugin_file(entry.ok()?.path())));
    let mut paths: Vec<PathBuf> = paths
        .filter(|path| path.extension().is_some_and(|it| it == "drip"))
        .collect();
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

/// The folder of the app that a file belongs to, and whether the file is one of its plugins.
pub fn home_of(path: &Path) -> (PathBuf, bool) {
    let folder = path.parent().unwrap_or(Path::new(""));
    let alone = path.file_stem().is_some_and(|name| folder.ends_with(name));
    let above = folder
        .parent()
        .filter(|it| alone && it.ends_with("plugins"));
    let folder = above.unwrap_or(folder);
    let plugin = folder.ends_with("plugins");
    let home = folder.parent().filter(|_| plugin).unwrap_or(folder);
    (home.to_path_buf(), plugin)
}

/// One app for each folder, and what couldn't be read.
pub fn load(paths: &[&String]) -> (Vec<App>, Vec<String>) {
    let paths = paths.iter().map(|path| PathBuf::from(path.as_str()));
    load_open(&paths.collect::<Vec<_>>(), &Open::new())
}

/// The same with what is open in an editor.
pub fn load_open(paths: &[PathBuf], open: &Open) -> (Vec<App>, Vec<String>) {
    let (mut apps, mut problems) = (BTreeMap::<PathBuf, App>::new(), vec![]);
    for path in paths {
        let (home, plugin) = home_of(path);
        let app = apps.entry(home).or_default();
        problems.extend(app.add(path, plugin, open).err());
    }
    for (folder, app) in &mut apps {
        app.folder = folder.clone();
        app.given = app.files.len();
        problems.extend(app.add_reached(folder, open).err());
        problems.extend(app.add_texts(folder, open).err());
        app.add_settings(folder, open);
    }
    let apps = apps.into_values().filter(|app| !app.files.is_empty());
    (apps.collect(), problems)
}
