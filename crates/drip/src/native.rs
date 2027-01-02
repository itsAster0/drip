//! `drip native`: finds the native code of an app's plugins, and writes the types and interfaces that it's called through.
//! `docs/native.md` says what they look like.

mod each;
mod kotlin;
mod kotlin_check;
mod rust;

use crate::app;
use crate::load;
use crate::release::mark;
use crate::run::{checked, main_of};
pub use drip_compiler::native::shown_part;
use drip_compiler::native::{
    Call, Case, Effect, How, Input, Is, Native, Phone, Ty, View, Zero, answered, done, native,
    phones,
};
use drip_compiler::tree::FnKind;
use drip_compiler::typed::{App, DeclKind, EffectKind, From, Id};
use drip_compiler::{Built, Error, show_place};
use drip_release::Manifest;
pub use each::{conditional_manifests, not_there, xml};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The native code of one app.
pub struct Code {
    /// Each effect with the plugin's file.
    pub kotlin: BTreeMap<Id, usize>,
    pub rust: BTreeMap<Id, usize>,
    /// Each native view, such as `maps.Map`, with its plugin's file.
    pub views: BTreeMap<String, usize>,
    /// The folder `native` of each plugin that has one of these, or a manifest, by its file.
    pub folders: BTreeMap<usize, PathBuf>,
    /// Plugin files whose `plugin.drip` asks for `early: true` (instantiated in `Plugins.begins()`).
    pub early: BTreeSet<usize>,
}

/// `drip native main.drip out/native`, or with the app's own manifest after it
pub fn write(file: &String, to: &str, own: Option<&String>) -> bool {
    let (apps, problems) = load(std::slice::from_ref(file));
    let all = match apps.first().filter(|_| problems.is_empty()) {
        // It has shown the mistakes.
        Some(app) => checked(app)
            .ok_or(vec![])
            .and_then(|typed| write_all(app, &typed, Path::new(to), own.map(Path::new))),
        None => Err(problems),
    };
    match &all {
        Ok(said) => println!("{said}"),
        Err(problems) => problems
            .iter()
            .for_each(|it| crate::paint::err(it.trim_end())),
    }
    all.is_ok()
}

