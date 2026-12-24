//! Finds the files of an app: the ones that were given, and the ones they use.

use drip_compiler::{
    Error, IN_TEXTS, Source, Texts, Written, ignored, read, translate, tree::ItemKind, typed,
};
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct File {
    /// As it's shown, beginning like the path that was given.
    pub path: String,
    pub name: String,
    pub text: String,
    pub plugin: bool,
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

    /// The app with its types when nothing is wrong, and what is.
    pub fn typed(&self) -> (Option<typed::App>, Vec<Error>) {
        let checked = drip_compiler::check_and_make(&self.sources(), &crate::maker::run);
        let _ = self.made.set(checked.made);
        (checked.app, checked.errors)
    }

    /// The same with its translations.
    pub fn check(&self) -> (Option<typed::App>, Vec<Error>) {
        let (app, mut all) = self.typed();
        let Some(mut app) = app else {
            return (None, all);
        };
        let texts: Vec<Texts> = self
            .texts
            .iter()
            .map(|file| Texts {
                language: &file.name,
                text: &file.text,
            })
            .collect();
        let errors = translate(&mut app, &texts);
        let good = errors.is_empty();
        all.extend(errors);
        (good.then_some(app), all)
    }

    /// What the plugins warn about, when nothing is wrong.
    pub fn warnings(&self, app: &typed::App) -> Vec<Error> {
        let made = self.made.get().map_or(&[][..], |all| all);
        let run = &crate::maker::run;
        drip_compiler::warnings(app, &self.sources(), made, &self.ignored, run)
    }

    /// `app.drip` counts also when no file uses it. It isn't checked then.
    fn add_ignored(&mut self, folder: &Path) {
        let own = self.files.iter().filter(|it| !it.plugin);
        self.ignored = own.flat_map(|it| ignored(&it.text)).collect();
        if !self.files.iter().any(|it| it.name == "app")
            && let Ok(text) = std::fs::read_to_string(folder.join("app.drip"))
        {
            self.ignored.extend(ignored(&text));
        }
    }

    fn add_texts(&mut self, folder: &Path) -> Result<(), String> {
        let Ok(files) = std::fs::read_dir(folder.join("texts")) else {
            return Ok(());
        };
        let paths = files.filter_map(|entry| Some(entry.ok()?.path()));
        let mut paths: Vec<PathBuf> = paths
            .filter(|path| path.extension().is_some_and(|it| it == "txt"))
            .collect();
        paths.sort();
        for path in paths {
            self.texts.push(file(&path, false)?);
        }
        Ok(())
    }

    fn add(&mut self, path: &Path, plugin: bool) -> Result<(), String> {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if self.files.iter().any(|file| file.name == name) {
            return Ok(());
        }
        self.files.push(file(path, plugin)?);
        Ok(())
    }

    /// Adds the plugins that do the work of an effect, which no file has to use, and `app.drip`, which picks between them.
    fn add_doers(&mut self, folder: &Path) -> Result<(), String> {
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
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let items = read(&text).file.items;
            if items
                .iter()
                .any(|item| matches!(item.kind, ItemKind::Answer { test: false, .. }))
            {
                self.add(&path, true)?;
                let picks = folder.join("app.drip");
                if picks.is_file() {
                    self.add(&picks, false)?;
                }
            }
        }
        Ok(())
    }

    /// Adds every file that is used. One that isn't there is a mistake of the file that uses it, which the check finds.
    fn add_used(&mut self, folder: &Path) -> Result<(), String> {
        let mut at = 0;
        while at < self.files.len() {
            for item in read(&self.files[at].text).file.items {
                let name = match item.kind {
                    ItemKind::Use(name) => name,
                    ItemKind::UseMade(it) => it.file,
                    _ => continue,
                };
                let file = format!("{}.drip", name.text);
                let beside = folder.join(&file);
                let plugins = folder.join("plugins");
                let plugin = plugin_file(plugins.join(&name.text));
                let plugin = Some(plugin).filter(|path| path.is_file());
                let plugin = plugin.unwrap_or(plugins.join(&file));
                if beside.is_file() {
                    self.add(&beside, false)?;
                } else if plugin.is_file() {
                    self.add(&plugin, true)?;
                }
            }
            at += 1;
        }
        Ok(())
    }
}

fn file(path: &Path, plugin: bool) -> Result<File, String> {
    let name = path.file_stem().unwrap_or_default();
    let shown = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|error| format!("{shown}: {error}"))?;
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

/// One app for each folder, and what couldn't be read.
pub fn load(paths: &[&String]) -> (Vec<App>, Vec<String>) {
    let (mut apps, mut problems) = (BTreeMap::<PathBuf, App>::new(), vec![]);
    for path in paths {
        let path = Path::new(path.as_str());
        let folder = path.parent().unwrap_or(Path::new(""));
        let alone = path.file_stem().is_some_and(|name| folder.ends_with(name));
        let above = folder
            .parent()
            .filter(|it| alone && it.ends_with("plugins"));
        let folder = above.unwrap_or(folder);
        let plugin = folder.ends_with("plugins");
        let home = if plugin {
            folder.parent().unwrap_or(Path::new(""))
        } else {
            folder
        };
        let app = apps.entry(home.to_path_buf()).or_default();
        problems.extend(app.add(path, plugin).err());
    }
    for (folder, app) in &mut apps {
        app.given = app.files.len();
        problems.extend(app.add_doers(folder).err());
        problems.extend(app.add_used(folder).err());
        problems.extend(app.add_texts(folder).err());
        app.add_ignored(folder);
    }
    let apps = apps.into_values().filter(|app| !app.files.is_empty());
    (apps.collect(), problems)
}
