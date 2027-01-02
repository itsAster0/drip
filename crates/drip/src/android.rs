//! `drip android`: writes classes of Android as files in Drip, for the plugin `os`. What Android has comes from the SDK on the developer's
//! computer: `javap` reads `android.jar`, and `api-versions.xml` says since when a function is there. `docs/os.md` has the rules.

mod kotlin;
mod read;
#[cfg(test)]
mod tests;

use read::{Class, Method, Ty};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// The oldest Android that Drip runs on. What is newer than that says so in its name.
const OLDEST: u32 = 26;

/// What it writes.
pub enum Out<'a> {
    /// A file for each class. Those that name each other share one.
    Files,
    /// All in one file with this name.
    File(&'a str),
    /// The Kotlin for classes that a script fills in.
    Kotlin,
    /// The list of all classes that a script can fill in, for this program.
    List,
}

/// Each class of Android that a script can fill in when it has one in the APK, as `tools/os` wrote it: a package, and then what is in it. One has
/// `(int)` after its name for each constructor that needs something, and stands without it when there is one that doesn't.
const CLASSES: &str = include_str!("android/classes.txt");

/// What stands between a class and the interfaces that it has besides, in a [`Fill`] that is written as one text.
pub const AND: &str = " + ";

/// The ways to make a class of Android, such as `(int)`, with an empty one when it needs nothing. None when a script can't fill it in with a class,
/// such as for an interface, which works without one.
pub fn makers(name: &str) -> Option<Vec<&'static str>> {
    let (package, name) = name.rsplit_once('.')?;
    let line = CLASSES.lines().find_map(|line| {
        let (of, all) = line.split_once(' ')?;
        (of == package).then_some(all)
    })?;
    let all = line.split(' ').filter_map(|it| it.strip_prefix(name));
    let all: Vec<&str> = all
        .filter(|it| it.is_empty() || it.starts_with('('))
        .collect();
    (!all.is_empty()).then_some(all)
}

/// The Kotlin for what an app fills in besides the classes that the plugin `os` has.
pub fn more(names: &[String], first: &str) -> Result<String, String> {
    let all = match names.is_empty() {
        true => vec![],
        false => {
            platform(None)
                .and_then(|it| classes(&all_in(names), Some(&it), &[]))
                .map_err(|why| {
                    format!(
                        "The scripts fill in {}, and the APK needs a class for that\n{why}",
                        names.join(", ")
                    )
                })?
                .1
        }
    };
    kotlin::extended(first, "More", names, &all)
}

/// The classes and the interfaces in texts such as `android.a.B(int) + android.a.C`, once each.
fn all_in(names: &[String]) -> Vec<String> {
    let all = names.iter().flat_map(|it| it.split(AND));
    let all: BTreeSet<&str> = all.map(|it| it.split('(').next().unwrap_or(it)).collect();
    all.into_iter().map(str::to_string).collect()
}

/// `drip android android.webkit.WebView android.webkit.WebSettings --to plugins`
pub fn command(names: &[String], to: &str, sdk: Option<&str>, jars: &[String], out: Out) -> bool {
    let done = make(names, Path::new(to), sdk, jars, out);
    match &done {
        Ok(said) => print!("{said}"),
        Err(why) => crate::paint::err(why.trim_end()),
    }
    done.is_ok()
}

