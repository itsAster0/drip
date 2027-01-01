//! Files that a plugin wants once for each thing that the app makes with a word, and its resources. `docs/native.md` says how they look.

use super::*;
use drip_compiler::native::{Made, made_with};
use drip_compiler::settings::{Literal, PluginSetting};

/// The folder of a plugin with these, and in it one for each word, such as `widgets.widget`.
const EACH: &str = "each";
const RES: &str = "res";

/// The resources that the last run wrote, which the next one takes away. Others in that folder belong to somebody else.
const WROTE: &str = "res_files";

/// What the templates and the resources of all plugins give.
#[derive(Default)]
pub struct Each {
    /// The files in Kotlin and the resources, by their place in what is written.
    pub files: BTreeMap<PathBuf, Vec<u8>>,
    /// For the manifest of the app, each with the file that says so.
    pub manifests: Vec<(PathBuf, String)>,
}

/// What the app made with a word that isn't in its finished manifest, such as a widget that came after the app of the store.
pub fn not_there(
    typed: &App,
    folders: &BTreeMap<usize, PathBuf>,
    manifest: &Manifest,
) -> Result<Vec<String>, String> {
    let mut all = vec![];
    for (path, text) in each(typed, folders)?.manifests {
        let part = Manifest::read_library(text.as_bytes())
            .map_err(|why| format!("{}: {why}", path.display()))?;
        all.extend(part.parts.difference(&manifest.parts).cloned());
    }
    Ok(all)
}

/// The manifest parts of a plugin that depend on a setting of the app, rendered for it.
pub fn conditional_manifests(
    typed: &App,
    native: &Path,
) -> Result<Vec<(PathBuf, Manifest)>, String> {
    let mut all = vec![];
    for path in files_if_there(native)? {
        if path.parent() != Some(native) {
            continue;
        }
        let Some(setting) = manifest_setting(&path) else {
            continue;
        };
        if let Some((path, text)) = manifest_template(typed, native, &path, setting)? {
            let wrong = |why: String| format!("{}: {why}", path.display());
            let manifest = Manifest::read_library(text.as_bytes()).map_err(wrong)?;
            all.push((path, manifest));
        }
    }
    Ok(all)
}

/// Whether this file of a plugin is code or text of its own, and none that is written again and again.
pub fn is_plain(native: &Path, file: &Path) -> bool {
    let first = file
        .strip_prefix(native)
        .ok()
        .and_then(|it| it.iter().next());
    first.is_none_or(|it| it != EACH && it != RES)
}

pub fn each(typed: &App, folders: &BTreeMap<usize, PathBuf>) -> Result<Each, String> {
    let mut all = Each::default();
    let words = made_with(typed);
    for native in folders.values() {
        for path in files_if_there(native)? {
            if path.parent() != Some(native) {
                continue;
            }
            let Some(setting) = manifest_setting(&path) else {
                continue;
            };
            if let Some((path, text)) = manifest_template(typed, native, &path, setting)? {
                all.manifests.push((path, text));
            }
        }
        for path in files_if_there(&native.join(RES))? {
            let inside = path.strip_prefix(native).unwrap_or(&path).to_path_buf();
            let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            all.put(inside, bytes, &path)?;
        }
        for path in files_if_there(&native.join(EACH))? {
            let inside = path.strip_prefix(native.join(EACH)).unwrap_or(&path);
            let mut parts = inside.iter().filter_map(|it| it.to_str());
            let (Some(word), rest) = (parts.next(), parts.collect::<PathBuf>()) else {
                continue;
            };
            let text = fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            for made in words.iter().filter(|it| typed.path(it.word) == word) {
                let text = filled(&text, made, &path)?;
                if rest == Path::new(MANIFEST) {
                    all.manifests.push((path.clone(), text));
                    continue;
                }
                let stem = rest.file_stem().and_then(|it| it.to_str()).unwrap_or("");
                let ending = rest.extension().and_then(|it| it.to_str()).unwrap_or("");
                let name = format!("{stem}_{}.{ending}", low(&made.name));
                let (to, text) = match ending {
                    "kt" => (Path::new("kotlin").join(name), format!("{FIRST}{text}")),
                    _ => (rest.with_file_name(name), text),
                };
                all.put(to, text.into_bytes(), &path)?;
            }
        }
    }
    Ok(all)
}

