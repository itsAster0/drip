//! Finds the files of an app: the ones that were given, and the ones they use.

use drip_compiler::{Source, read, tree::ItemKind};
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
        self.files
            .iter()
            .map(|file| (file.path.as_str(), file.text.as_str()))
            .collect()
    }

    fn add(&mut self, path: &Path, plugin: bool) -> Result<(), String> {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if self.files.iter().any(|file| file.name == name) {
            return Ok(());
        }
        let path_shown = path.display().to_string();
        let text =
            std::fs::read_to_string(path).map_err(|error| format!("{path_shown}: {error}"))?;
        self.files.push(File {
            path: path_shown,
            name: name.into_owned(),
            text,
            plugin,
        });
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
                .any(|item| matches!(item.kind, ItemKind::Answer { .. }))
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
                let ItemKind::Use(name) = item.kind else {
                    continue;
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
    }
    let apps = apps.into_values().filter(|app| !app.files.is_empty());
    (apps.collect(), problems)
}