fn make(
    asked: &[String],
    to: &Path,
    sdk: Option<&str>,
    jars: &[String],
    out: Out,
) -> Result<String, String> {
    if let Out::List = out {
        let platform = platform(sdk)?;
        let path = to.join("classes.txt");
        fs::write(&path, list(&platform)?)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        return Ok(format!("Wrote {}\n", path.display()));
    }
    let extra = JarScope::open(jars)?;
    // When `--jar` is given and `--sdk` is omitted, use Android's SDK if available so Android superclasses resolve,
    // and fall back cleanly to the provided jars alone when no SDK is installed.
    let platform = match (sdk, jars.is_empty()) {
        (Some(_), _) | (None, true) => Some(platform(sdk)?),
        (None, false) => platform(None).ok(),
    };
    let names = match out {
        Out::Kotlin => &all_in(asked),
        _ => asked,
    };
    let (classes, all) = classes(names, platform.as_deref(), &extra.paths)?;
    let groups: Vec<Group> = match out {
        Out::Kotlin | Out::List => vec![],
        Out::File(name) => vec![(name.into(), classes.iter().collect())],
        Out::Files => groups(&classes),
    };
    let files: Vec<(String, String)> = match out {
        Out::Kotlin => vec![(
            "Extended.kt".into(),
            kotlin::extended(
                &format!("{FIRST} from Android's own classes. A change here is lost.\n"),
                "Extended",
                asked,
                &all,
            )?,
        )],
        _ => (0..groups.len())
            .map(|at| {
                let text = drip(&groups, at);
                // A mistake of this tool shows better in the file than here.
                let text = drip_compiler::format(&text).unwrap_or(text);
                (format!("{}.drip", groups[at].0), text)
            })
            .collect(),
    };
    fs::create_dir_all(to).map_err(|error| format!("{}: {error}", to.display()))?;
    let mut said = String::new();
    for (name, text) in &files {
        let path = to.join(name);
        // A file that somebody wrote by hand stays.
        if fs::read_to_string(&path).is_ok_and(|old| !old.starts_with(FIRST)) {
            return Err(format!(
                "{} is there already, and `drip android` didn't write it\n  Fix: pick another folder, or take that file away",
                path.display()
            ));
        }
        fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
        _ = writeln!(said, "Wrote {}", path.display());
    }
    Ok(said)
}

const FIRST: &str = "// `drip android` wrote this file";

/// What [`makers`] looks at.
fn list(platform: &Path) -> Result<String, String> {
    let jar = platform.join("android.jar");
    let out = Command::new("jar").arg("tf").arg(&jar).output();
    let out = out.map_err(|error| format!("`jar` doesn't run: {error}\n  Fix: install a JDK"))?;
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let names = out.lines().filter_map(|it| it.strip_suffix(".class"));
    let names: Vec<String> = names.map(|it| it.replace('/', ".")).collect();
    let all = std::thread::scope(|scope| {
        let parts = names.chunks(names.len().div_ceil(8).max(1));
        let parts: Vec<_> = parts
            .map(|it| scope.spawn(|| ask(it, Some(&jar), &[])))
            .collect();
        let parts = parts.into_iter().map(|it| it.join().expect("no panic"));
        parts.collect::<Result<Vec<_>, _>>()
    })?;
    let all: Vec<Class> = all.into_iter().flatten().collect();
    let mut found: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for class in &all {
        if let Some((package, name)) = class.name.rsplit_once('.') {
            let ways = kotlin::ways(class, &all).into_iter();
            let ways = ways.map(|it| format!("{name}{it}"));
            found.entry(package).or_default().extend(ways);
        }
    }
    let found = found.into_iter().filter(|it| !it.1.is_empty());
    let lines = found.map(|(package, names)| {
        let names: Vec<String> = names.into_iter().collect();
        format!("{package} {}\n", names.join(" "))
    });
    Ok(lines.collect())
}

/// The newest platform of the SDK.
fn platform(sdk: Option<&str>) -> Result<PathBuf, String> {
    let fix = "Fix: install the Android SDK with a platform, and set ANDROID_HOME to its folder";
    let home = std::env::var("ANDROID_HOME").ok();
    let sdk = sdk
        .map(str::to_string)
        .or(home)
        .ok_or_else(|| format!("Nobody says where the Android SDK is\n  {fix}"))?;
    let all = fs::read_dir(Path::new(&sdk).join("platforms"));
    let all = all.into_iter().flatten().flatten().map(|it| it.path());
    let number = |path: &PathBuf| {
        let name = path.file_name()?.to_str()?.strip_prefix("android-")?;
        let mut parts = name.split('.').map(|it| it.parse::<u32>().ok());
        Some((parts.next()??, parts.next().flatten().unwrap_or(0)))
    };
    all.filter(|it| it.join("android.jar").is_file())
        .filter_map(|it| Some((number(&it)?, it)))
        .max()
        .map(|it| it.1)
        .ok_or_else(|| format!("{sdk} has no platform with an android.jar\n  {fix}"))
}

/// Extra `.jar` and `.aar` libraries prepared for `javap`. Temporary directories extracted from `.aar` files are deleted on drop.
struct JarScope {
    paths: Vec<PathBuf>,
    temp: Vec<PathBuf>,
}