impl Each {
    fn put(&mut self, to: PathBuf, bytes: Vec<u8>, from: &Path) -> Result<(), String> {
        let is_res = to.starts_with(RES) && to.iter().count() == 3;
        if !is_res && !to.starts_with("kotlin") {
            return Err(format!(
                "{}: only `{MANIFEST}`, files in Kotlin and those in a folder of `{RES}`, such as `{RES}/xml`, can be here",
                from.display()
            ));
        }
        match self.files.insert(to.clone(), bytes) {
            Some(_) => Err(format!(
                "{}: there would be two files `{}`. Give one of them another name",
                from.display(),
                to.display()
            )),
            None => Ok(()),
        }
    }

    /// Takes away the resources of the last run, and writes all files.
    pub fn write(&self, to: &Path) -> Result<(), String> {
        let wrong = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
        let list = to.join(WROTE);
        let last = fs::read_to_string(&list).unwrap_or_default();
        for name in last
            .lines()
            .filter(|it| it.starts_with(RES) && !it.contains(".."))
        {
            let _ = fs::remove_file(to.join(name));
        }
        let mut wrote = String::new();
        for (name, bytes) in &self.files {
            let path = to.join(name);
            fs::create_dir_all(path.parent().unwrap_or(to))
                .and_then(|()| fs::write(&path, bytes))
                .map_err(|error| wrong(&path, error))?;
            if name.starts_with(RES) {
                wrote += &format!("{}\n", name.display());
            }
        }
        match wrote.is_empty() && !list.exists() {
            true => Ok(()),
            false => fs::write(&list, wrote).map_err(|error| wrong(&list, error)),
        }
    }
}

/// `AndroidManifest.types.xml` is a manifest part that stands in the app only when its setting `types` isn't empty.
fn manifest_setting(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let setting = name
        .strip_prefix("AndroidManifest.")?
        .strip_suffix(".xml")?;
    (!setting.is_empty() && !setting.contains('.')).then_some(setting)
}

fn plugin_name(folder: &Path) -> String {
    let name = folder
        .parent()
        .and_then(|it| it.file_name())
        .and_then(|it| it.to_str())
        .unwrap_or("");
    name.strip_suffix("_android").unwrap_or(name).to_string()
}

fn setting_text(setting: &PluginSetting) -> Result<String, String> {
    match &setting.value {
        Literal::Text(text) => Ok(text.clone()),
        Literal::Bool(value) => Ok(value.to_string()),
        Literal::Number(number) => Ok(number.to_string()),
        Literal::Case(_) => Err(format!(
            "the manifest template uses `${}`, which is an enum; write it as text, a number or a bool",
            setting.name
        )),
    }
}

fn manifest_template(
    typed: &App,
    native: &Path,
    path: &Path,
    name: &str,
) -> Result<Option<(PathBuf, String)>, String> {
    let wrong = |why: String| format!("{}: {why}", path.display());
    let owner = plugin_name(native);
    let folder = native
        .parent()
        .and_then(|it| it.file_name())
        .and_then(|it| it.to_str())
        .unwrap_or("");
    let own = typed.plugin_settings.iter().filter(|it| {
        let of = &typed.files[it.file].name;
        of == &owner || of == folder
    });
    let own: Vec<&PluginSetting> = own.collect();
    let setting = own
        .iter()
        .find(|it| it.name == name)
        .copied()
        .ok_or_else(|| wrong(format!("the plugin has no setting `{name}`")))?;
    match &setting.value {
        Literal::Text(text) if text.trim().is_empty() => return Ok(None),
        Literal::Bool(false) | Literal::Number(0) => return Ok(None),
        _ => {}
    }
    let mut values = BTreeMap::new();
    for one in &own {
        values.insert(one.name.clone(), setting_text(one).map_err(&wrong)?);
    }
    let raw = fs::read_to_string(path).map_err(|error| wrong(error.to_string()))?;
    let items: Vec<String> = match &setting.value {
        Literal::Text(text) => text
            .split(',')
            .map(str::trim)
            .filter(|it| !it.is_empty())
            .map(str::to_string)
            .collect(),
        _ => vec![],
    };
    let mut out = String::new();
    let mut lines = raw.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed == format!("<!-- each: {name} -->") {
            if !matches!(&setting.value, Literal::Text(_)) {
                return Err(wrong("a list repeats only in a text setting".into()));
            }
            let mut block = vec![];
            let mut closed = false;
            for inner in lines.by_ref() {
                if inner.trim() == "<!-- end -->" {
                    closed = true;
                    break;
                }
                block.push(inner);
            }
            if !closed {
                return Err(wrong("`<!-- each .. -->` has no `<!-- end -->`".into()));
            }
            for item in &items {
                for inner in &block {
                    out += &substitute(inner, &values, Some(item)).map_err(&wrong)?;
                    out.push('\n');
                }
            }
            continue;
        }
        if trimmed == "<!-- end -->" {
            return Err(wrong("`<!-- end -->` without `<!-- each .. -->`".into()));
        }
        out += &substitute(line, &values, None).map_err(&wrong)?;
        out.push('\n');
    }
    Ok(Some((path.to_path_buf(), out)))
}

