//! Only paths here. Reading a file still waits until something uses it.
use super::{Open, is_there};
use std::collections::{BTreeMap, btree_map::Entry};
use std::fs;
use std::path::{Path, PathBuf};

fn marker(folder: &Path, open: &Open) -> bool {
    ["main.drip", "app.drip"]
        .iter()
        .any(|name| is_there(&folder.join(name), open))
}

fn has_plugins(folder: &Path) -> bool {
    folder
        .join("plugins")
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir())
}

fn ignored(folder: &Path, rules: &str) -> bool {
    rules.lines().any(|line| {
        folder
            .file_name()
            .is_some_and(|n| n == line.trim_matches('/'))
    })
}

fn rules(folder: &Path) -> String {
    let path = folder.join(".gitignore");
    if path.is_symlink() {
        return String::new();
    }
    fs::read_to_string(path).unwrap_or_default()
}

fn separate(folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| {
        name.as_encoded_bytes().starts_with(b".")
            || matches!(
                name.to_str(),
                Some("plugins" | "texts" | "release" | "native")
            )
    })
}

fn repository(folder: &Path) -> bool {
    folder.join(".git").exists() || folder.join(".jj").exists()
}

/// Walk past the working directory when called from inside the app. Keep relative
/// names for diagnostics when the app itself is under the working directory.
pub fn home_of(path: &Path, open: &Open) -> (PathBuf, bool) {
    let parent = path.parent().unwrap_or(Path::new(""));
    let cwd = path
        .is_relative()
        .then(std::env::current_dir)
        .and_then(Result::ok);
    let absolute = cwd.as_deref().unwrap_or(Path::new("")).join(parent);
    let absolute = if absolute
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        absolute.canonicalize().unwrap_or(absolute)
    } else {
        absolute
    };
    let shown = |folder: &Path| {
        if let Some(cwd) = &cwd
            && let Ok(relative) = folder.strip_prefix(cwd)
        {
            return relative.to_path_buf();
        }
        folder.to_path_buf()
    };
    let own = path
        .file_stem()
        .is_some_and(|name| absolute.ends_with(name));
    let plugins = absolute
        .parent()
        .filter(|p| own && p.ends_with("plugins"))
        .unwrap_or(&absolute);
    if plugins.ends_with("plugins")
        && let Some(home) = plugins.parent()
    {
        return (shown(home), true);
    }
    let home = std::env::home_dir();
    for folder in absolute.ancestors() {
        if marker(folder, open) || has_plugins(folder) {
            return (shown(folder), false);
        }
        if Some(folder) == home.as_deref()
            || repository(folder)
            || separate(folder)
            || folder.parent().is_some_and(|p| ignored(folder, &rules(p)))
        {
            break;
        }
    }
    (shown(&absolute), false)
}

pub enum Request<'a> {
    App,
    Plugins,
    Docs(&'a str),
}

#[derive(Default)]
pub struct Index {
    pub files: BTreeMap<String, PathBuf>,
    pub plugins: BTreeMap<String, PathBuf>,
}

pub struct Problem {
    pub paths: Vec<PathBuf>,
    pub message: String,
}

impl Index {
    pub fn find(&self, name: &str) -> Option<(&Path, bool)> {
        self.files
            .get(name)
            .map(|p| (p.as_path(), false))
            .or_else(|| self.plugins.get(name).map(|p| (p.as_path(), true)))
    }