impl Drop for JarScope {
    fn drop(&mut self) {
        for dir in &self.temp {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

impl JarScope {
    fn open(jars: &[String]) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut scope = Self {
            paths: Vec::new(),
            temp: Vec::new(),
        };
        for raw in jars {
            let path = Path::new(raw);
            if !path.is_file() {
                return Err(format!("{raw} doesn't exist or isn't a file"));
            }
            let ext = path
                .extension()
                .and_then(|it| it.to_str())
                .unwrap_or_default();
            if ext.eq_ignore_ascii_case("jar") {
                scope.paths.push(path.to_path_buf());
            } else if ext.eq_ignore_ascii_case("aar") {
                let bytes = fs::read(path).map_err(|error| format!("{raw}: {error}"))?;
                let entries = aar_entries(&bytes, raw)?;
                let abs = fs::canonicalize(path).map_err(|error| format!("{raw}: {error}"))?;
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let dir =
                    std::env::temp_dir().join(format!("drip-aar-{}-{id}", std::process::id()));
                fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
                scope.temp.push(dir.clone());
                let out = Command::new("jar")
                    .arg("xf")
                    .arg(&abs)
                    .args(&entries)
                    .current_dir(&dir)
                    .output()
                    .map_err(|error| format!("`jar` doesn't run: {error}\n  Fix: install a JDK"))?;
                if !out.status.success() {
                    let why = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("`jar` couldn't unpack {raw}: {}", why.trim()));
                }
                for entry in &entries {
                    let extracted = dir.join(entry);
                    if !extracted.is_file() {
                        return Err(format!("{raw} didn't unpack `{entry}`"));
                    }
                    scope.paths.push(extracted);
                }
            } else {
                return Err(format!(
                    "{raw} isn't a `.jar` or `.aar` file\n  Fix: pass a `.jar` or `.aar` library with `--jar`"
                ));
            }
        }
        Ok(scope)
    }
}

/// Lists `classes.jar` and any `libs/*.jar` inside an `.aar` ZIP archive by reading its central directory.
fn aar_entries(bytes: &[u8], label: &str) -> Result<Vec<String>, String> {
    let bad = || format!("{label} isn't a valid `.aar` archive");
    if bytes.len() < 22 {
        return Err(bad());
    }
    let start = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let mut eocd = None;
    for at in (start..=bytes.len() - 22).rev() {
        if &bytes[at..at + 4] == b"PK\x05\x06" {
            let comment = usize::from(u16::from_le_bytes([bytes[at + 20], bytes[at + 21]]));
            if at + 22 + comment == bytes.len() {
                eocd = Some(at);
                break;
            }
        }
    }
    let eocd = eocd.ok_or_else(bad)?;
    let count = usize::from(u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]));
    let size = u32::from_le_bytes(bytes[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let end = offset.checked_add(size).ok_or_else(bad)?;
    if end > bytes.len() {
        return Err(bad());
    }
    let mut has_classes = false;
    let mut libs = BTreeSet::new();
    let mut at = offset;
    for _ in 0..count {
        if at + 46 > end || &bytes[at..at + 4] != b"PK\x01\x02" {
            return Err(bad());
        }
        let name_len = usize::from(u16::from_le_bytes([bytes[at + 28], bytes[at + 29]]));
        let extra_len = usize::from(u16::from_le_bytes([bytes[at + 30], bytes[at + 31]]));
        let comment_len = usize::from(u16::from_le_bytes([bytes[at + 32], bytes[at + 33]]));
        let next = at
            .checked_add(46)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(bad)?;
        if next > end {
            return Err(bad());
        }
        if let Ok(name) = std::str::from_utf8(&bytes[at + 46..at + 46 + name_len]) {
            if name == "classes.jar" {
                has_classes = true;
            } else if let Some(rest) = name.strip_prefix("libs/")
                && rest.ends_with(".jar")
                && !rest.contains('/')
                && !rest.contains('\\')
                && !rest.contains("..")
            {
                libs.insert(name.to_string());
            }
        }
        at = next;
    }
    let mut out = Vec::new();
    if has_classes {
        out.push("classes.jar".to_string());
    }
    out.extend(libs);
    if out.is_empty() {
        return Err(format!(
            "{label} has no `classes.jar`\n  Fix: pass an `.aar` with compiled classes or a `.jar` file"
        ));
    }
    Ok(out)
}

fn ask(names: &[String], boot: Option<&Path>, classpath: &[PathBuf]) -> Result<Vec<Class>, String> {
    let mut cmd = Command::new("javap");
    cmd.args(["-v", "-protected"]);
    if let Some(jar) = boot {
        // With only a class path, `java.util.Map` would be the one of the JDK, which has more than Android's.
        cmd.arg("-bootclasspath").arg(jar);
    }
    if !classpath.is_empty() {
        let joined =
            std::env::join_paths(classpath).map_err(|error| format!("bad class path: {error}"))?;
        cmd.arg("-classpath").arg(joined);
    }
    let out = cmd.args(names).output();
    let out = out.map_err(|error| {
        format!("`javap` doesn't run: {error}\n  Fix: install a JDK. Building an app needs one too")
    })?;
    Ok(read::classes(&String::from_utf8_lossy(&out.stdout)))
}

/// These, and then all of them with what stands above them.
fn classes(
    names: &[String],
    platform: Option<&Path>,
    extra: &[PathBuf],
) -> Result<(Vec<Class>, Vec<Class>), String> {
    let boot = platform.map(|it| it.join("android.jar"));
    let mut classes = ask(names, boot.as_deref(), extra)?;
    for name in names {
        if !classes.iter().any(|it| it.name == *name) {
            let searched = boot
                .iter()
                .chain(extra)
                .map(|it| it.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "{searched} has no class `{name}`\n  Fix: write its whole name, such as `android.webkit.WebView`. One inside of another has a `$`"
            ));
        }
    }
    if let Some(platform) = platform {
        let versions = platform.join("data/api-versions.xml");
        let versions = fs::read_to_string(&versions)
            .map_err(|error| format!("{}: {error}", versions.display()))?;
        for class in &mut classes {
            read::since(class, &versions);
        }
    }
    // What stands above them, once each.
    let mut above: Vec<Class> = vec![];
    let mut tried: BTreeSet<String> = names.iter().cloned().collect();
    loop {
        let all = classes.iter().chain(&above);
        let next: BTreeSet<String> = all.flat_map(|it| it.above.iter().cloned()).collect();
        let next: Vec<String> = next
            .into_iter()
            .filter(|it| !tried.contains(it) && it != "java.lang.Object")
            .collect();
        if next.is_empty() {
            break;
        }
        tried.extend(next.iter().cloned());
        let found = ask(&next, boot.as_deref(), extra)?;
        above.extend(found);
    }
    // Some of those that somebody asked for can stand above others.
    above.extend(classes.iter().cloned());
    let first = above.clone();
    for class in classes.iter_mut().chain(&mut above) {
        read::inherit(class, &first);
    }
    // In the order that somebody asked for them, so that the first one names the file.
    classes.sort_by_key(|it| names.iter().position(|name| *name == it.name));
    Ok((classes, above))
}

