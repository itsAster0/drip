//! Finds the files of an app: the ones that were given, and the ones they use.

use drip_compiler::{
    Checked, Error, IN_TEXTS, Source, Texts, Written, cannot_run, check_and_make, ignored,
    read_once, translate, tree::ItemKind, typed,
};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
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
    pub files: Vec<File>,
    /// So many of them, at the start, were asked for. The others are only used by those.
    pub given: usize,
    /// The files `texts/hi.txt`, sorted by their names.
    pub texts: Vec<File>,
    /// The warnings that a file of the app or `app.drip` turns off.
    pub ignored: Vec<String>,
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

    /// The app with its types when nothing is wrong, and what is.
    pub fn typed(&self) -> (Option<typed::App>, Vec<Error>) {
        let checked = check_and_make(&self.sources(), &crate::maker::run);
        let _ = self.made.set(checked.made);
        (checked.app, checked.errors)
    }

    /// The same with its translations.
    pub fn check(&self) -> (Option<typed::App>, Vec<Error>) {
        self.translated(check_and_make(&self.sources(), &crate::maker::run))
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
    fn add_ignored(&mut self, folder: &Path, open: &Open) {
        let own = self.files.iter().filter(|it| !it.plugin);
        self.ignored = own.flat_map(|it| ignored(&it.text)).collect();
        if !self.files.iter().any(|it| it.name == "app")
            && let Ok(text) = text_of(&folder.join("app.drip"), open)
        {
            self.ignored.extend(ignored(&text));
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

    /// Adds the plugins that do the work of an effect, which no file has to use, and `app.drip`, which picks between them.
    fn add_doers(&mut self, folder: &Path, open: &Open) -> Result<(), String> {
        let Ok(plugins) = std::fs::read_dir(folder.join("plugins")) else {
            return Ok(());
        };
        let paths = plugins.filter_map(|entry| Some(entry.ok()?.path()));
        let mut paths: Vec<PathBuf> = paths.collect();
        paths.sort();
        for path in paths {
            let path = plugin_file(path);
            if path.extension().is_none_or(|it| it != "drip") {
                continue;
            }
            let Ok(text) = text_of(&path, open) else {
                continue;
            };
            let read = read_once(&text);
            let mut items = read.file.items.iter();
            if items.any(|item| matches!(item.kind, ItemKind::Answer { test: false, .. })) {
                self.add(&path, true, open)?;
                let picks = folder.join("app.drip");
                if is_there(&picks, open) {
                    self.add(&picks, false, open)?;
                }
            }
        }
        Ok(())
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
                let file = format!("{}.drip", name.text);
                let beside = folder.join(&file);
                let plugins = folder.join("plugins");
                let plugin = plugin_file(plugins.join(&name.text));
                let plugin = Some(plugin).filter(|path| is_there(path, open));
                let plugin = plugin.unwrap_or(plugins.join(&file));
                if is_there(&beside, open) {
                    self.add(&beside, false, open)?;
                } else if is_there(&plugin, open) {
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
        app.given = app.files.len();
        problems.extend(app.add_doers(folder, open).err());
        problems.extend(app.add_used(folder, open).err());
        problems.extend(app.add_texts(folder, open).err());
        app.add_ignored(folder, open);
    }
    let apps = apps.into_values().filter(|app| !app.files.is_empty());
    (apps.collect(), problems)
}