    pub fn read(home: &Path, open: &Open, request: Request<'_>) -> Result<Self, Problem> {
        let mut index = Self::default();
        let mut plugins = false;
        let mut todo = vec![home.to_owned()];
        let mut duplicate = None;
        let mut library = false;
        while let Some(folder) = todo.pop() {
            let here = if folder.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &folder
            };
            let wrong = |error| Problem {
                paths: vec![folder.clone()],
                message: format!("{}: {error}", here.display()),
            };
            let mut paths = Vec::new();
            let mut dirs = Vec::new();
            match fs::read_dir(here) {
                Ok(entries) => {
                    for entry in entries {
                        let entry = entry.map_err(wrong)?;
                        let kind = entry.file_type().map_err(wrong)?;
                        let path = folder.join(entry.file_name());
                        if kind.is_file() && source(&path) {
                            if !open.contains_key(&path) {
                                paths.push(path);
                            }
                        } else if kind.is_dir() {
                            if folder == home && path.ends_with("plugins") {
                                plugins = true;
                            } else if !separate(&path) {
                                dirs.push(path);
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(wrong(e)),
            }
            // A new file can be in a folder that hasn't been saved either.
            for path in open.keys().filter(|p| source(p)) {
                let Ok(rest) = path.strip_prefix(&folder) else {
                    continue;
                };
                if path.parent() == Some(&folder) {
                    paths.push(path.clone());
                } else if let Some(first) = rest.iter().next() {
                    let child = folder.join(first);
                    if folder == home && first == "plugins" && !child.is_symlink() {
                        plugins = true;
                    } else if !separate(&child)
                        && !child.exists()
                        && !child.is_symlink()
                        && !dirs.contains(&child)
                    {
                        dirs.push(child);
                    }
                }
            }
            for path in paths {
                match index.files.entry(stem(&path)) {
                    Entry::Vacant(entry) => {
                        entry.insert(path);
                    }
                    Entry::Occupied(entry) => {
                        let mut paths = vec![entry.get().clone(), path];
                        paths.sort();
                        let message = format!(
                            "{} and {} are both called `{}`. Please rename one of them",
                            paths[0].display(),
                            paths[1].display(),
                            entry.key()
                        );
                        duplicate.get_or_insert(Problem { paths, message });
                    }
                }
            }
            // Without an app, a standalone file can only use its neighbours.
            if folder == home
                && !plugins
                && !index.files.contains_key("app")
                && !index.files.contains_key("main")
            {
                break;
            }
            // A repository can ship plugins on their own, without any app at its root.
            if folder == home && index.files.is_empty() {
                library = true;
                if matches!(request, Request::Plugins) {
                    break;
                }
            }
            if !dirs.is_empty() {
                // Common build folders, without starting git on each keystroke.
                let ignore = rules(&folder);
                for child in dirs {
                    if !ignored(&child, &ignore)
                        && !marker(&child, open)
                        && !has_plugins(&child)
                        && !repository(&child)
                    {
                        todo.push(child);
                    }
                }
            }
        }

        // In a plugin repository, docs of a plugin or built-in need no app.
        // Consult the full index first in case the name belongs to an app file.
        if library
            && let Request::Docs(name) = request
            && !index.files.contains_key(name)
        {
            index.files.clear();
        } else if let Some(problem) = duplicate {
            return Err(problem);
        }
        if plugins {
            index.read_plugins(home, open);
        }
        Ok(index)
    }

    // Plugins have exactly two layouts. The one with a folder takes precedence.
    fn read_plugins(&mut self, home: &Path, open: &Open) {
        let plugins = home.join("plugins");
        for entry in fs::read_dir(&plugins).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_file() && source(&path) {
                self.plugins.entry(stem(&path)).or_insert(path);
            } else if kind.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = path.join(format!("{name}.drip"));
                if is_there(&path, open) {
                    self.plugins.insert(name, path);
                }
            }
        }
        for path in open.keys().filter(|p| p.starts_with(&plugins) && source(p)) {
            let name = stem(path);
            if path.parent() == Some(&plugins) {
                self.plugins.entry(name).or_insert_with(|| path.clone());
            } else if path.parent() == Some(&plugins.join(&name)) {
                self.plugins.insert(name, path.clone());
            }
        }
        self.plugins
            .retain(|name, _| !self.files.contains_key(name));
    }
}

fn source(path: &Path) -> bool {
    path.extension().is_some_and(|it| it == "drip")
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