/// The name of a file, and what is in it.
type Group<'a> = (String, Vec<&'a Class>);

/// Files can't use each other in a circle, so classes that name each other go into one.
fn groups(classes: &[Class]) -> Vec<Group<'_>> {
    let count = classes.len();
    let at: BTreeMap<&str, usize> = classes.iter().map(|it| &*it.name).zip(0..).collect();
    let mut reaches = vec![vec![false; count]; count];
    for (from, class) in classes.iter().enumerate() {
        reaches[from][from] = true;
        for name in class.names() {
            if let Some(&to) = at.get(name) {
                reaches[from][to] = true;
            }
        }
    }
    for by in 0..count {
        for from in 0..count {
            for to in 0..count {
                reaches[from][to] |= reaches[from][by] && reaches[by][to];
            }
        }
    }
    let mut taken = vec![false; count];
    let mut groups = vec![];
    for first in 0..count {
        if taken[first] {
            continue;
        }
        let all = (first..count).filter(|&it| reaches[first][it] && reaches[it][first]);
        let all: Vec<usize> = all.collect();
        all.iter().for_each(|&it| taken[it] = true);
        let name = file_of(&classes[first].name);
        groups.push((name, all.into_iter().map(|it| &classes[it]).collect()));
    }
    groups
}

/// `WebSettings` of `android.webkit.WebSettings`, and `WebMessageCallback` of `android.webkit.WebMessagePort$WebMessageCallback`
fn short(name: &str) -> &str {
    name.rsplit(['.', '$']).next().unwrap_or(name)
}