fn write_all(
    app: &app::App,
    typed: &App,
    to: &Path,
    own: Option<&Path>,
) -> Result<String, Vec<String>> {
    // Without the file where the app starts, some of its plugins would be missing in silence.
    main_of(app, typed).map_err(|it| vec![it])?;
    let (code, missing) = find(app, typed);
    let shown = phones(typed).0;
    let look = |effects: Vec<Id>, views: &[Phone]| {
        let found = native(typed, &effects, views);
        found.unwrap_or_else(|_| unreachable!("the check looks at each of them"))
    };
    // Whoever has no code yet needs the interface to write it.
    let of = |all: &BTreeMap<Id, usize>| all.keys().copied().collect::<Vec<_>>();
    let mut kotlin = of(&code.kotlin);
    kotlin.extend(
        answered(typed)
            .into_iter()
            .map(|it| it.0)
            .filter(|id| !code.rust.contains_key(id) && !code.kotlin.contains_key(id)),
    );
    let mut files: Vec<(PathBuf, String)> = vec![];
    let mut each = each::Each::default();
    for (name, text) in kotlin::types(typed, &look(kotlin, &shown), &code) {
        files.push((format!("kotlin/{name}.kt").into(), text));
    }
    if missing.is_empty() {
        let mark = mark(app, typed)?;
        let android = crate::needs::names(typed, code.folders.iter()).map_err(|it| vec![it])?;
        // Its own Kotlin looks here for what it doesn't have itself.
        if let Some(android) = android.as_ref().filter(|it| !it.names.extends.is_empty()) {
            let text = crate::android::more(&android.more, FIRST).map_err(|it| vec![it])?;
            files.push(("kotlin/More.kt".into(), text));
        }
        files.push((
            "kotlin/Plugins.kt".into(),
            kotlin::plugins(
                typed,
                &look(of(&code.kotlin), &shown),
                &code,
                &mark,
                android.as_ref(),
            ),
        ));
        // For the build of the library, which also wants to know which engine this was.
        files.push(("made".into(), format!("{mark}\n{}\n", env!("DRIP_ENGINE"))));
        files.push((
            "rust/plugins.rs".into(),
            rust::plugins(typed, &look(of(&code.rust), &[]), &code).map_err(|it| vec![it])?,
        ));
        let mut all = vec![];
        for folder in code.folders.values() {
            let found = files_in(folder).map_err(|it| vec![it])?;
            all.extend(found.into_iter().filter(|it| {
                it.extension().is_some_and(|it| it == "kt") && each::is_plain(folder, it)
            }));
        }
        each = each::each(typed, &code.folders).map_err(|it| vec![it])?;
        let all: String = all.iter().map(|it| format!("{}\n", it.display())).collect();
        files.push(("kotlin/files".into(), all));
        files.push(("baseline-prof.txt".into(), PROFILE.into()));
        files.push((
            MANIFEST.into(),
            manifest(&code, &each.manifests, own).map_err(|it| vec![it])?,
        ));
    }
    // What an older run wrote for a plugin that is gone would be compiled too.
    for folder in ["kotlin", "rust"] {
        clear(&to.join(folder)).map_err(|it| vec![it])?;
    }
    for (name, text) in &files {
        let path = to.join(name);
        let folder = path.parent().unwrap_or(Path::new(""));
        let written = fs::create_dir_all(folder).and_then(|()| fs::write(&path, text));
        written.map_err(|error| vec![format!("{}: {error}", path.display())])?;
    }
    each.write(to).map_err(|it| vec![it])?;
    if !missing.is_empty() {
        return Err(missing);
    }
    let effects = code.kotlin.len() + code.rust.len();
    Ok(format!(
        "{}: {}, {}",
        to.display(),
        crate::count(effects, "effect"),
        crate::count(code.views.len(), "native view")
    ))
}