/// Replaces `${setting}` with its XML-escaped value, and `${item}` inside an `each` block.
fn substitute(
    line: &str,
    values: &BTreeMap<String, String>,
    item: Option<&str>,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once("${") {
        out += before;
        let Some((name, after)) = after.split_once('}') else {
            return Err("a `${` has no `}`".into());
        };
        if name == "item" {
            let item =
                item.ok_or_else(|| "`${item}` stands outside `<!-- each .. -->`".to_string())?;
            out += &xml(item);
        } else if let Some(value) = values.get(name) {
            out += &xml(value);
        } else {
            return Err(format!("the plugin has no setting `{name}`"));
        }
        rest = after;
    }
    out += rest;
    Ok(out)
}

fn files_if_there(folder: &Path) -> Result<Vec<PathBuf>, String> {
    match folder.is_dir() {
        true => files_in(folder),
        false => Ok(vec![]),
    }
}

/// `main_NextClass`, for a class.
fn id(name: &str) -> String {
    let letter = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    name.chars().map(letter).collect()
}

/// `main_nextclass`, for a resource, whose names have no capital letters.
fn low(name: &str) -> String {
    id(name).to_lowercase()
}

/// A template with `${name}`, `${id}`, `${low_id}` and the inputs of the word, such as `${title}`, written as this kind of file needs it.
fn filled(text: &str, made: &Made, path: &Path) -> Result<String, String> {
    let mut all = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        let Some((name, after)) = after.split_once('}') else {
            return Err(format!("{}: a `${{` has no `}}`", path.display()));
        };
        let value = match name {
            "name" => made.name.clone(),
            "id" => id(&made.name),
            "low_id" => low(&made.name),
            // The manifest of the app fills this one in.
            "applicationId" => {
                all += &format!("{before}${{applicationId}}");
                rest = after;
                continue;
            }
            _ => match made.values.iter().find(|it| it.0 == name) {
                Some((_, Some(value))) => value.clone(),
                Some(_) => {
                    return Err(format!(
                        "`{}` needs a `{name}` that is written out, because Android reads it from the app before a script runs",
                        made.name
                    ));
                }
                None => {
                    return Err(format!("{}: the word has no `{name}`", path.display()));
                }
            },
        };
        all += before;
        all += &match path.extension().is_some_and(|it| it == "kt") {
            true => value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('$', "\\$"),
            false => xml(&value),
        };
        rest = after;
    }
    Ok(all + rest)
}

/// A text for an attribute in XML that Android's tools read.
pub fn xml(text: &str) -> String {
    let letters = text.chars().map(|c| match c {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '"' => "&quot;".into(),
        // Android reads this one itself.
        '\\' => "\\\\".into(),
        c => c.to_string(),
    });
    let text: String = letters.collect();
    // These would be the name of a resource.
    match text.starts_with(['@', '?']) {
        true => format!("\\{text}"),
        false => text,
    }
}