fn file_of(name: &str) -> String {
    snake(short(name))
}

/// `loadUrl` is `load_url`, and `setDefaultURLHandler` is `set_default_url_handler`.
fn snake(name: &str) -> String {
    let all: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (at, &it) in all.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| all[at]);
        let after = all.get(at + 1);
        // The last letter of `URLs` doesn't begin a word.
        let is_many = after == Some(&'s') && !all.get(at + 2).is_some_and(char::is_ascii_lowercase);
        let begins = it.is_ascii_uppercase()
            && before.is_some_and(|before| {
                before.is_ascii_lowercase()
                    || before.is_ascii_digit()
                    || before.is_ascii_uppercase()
                        && after.is_some_and(char::is_ascii_lowercase)
                        && !is_many
            });
        if begins && !out.ends_with('_') {
            out.push('_');
        }
        out.push(if it == '$' {
            '_'
        } else {
            it.to_ascii_lowercase()
        });
    }
    let out = out.trim_matches('_').to_string();
    if RESERVED.contains(&&*out) {
        out + "_"
    } else {
        out
    }
}

const RESERVED: [&str; 16] = [
    "let", "var", "fn", "return", "if", "else", "match", "for", "in", "while", "break", "continue",
    "true", "false", "nil", "fail",
];

/// What one file needs to know while it's written.
struct File<'a> {
    /// The type of a class that this file or another one of these has, as it's written here.
    types: BTreeMap<&'a str, String>,
    taken: BTreeSet<String>,
    out: String,
}

fn drip(groups: &[Group], at: usize) -> String {
    let group = &groups[at].1;
    let mine = |name: &str| group.iter().any(|it| it.name == name);
    let mut uses = BTreeSet::new();
    let mut types = BTreeMap::new();
    let used: BTreeSet<&str> = group.iter().flat_map(|it| it.names()).collect();
    for (file, other) in groups {
        for class in other {
            let own = short(&class.name).to_string();
            if mine(&class.name) {
                types.insert(&*class.name, own);
            } else if used.contains(&*class.name) {
                types.insert(&*class.name, format!("{file}.{own}"));
                uses.insert(file);
            }
        }
    }
    let names: Vec<&str> = group.iter().map(|it| &*it.name).collect();
    let mut file = File {
        types,
        taken: BTreeSet::new(),
        out: format!(
            "{FIRST} from Android's own classes. A change here is lost.\n// {}\nuse os\n",
            names.join(", ")
        ),
    };
    for name in uses {
        file.out += &format!("use {name}\n");
    }
    // One class inside another comes with it.
    let outer = names.iter().map(|it| it.split('$').next().unwrap_or(it));
    let outer: BTreeSet<&str> = outer.collect();
    let free = crate::plugin::catalog::always();
    for name in outer {
        if !free.iter().any(|it| drip_release::holds(it, name)) {
            file.out += &format!("needs Os(\"{name}\")\n");
        }
    }
    for class in group {
        file.class(class);
    }
    file.out
}