/// Takes away only files that begin with [`FIRST`], and the list of them.
fn clear(folder: &Path) -> Result<(), String> {
    let Ok(all) = fs::read_dir(folder) else {
        return Ok(());
    };
    for path in all.filter_map(|it| Some(it.ok()?.path())) {
        let own = fs::read_to_string(&path).is_ok_and(|text| text.starts_with(FIRST));
        if own {
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// The one in the folder `native` of a plugin, and the one that `drip native` puts together for the build of the app.
const MANIFEST: &str = "AndroidManifest.xml";

/// Which code a phone compiles when a store installs the app. Without it the phone does that only after some days, and until then the user waits
/// longer for each new screen. It names all of Drip and of the plugins, because which part a first screen needs differs between apps.
const PROFILE: &str = "\
# `drip native` wrote this file. A change here is lost.
HSPLdrip/**->**(**)**
Ldrip/**;
HSPLplugin/**->**(**)**
Lplugin/**;
";

/// What a plugin puts into the manifest of its app, such as a `service`, with the file that says so.
pub fn manifest_of(native: &Path) -> Result<Option<(PathBuf, Manifest)>, String> {
    let path = native.join(MANIFEST);
    if !path.is_file() {
        return Ok(None);
    }
    let wrong = |why: String| format!("{}: {why}", path.display());
    let bytes = fs::read(&path).map_err(|error| wrong(error.to_string()))?;
    let manifest = Manifest::read_library(&bytes).map_err(wrong)?;
    Ok(Some((path, manifest)))
}

/// All of those in the app's `own` one. Without that, they stand alone, and the build of the app merges them as those of any library.
fn manifest(code: &Code, each: &[(PathBuf, String)], own: Option<&Path>) -> Result<String, String> {
    let mut all = match own {
        Some(path) => {
            fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?
        }
        None => "<!-- `drip native` wrote this file. A change here is lost. -->\n\
                 <manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n  <application>\n  </application>\n</manifest>\n"
            .into(),
    };
    // One that isn't whole yet, such as without its `package`, is for the build of the app.
    let app = Manifest::read(all.as_bytes()).map_or(String::new(), |it| it.app);
    let mut parts = vec![];
    for native in code.folders.values() {
        if let Some((path, _)) = manifest_of(native)? {
            let text = fs::read_to_string(&path).unwrap_or_default();
            parts.push((path, text));
        }
    }
    parts.extend_from_slice(each);
    for (path, mut text) in parts {
        // As Gradle does it. The name of a provider has to be another one in each app.
        if !app.is_empty() {
            text = text.replace("${applicationId}", &app);
        }
        let parts = text.split_once("<application>").and_then(|(start, rest)| {
            let start = start.split_once("<manifest")?.1.split_once('>')?.1;
            Some((start, rest.split_once("</application>")?.0))
        });
        let Some((start, inside)) = parts else {
            let form = "it's `<manifest ..>`, then permissions, and then `<application>` without anything in its tag";
            return Err(format!("{}: {form}", path.display()));
        };
        let whole = own.unwrap_or(&path).display();
        all = into_manifest(&all, start, inside)
            .ok_or(format!("{whole}: there is no `<application>` in it"))?;
    }
    Ok(all)
}

/// Puts `before` in front of the `<application>` of this manifest, without the lines that it has, and `inside` at its end.
fn into_manifest(text: &str, before: &str, inside: &str) -> Option<String> {
    let lines = |text: &str| {
        let lines = text.lines().filter(|it| !it.trim().is_empty());
        lines.map(|it| format!("{it}\n")).collect::<String>()
    };
    let new = before.lines().filter(|it| !text.contains(it.trim()));
    let new = lines(&new.collect::<Vec<_>>().join("\n"));
    let tag = text.find("<application")?;
    let start = text[..tag].rfind('\n').map_or(tag, |it| it + 1);
    // A `>` may also be in a value.
    let mut quote = None;
    let end = text[tag..].char_indices().find(|&(_, c)| {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
        quote.is_none() && c == '>'
    });
    let end = tag + end?.0;
    let (first, tag) = (&text[..start], &text[start..end]);
    let inside = lines(inside);
    Some(match tag.strip_suffix('/') {
        Some(tag) => {
            let tag = tag.trim_end();
            let rest = &text[end + 1..];
            format!("{first}{new}{tag}>\n{inside}  </application>{rest}")
        }
        None => {
            let close = text.rfind("</application>")?;
            let close = text[..close].rfind('\n').map_or(close, |it| it + 1);
            let (body, rest) = (&text[end..close], &text[close..]);
            format!("{first}{new}{tag}{body}{inside}{rest}")
        }
    })
}

/// How each file that this writes begins.
const FIRST: &str = "// `drip native` wrote this file. A change here is lost.\n";

/// Finds the code for each effect that a plugin answers and for each native view, and says what is missing.
pub fn find(app: &app::App, typed: &App) -> (Code, Vec<String>) {
    let (code, mut missing, views) = inspect(app, typed, phones(typed).0, false);
    for error in views {
        if let Some(fix) = error.fix {
            let shown = show_place(&app.shown(), error.file, error.span, &error.message);
            missing.push(format!("{}\n  Fix: {fix}", shown.trim_end()));
        } else {
            missing.push(error.message);
        }
    }
    missing.dedup();
    (code, missing)
}

/// A plugin can be checked on its own before its Android class is written.
pub fn missing_views(app: &app::App, typed: &App) -> Vec<Error> {
    if app.files.iter().all(|file| file.plugin)
        || !app.targets.is_empty() && !app.targets.iter().any(|name| name.starts_with("android-"))
    {
        return vec![];
    }
    let views = phones(typed).0;
    if views.is_empty() && answered(typed).is_empty() {
        return vec![];
    }
    inspect(app, typed, views, true).2
}

fn inspect(
    app: &app::App,
    typed: &App,
    views: Vec<Phone>,
    check_bindings: bool,
) -> (Code, Vec<String>, Vec<Error>) {
    let mut code = Code {
        kotlin: BTreeMap::new(),
        rust: BTreeMap::new(),
        views: BTreeMap::new(),
        folders: BTreeMap::new(),
        early: BTreeSet::new(),
    };
    let mut missing = vec![];
    let mut errors = vec![];
    let mut pending = vec![];
    let mut texts: BTreeMap<usize, Texts> = BTreeMap::new();
    let mut read = |file: usize, does: &str| -> Result<Texts, String> {
        if let Some(texts) = texts.get(&file) {
            return Ok(texts.clone());
        }
        let folder = folder(app, file, does)?;
        let mut found = Texts::default();
        for path in files_in(&folder)? {
            if !each::is_plain(&folder, &path) {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap_or_default();
            if path.extension().is_some_and(|it| it == "kt") {
                found.kotlin.push((path, text));
            } else if path == folder.join("lib.rs") {
                found.rust = text;
            }
        }
        if crate::needs::read(&folder)?.1.early {
            code.early.insert(file);
        }
        code.folders.insert(file, folder);
        texts.insert(file, found.clone());
        Ok(found)
    };
    for (id, file) in answered(typed) {
        let (name, plugin) = (&typed.decls[id].name, &typed.files[file].name);
        let texts = match read(file, "it does the work of an effect") {
            Ok(texts) => texts,
            Err(why) => {
                missing.push(why);
                continue;
            }
        };
        let class = format!("{name}Answer");
        let kotlin = texts
            .kotlin
            .iter()
            .any(|(_, text)| has(text, "class", &class));
        let rust = has(&texts.rust, "struct", &class);
        match (kotlin, rust) {
            (true, false) => {
                _ = code.kotlin.insert(id, file);
                if check_bindings {
                    pending.push((id, name.clone(), class, texts.kotlin.clone()));
                }
            }
            (false, true) => _ = code.rust.insert(id, file),
            (true, true) => missing.push(format!("The plugin `{plugin}` does the effect `{name}` twice, in Kotlin and in Rust")),
            (false, false) => missing.push(format!(
                "The plugin `{plugin}` says `answer {name}`, but there is no code for it in `plugins/{plugin}/native`\n  \
                 Fix: write `class {class}(private val app: App) : plugin.{}.{name}` in {class}.kt, or `pub struct {class}` in lib.rs",
                typed.files[typed.decls[id].file].name
            )),
        }
    }
    for view in views {
        let (name, plugin) = (&view.name, &typed.files[view.file].name);
        let (message, fix) = match read(view.file, "it has a native view") {
            Ok(texts)
                if texts
                    .kotlin
                    .iter()
                    .any(|(_, text)| has(text, "class", name)) =>
            {
                code.views.insert(format!("{plugin}.{name}"), view.file);
                continue;
            }
            Ok(_) => (
                format!("There is no class `{name}` in `plugins/{plugin}/native`"),
                Some(format!(
                    "write `class {name}(app: App) : {name}View` in {name}.kt"
                )),
            ),
            Err(why) => (why, None),
        };
        errors.push(Error {
            file: view.file,
            span: view.span,
            code: "E094".into(),
            warning: false,
            message,
            fix,
            edits: vec![],
            notes: vec![],
        });
    }
    for (id, name, class, kotlin) in pending {
        let found = match native(typed, &[id], &[]) {
            Ok(found) => found,
            Err(_) => continue,
        };
        let Some(effect) = found.effects.first() else {
            continue;
        };
        let methods = kotlin::methods(typed, &found, &code, effect);
        let problems = kotlin_check::check(&methods, &kotlin, &class, &name);
        if problems.is_empty() {
            continue;
        }
        let (file, span) = answer_place(typed, id, code.kotlin[&id]);
        for problem in problems {
            errors.push(Error {
                file,
                span,
                code: "E094".into(),
                warning: false,
                message: problem.message,
                fix: Some(problem.fix),
                edits: vec![],
                notes: vec![],
            });
        }
    }
    // One that works in Drip can still bring something for the manifest, such as a permission that Android gives without a question.
    for (_, file) in done(typed) {
        let folder = crate::needs::native(app, file);
        if let Some(folder) = folder.filter(|it| it.join(MANIFEST).is_file()) {
            code.folders.entry(file).or_insert(folder);
        }
    }
    (code, missing, errors)
}

/// Whether somebody does the work of this effect: the engine, or a plugin.
fn is_answered(typed: &App, effect: Id) -> bool {
    typed.files[typed.decls[effect].file].from == From::Language || typed.doer(effect).is_some()
}

/// Whether [`unanswered`] has to see this part, although no build can do it. An `on` that waits for an event goes out of the
/// module when it can't come, and nobody would hear why it never does.
pub fn never_comes(typed: &App, effect: Id, part: usize) -> bool {
    let DeclKind::Effect { calls, .. } = &typed.decls[effect].kind else {
        return false;
    };
    matches!(calls[part].kind, EffectKind::Event(_)) && !is_answered(typed, effect)
}

/// What a build with all plugins of the app can do.
pub fn can(typed: &App, of: Id, part: usize) -> bool {
    let is_view = matches!(typed.decls[of].kind, DeclKind::View(_));
    is_view || is_answered(typed, of) || never_comes(typed, of, part)
}

/// The places in an app that use an effect or an event of one that nobody answers.
pub fn unanswered(app: &app::App, typed: &App, built: &Built) -> Vec<String> {
    let asks = built
        .asks()
        .into_iter()
        .filter_map(|ask| Some((ask.of?, ask.place)));
    let mut all = vec![];
    for ((effect, part), place) in asks.chain(built.events()).chain(built.screen_needs()) {
        if is_answered(typed, effect) {
            continue;
        }
        let name = &typed.decls[effect].name;
        let why = format!(
            "No plugin does the work of `{}`",
            shown_part(typed, effect, part)
        );
        let shown = show_place(&app.shown(), place.file, place.span, &why);
        let fix = format!("add a plugin that says `answer {name}`");
        all.push(format!("{}\n  Fix: {fix}", shown.trim_end()));
    }
    all.dedup();
    all
}

/// Where the answer to an effect is declared in the plugin, for an error about its Kotlin.
fn answer_place(typed: &App, effect: Id, file: usize) -> (usize, drip_compiler::Span) {
    let found = typed.decls.iter().find_map(|decl| match &decl.kind {
        DeclKind::Answer { effect: of, .. } if *of == effect && decl.file == file => {
            Some((decl.file, decl.span))
        }
        _ => None,
    });
    found.unwrap_or((typed.decls[effect].file, typed.decls[effect].span))
}

#[derive(Default, Clone)]
struct Texts {
    kotlin: Vec<(PathBuf, String)>,
    rust: String,
}

/// Whether these two words stand after each other.
fn has(text: &str, first: &str, second: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let lines = text
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""));
    lines.into_iter().any(|line| {
        let words: Vec<&str> = line
            .split(|c| !is_word(c))
            .filter(|it| !it.is_empty())
            .collect();
        words.windows(2).any(|it| it == [first, second])
    })
}

/// The folder `native` of a plugin, which it needs because of what it does.
fn folder(app: &app::App, file: usize, does: &str) -> Result<PathBuf, String> {
    let (path, name) = (Path::new(&app.files[file].path), &app.files[file].name);
    let folder = path.parent().unwrap_or(Path::new(""));
    let native = folder.join("native");
    if folder.ends_with(name) && native.is_dir() {
        return Ok(native);
    }
    Err(format!(
        "The plugin `{name}` says that {does}, but there is no `plugins/{name}/native` with its code"
    ))
}

/// All files in a folder and in those inside it, in order. What the system adds by itself doesn't count.
pub fn files_in(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let wrong = |error| format!("{}: {error}", folder.display());
    let mut all = vec![];
    for entry in fs::read_dir(folder).map_err(wrong)? {
        let path = entry.map_err(wrong)?.path();
        if path.is_dir() {
            all.extend(files_in(&path)?);
        } else if path.file_name().is_some_and(|name| name != ".DS_Store") {
            all.push(path);
        }
    }
    all.sort();
    Ok(all)
}

/// What is written for the types of one plugin, whatever the language.
struct Group<'n> {
    types: Vec<usize>,
    effects: Vec<&'n Effect>,
    views: Vec<&'n View>,
}

/// Whether the file of this effect also brings words, such as `job`. Then who does the effect gets what the app made with them.
fn has_words(typed: &App, effect: Id) -> bool {
    let file = typed.decls[effect].file;
    let all = typed.decls.iter().filter(|it| it.file == file && it.public);
    all.into_iter()
        .any(|it| matches!(&it.kind, DeclKind::Fn(it) if it.kind == FnKind::Word))
}

/// The types, effects and native views of each plugin.
fn groups<'n>(typed: &App, native: &'n Native) -> BTreeMap<usize, Group<'n>> {
    let mut all: BTreeMap<usize, Group> = BTreeMap::new();
    let new = || Group {
        types: vec![],
        effects: vec![],
        views: vec![],
    };
    for (at, it) in native.types.iter().enumerate() {
        all.entry(typed.decls[it.decl].file)
            .or_insert_with(new)
            .types
            .push(at);
    }
    for it in &native.effects {
        all.entry(typed.decls[it.id].file)
            .or_insert_with(new)
            .effects
            .push(it);
    }
    for it in &native.views {
        all.entry(it.file).or_insert_with(new).views.push(it);
    }
    all
}

/// Whether its code is there before the first event: `Bugs` and `Log`, or any plugin whose `plugin.drip` has `early: true`.
fn is_early(typed: &App, effect: &Effect, code: &Code) -> bool {
    let decl = &typed.decls[effect.id];
    let language =
        typed.files[decl.file].from == From::Language && ["Bugs", "Log"].contains(&&*decl.name);
    let file = code
        .kotlin
        .get(&effect.id)
        .or_else(|| code.rust.get(&effect.id));
    language || file.is_some_and(|file| code.early.contains(file))
}

/// The names of the values of a case. One without a name gets one.
fn names_of(case: &Case) -> Vec<String> {
    let many = case.1.len() > 1;
    let names = case
        .1
        .iter()
        .enumerate()
        .map(|(at, value)| match (&*value.0, many) {
            ("", false) => "value".into(),
            ("", true) => format!("value{}", at + 1),
            (name, _) => name.to_string(),
        });
    names.collect()
}

/// A name that means something else in the other language, or for the interface itself, gets `_`.
fn free(name: &str, taken: &[&str]) -> String {
    if taken.contains(&name) {
        format!("{name}_")
    } else {
        name.into()
    }
}

/// The places of a value among the slots of an `enum`, for the code.
fn places(all: &[u16]) -> String {
    all.iter().map(|it| format!(", {it}")).collect()
}

/// Everything that is called something in this plugin, so that nothing of the language has to give way to it.
fn taken(typed: &App, file: usize, code: &Code) -> BTreeSet<String> {
    let decls = typed
        .decls
        .iter()
        .filter(|it| it.file == file)
        .map(|it| it.name.clone());
    let views = code.views.iter().filter(|it| *it.1 == file);
    decls
        .chain(views.filter_map(|it| Some(it.0.split_once('.')?.1.to_string())))
        .collect()
}