impl File<'_> {
    fn class(&mut self, class: &Class) {
        let own = short(&class.name);
        let low = snake(own);
        _ = write!(
            self.out,
            "\n/// Android's `{}`\npub type {own} {{ it: os.Value }}\n",
            class.name
        );
        for it in &class.constants {
            // Two classes of a file can have the same one.
            let name = match self.taken.contains(&it.name) {
                true => format!("{}_{}", low.to_ascii_uppercase(), it.name),
                false => it.name.clone(),
            };
            if self.taken.insert(name.clone()) {
                _ = writeln!(self.out, "pub let {name} = {}", it.value);
            }
        }
        // The same one for all that is done with it, and what a view or an event has kept.
        _ = write!(
            self.out,
            "\n/// The one that is kept under this name\npub fn kept_{low}(name: text) -> {own} {{ {own} {{ it: os.kept(name) }} }}\n\
             /// Made once, and the same one under this name after that\n\
             pub fn keep_{low}(it: {own}, name: text) -> {own} {{ {own} {{ it: os.keep(name, it.it) }} }}\n"
        );
        for field in &class.fields {
            self.field(class, field);
        }
        let mut done: BTreeMap<String, Vec<&Method>> = BTreeMap::new();
        for method in &class.methods {
            if method.is_protected || method.is_made() && class.is_abstract {
                continue;
            }
            done.entry(method.name.clone()).or_default().push(method);
        }
        for all in done.values_mut() {
            all.sort_by_key(|it| (it.inputs.len(), it.key()));
            for at in 0..all.len() {
                let (method, first) = (all[at], all[0]);
                let base = match method.is_made() {
                    true => format!("new_{low}"),
                    false => snake(&method.name),
                };
                let mut name = base;
                if at > 0 {
                    for input in &method.inputs {
                        if !first.inputs.iter().any(|it| it.name == input.name) {
                            name += &format!("_{}", snake(&input.name).trim_end_matches('_'));
                        }
                    }
                }
                if self.taken.contains(&name) {
                    name = format!("{low}_{name}");
                }
                let mut number = 2;
                while self.taken.contains(&name) {
                    name = format!(
                        "{}_{number}",
                        name.trim_end_matches(char::is_numeric)
                            .trim_end_matches('_')
                    );
                    number += 1;
                }
                self.taken.insert(name.clone());
                self.method(class, method, &name);
            }
        }
        if class.can_extend() {
            self.listener(class);
        }
    }

    fn field(&mut self, class: &Class, field: &read::Field) {
        let own = short(&class.name);
        let name = snake(&field.name);
        let mut get = format!("get_{name}");
        let mut set = format!("set_{name}");
        if self.taken.contains(&get) || self.taken.contains(&set) {
            (get, set) = (format!("{get}_field"), format!("{set}_field"));
        }
        self.taken.extend([get.clone(), set.clone()]);
        let whole = format!("{}.{}", class.name, field.name);
        let (it, on) = match field.is_static {
            true => (String::new(), ".Nothing"),
            false => (format!("it: {own}"), "it.it"),
        };
        let (ty, made) = self.gives(&field.ty);
        let whole_get = with(&whole, field.since);
        _ = write!(
            self.out,
            "\npub fn {get}({it}) -> {ty} {{ {} }}\n",
            made(&format!("os.call({on}, \"{whole_get}\")"))
        );
        if !field.is_final {
            let (ty, value) = self.takes(&field.ty, false, "to");
            let comma = if it.is_empty() { "" } else { ", " };
            let whole = with(&format!("{whole}="), field.since);
            _ = writeln!(
                self.out,
                "pub fn {set}({it}{comma}to: {ty}) -> os.Value {{ os.call({on}, \"{whole}\", [{value}]) }}"
            );
        }
    }

    fn method(&mut self, class: &Class, method: &Method, name: &str) {
        let own = short(&class.name);
        let is_made = method.is_made();
        let mut inputs = vec![];
        if !method.is_static && !is_made {
            inputs.push(format!("it: {own}"));
        }
        let mut given = vec![];
        let mut names: Vec<String> = vec!["it".into()];
        for input in &method.inputs {
            let mut name = snake(&input.name);
            while names.contains(&name) {
                name += "_2";
            }
            let (ty, value) = self.takes(&input.ty, input.is_nullable, &name);
            inputs.push(format!("{name}: {ty}"));
            given.push(value);
            names.push(name);
        }
        let whole = with(&format!("{}.{}", class.name, method.key()), method.since);
        let on = if method.is_static || is_made {
            ".Nothing"
        } else {
            "it.it"
        };
        let given = match given.is_empty() {
            true => String::new(),
            false => format!(", [{}]", given.join(", ")),
        };
        let result = if is_made {
            Ty::Class(class.name.clone())
        } else {
            method.result.clone()
        };
        let (ty, made) = self.gives(&result);
        let mut doc = vec![];
        if let Ty::Void = result {
        } else if ty == "os.Value" {
            doc.push(format!("Gives {}", result.shown()));
        }
        if let Some(since) = method.since {
            doc.push(format!(
                "Since Android API {since}. Older phones do nothing"
            ));
        }
        self.out.push('\n');
        if !doc.is_empty() {
            _ = writeln!(self.out, "/// {}", doc.join(". "));
        }
        _ = writeln!(
            self.out,
            "pub fn {name}({}) -> {ty} {{ {} }}",
            inputs.join(", "),
            made(&format!("os.call({on}, \"{whole}\"{given})"))
        );
    }

    /// What Android calls in a class that a script fills in.
    fn listener(&mut self, class: &Class) {
        let own = short(&class.name);
        let low = snake(own);
        _ = write!(
            self.out,
            "\n/// One that the app fills in. `name` is what `os.Heard` says\n\
             pub fn {low}_with(name: text, calls: [os.Reply]) -> {own} {{ {own} {{ it: .Hears(os.Listener {{ type: \"{}\", name, calls }}) }} }}\n",
            class.name
        );
        for method in &class.methods {
            let idle = method.is_protected && !method.is_abstract;
            if method.is_static || method.is_final || method.is_made() || idle {
                continue;
            }
            let base = snake(&method.name);
            let mut name = format!("when_{}", base.trim_end_matches('_'));
            if class
                .methods
                .iter()
                .filter(|it| it.name == method.name)
                .count()
                > 1
            {
                for input in &method.inputs {
                    name += &format!("_{}", snake(&input.name).trim_end_matches('_'));
                }
            }
            if self.taken.contains(&name) {
                name = format!("{low}_{name}");
            }
            if !self.taken.insert(name.clone()) {
                continue;
            }
            let types: Vec<String> = method
                .inputs
                .iter()
                .map(|it| match &it.ty {
                    Ty::Class(name) if self.types.contains_key(&**name) => {
                        self.types[&**name].clone()
                    }
                    _ => "os.Value".into(),
                })
                .collect();
            let given: Vec<String> = types
                .iter()
                .enumerate()
                .map(|(at, ty)| match &**ty {
                    "os.Value" => format!(".Input({at})"),
                    ty => format!("{ty} {{ it: .Input({at}) }}"),
                })
                .collect();
            let names: Vec<String> = method
                .inputs
                .iter()
                .map(|it| format!("{} {}", snake(&it.name), it.ty.shown()))
                .collect();
            let mut doc = vec![];
            if !names.is_empty() {
                doc.push(format!("Its inputs are {}", names.join(", ")));
            }
            if !matches!(method.result, Ty::Void) {
                doc.push(format!("Android wants {}", method.result.shown()));
            }
            self.out.push('\n');
            if !doc.is_empty() {
                _ = writeln!(self.out, "/// {}", doc.join(". "));
            }
            _ = writeln!(
                self.out,
                "pub fn {name}(does: ({}) -> os.Does) -> os.Reply {{ os.reply_to(\"{}\", does({})) }}",
                types.join(", "),
                method.key(),
                given.join(", ")
            );
        }
    }

    /// The type of an input in Drip, and the value for the bridge.
    fn takes(&self, ty: &Ty, is_nullable: bool, name: &str) -> (String, String) {
        match ty {
            Ty::Bool => ("bool".into(), format!(".Yes({name})")),
            Ty::Whole(_) => ("int".into(), format!(".Whole({name})")),
            Ty::Part(_) => ("num".into(), format!(".Part({name})")),
            Ty::Text if is_nullable => ("text?".into(), format!("os.maybe({name})")),
            Ty::Text => ("text".into(), format!(".Words({name})")),
            Ty::Array(of) if matches!(**of, Ty::Text) => {
                ("[text]".into(), format!("os.words({name})"))
            }
            Ty::Class(it) if !is_nullable && self.types.contains_key(&**it) => {
                (self.types[&**it].clone(), format!("{name}.it"))
            }
            _ => ("os.Value".into(), name.into()),
        }
    }

    /// The type of what comes back, and how it's made from the call.
    fn gives(&self, ty: &Ty) -> (String, impl Fn(&str) -> String + use<>) {
        let ty = match ty {
            Ty::Class(it) => self.types.get(&**it).cloned(),
            _ => None,
        };
        let shown = ty.clone().unwrap_or("os.Value".into());
        (shown, move |call: &str| match &ty {
            Some(ty) => format!("{ty} {{ it: {call} }}"),
            None => call.into(),
        })
    }
}

/// A name with the version of Android that it needs, when some phones are older.
fn with(name: &str, since: Option<u32>) -> String {
    since.map_or(name.to_string(), |it| format!("{name}@{it}"))
}
