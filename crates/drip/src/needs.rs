//! What a plugin needs from the phone, as its `plugin.drip` says.

use crate::android::{AND, makers};
use crate::app;
use crate::native::shown_part;
use drip_compiler::native::{done, phones};
use drip_compiler::settings::Literal;
use drip_compiler::typed::{App, DeclKind, EffectKind, Id, Type};
use drip_compiler::{Error, Filled, Span, asks_for_parts, filled_in, parts_needed, texts_said};
use drip_release::{Names, Permission, Plugin, asks_user, class_in, holds, outermost};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// Something that a permission is for.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Needs {
    Part(Id, usize),
    /// A native view, such as `maps.Map`.
    View(String),
}

/// The file, which stands beside the folder `native`, and what is in it. Without one, the plugin needs nothing.
pub fn read(native: &Path) -> Result<(PathBuf, Plugin), String> {
    let path = native.with_file_name("plugin.drip");
    if !path.exists() {
        return Ok((path, Plugin::default()));
    }
    let wrong = |why: String| format!("{}: {why}", path.display());
    let bytes = fs::read(&path).map_err(|error| wrong(error.to_string()))?;
    let plugin = Plugin::read(&String::from_utf8_lossy(&bytes)).map_err(wrong)?;
    Ok((path, plugin))
}

/// Where the native code of a plugin is, or would be when it has none. A plugin of a single file has no place for it.
pub fn native(app: &app::App, file: usize) -> Option<PathBuf> {
    // The file of the language isn't one of the app.
    let file = app.files.get(file)?;
    let path = Path::new(&file.path);
    let own = path
        .parent()
        .is_some_and(|folder| folder.ends_with(&file.name));
    own.then(|| path.with_file_name("native"))
}

/// What the scripts may name of Android, when a plugin lets them.
pub struct Android {
    /// The effect that a file needs for it, such as `Os`.
    effect: String,
    pub names: Names,
    /// What the settings of the app allow in all of its files.
    everywhere: Vec<String>,
    /// That and what each file needs. This is the list on the phone.
    pub allowed: Vec<String>,
    /// The classes that the files fill in and for which the plugin has none. `drip native` writes them. See [`whole`].
    pub more: Vec<String>,
}

/// Its own rules, the list of the app, and what its files need.
pub fn names<'f>(
    typed: &App,
    folders: impl Iterator<Item = (&'f usize, &'f PathBuf)>,
) -> Result<Option<Android>, String> {
    for (&file, native) in folders {
        let (path, plugin) = read(native)?;
        let Some(names) = plugin.names else { continue };
        let mut settings = typed.plugin_settings.iter();
        let mine = settings.find(|it| it.file == file && it.name == names.setting);
        let Some(Literal::Text(all)) = mine.map(|it| &it.value) else {
            return Err(format!(
                "{}: the plugin has no setting `{}` that is a text",
                path.display(),
                names.setting
            ));
        };
        let all = all.split(',').map(str::trim).filter(|it| !it.is_empty());
        let everywhere: Vec<String> = all.map(str::to_string).collect();
        if let Some(bad) = everywhere
            .iter()
            .find(|it| *it != "all" && (!it.contains('.') || it.contains([' ', '(', '"', '\\'])))
        {
            return Err(format!(
                "`{bad}` in `settings {} {{ {} }}` isn't a package or a class of Android\n  Fix: write it as in `android.webkit` or `android.content.Intent`, or `all` alone",
                typed.files[file].name, names.setting
            ));
        }
        let needed = parts_needed(typed)
            .into_iter()
            .map(|it| it.text.to_string());
        let all: BTreeSet<String> = everywhere.iter().cloned().chain(needed).collect();
        let allowed = outermost(&all).into_iter().map(str::to_string).collect();
        let mut effects = typed.decls.iter().filter_map(|decl| match &decl.kind {
            DeclKind::Answer { effect, with, .. } if *with == file => Some(&typed.decls[*effect]),
            _ => None,
        });
        // What a file fills in is in the APK also when the app doesn't use it yet. An update can then.
        let more = filled_in(typed);
        let more: BTreeSet<String> = more
            .iter()
            .filter_map(whole)
            .filter(|it| !names.extends.contains(it))
            .collect();
        return Ok(Some(Android {
            more: more.into_iter().collect(),
            effect: effects
                .next()
                .map_or_else(String::new, |it| it.name.clone()),
            names,
            everywhere,
            allowed,
        }));
    }
    Ok(None)
}

impl Android {
    /// The classes in the APK that a script can fill in. See [`whole`].
    pub fn classes(&self) -> impl Iterator<Item = &String> {
        self.names.extends.iter().chain(&self.more)
    }

    /// Each name of Android that a file writes and doesn't need. So a script can't use by mistake what only a plugin should.
    pub fn unsaid(&self, typed: &App) -> Vec<Error> {
        let needed = parts_needed(typed);
        let mut all: Vec<Error> = vec![];
        for filled in filled_in(typed) {
            if let Err((span, message, fix)) = fits(&filled) {
                all.push(Error {
                    code: "E084".into(),
                    file: filled.place.file,
                    span,
                    message,
                    fix: Some(fix),
                    ..Error::default()
                });
            }
        }
        for said in texts_said(typed) {
            let Some(class) = class_in(said.text) else {
                continue;
            };
            let within = |list: &[String]| list.iter().any(|it| holds(it, class));
            let error = |message, fix| Error {
                code: "E084".into(),
                file: said.file,
                span: said.span,
                message,
                fix: Some(fix),
                ..Error::default()
            };
            if within(&self.names.never) {
                all.push(error(
                    format!(
                        "No script may use `{class}`, because it leads around what the app allows"
                    ),
                    "write a plugin with native code for it".into(),
                ));
                continue;
            }
            let mine = needed.iter().filter(|it| it.home == said.home);
            if within(&self.names.always)
                || within(&self.everywhere)
                || self.everywhere.iter().any(|it| it == "all")
                || mine.clone().any(|it| holds(it.text, class))
            {
                continue;
            }
            let outer = class.split('$').next().unwrap_or(class);
            all.push(error(
                format!("This file doesn't say that it uses `{outer}`"),
                format!("write `needs {}(\"{outer}\")` at its top", self.effect),
            ));
        }
        all
    }
}

/// What the APK needs for it, as one text: `android.a.B(int) + android.a.C` for a class with this constructor and an interface besides. None for
/// an interface, which needs nothing.
fn whole(filled: &Filled) -> Option<String> {
    let class = filled.class?;
    let way = &class[class.find('(').unwrap_or(class.len())..];
    let ways = makers(class.strip_suffix(way)?)?;
    ways.contains(&way).then_some(())?;
    let also: BTreeSet<&str> = filled.also.as_ref()?.iter().copied().collect();
    let all: Vec<&str> = [class].into_iter().chain(also).collect();
    Some(all.join(AND))
}

/// Whether Android can make what a script fills in, or else where the mistake is, what it is and what helps.
fn fits(filled: &Filled) -> Result<(), (Span, String, String)> {
    const HIDDEN: &str =
        "Nobody can see which class of Android this is before the app runs, and the APK needs it";
    let place = filled.place.span;
    let Some(whole) = filled.class else {
        let fix = "write its whole name here, such as `type: \"android.webkit.WebViewClient\"`";
        return Err((place, HIDDEN.into(), fix.into()));
    };
    let Some(also) = &filled.also else {
        let fix = "write a list with their whole names, such as `also: [\"java.lang.Runnable\"]`";
        return Err((filled.also_at, HIDDEN.into(), fix.into()));
    };
    let (name, way) = whole.split_at(whole.find('(').unwrap_or(whole.len()));
    let with = filled.with.as_ref();
    let Some(ways) = makers(name) else {
        // An interface, or something that this program doesn't know, such as a class of the app.
        if !way.is_empty() {
            let message = format!("`{name}` isn't a class that an app can make with `{way}`");
            return Err((place, message, "leave out the `( )` for an interface, and write a plugin with native code for another class".into()));
        }
        if with.is_some_and(|it| !it.is_empty()) {
            let message = format!("`{name}` has no constructor that takes anything");
            return Err((filled.with_at, message, "leave out `with`".into()));
        }
        return Ok(());
    };
    if let Some(class) = also.iter().find(|it| makers(it).is_some()) {
        let message =
            format!("`{class}` is a class, and one that extends `{name}` can't extend another");
        return Err((
            filled.also_at,
            message,
            "write only interfaces in `also`".into(),
        ));
    }
    let shown = || {
        let all = ways.iter().filter(|it| !it.is_empty());
        let all: Vec<String> = all.map(|it| format!("`type: \"{name}{it}\"`")).collect();
        all.join(" or ")
    };
    if !ways.contains(&way) {
        let message = match way {
            "" => format!("`{name}` can't be made without inputs"),
            _ => format!("`{name}` has no constructor `{way}`"),
        };
        let fix = match (way, shown()) {
            (_, all) if all.is_empty() => format!("write `type: \"{name}\"`"),
            ("", all) => format!("write which constructor it is, and its inputs in `with`: {all}"),
            (_, all) => format!("write {all}"),
        };
        return Err((place, message, fix));
    }
    let Some(with) = with else { return Ok(()) };
    let takes = way.trim_matches(['(', ')']).split(',');
    let takes: Vec<&str> = takes.filter(|it| !it.is_empty()).collect();
    if with.len() != takes.len() {
        let many = |count: usize| match count {
            0 => "nothing".to_string(),
            1 => "1 input".into(),
            count => format!("{count} inputs"),
        };
        let message = format!(
            "`{whole}` takes {}, and gets {}",
            many(takes.len()),
            many(with.len())
        );
        let fix = match shown() {
            all if takes.is_empty() && !all.is_empty() => {
                format!("write which constructor it is: {all}")
            }
            _ if takes.is_empty() => "leave out `with`".into(),
            _ => format!("write one value in `with` for each of `{way}`"),
        };
        return Err((filled.with_at, message, fix));
    }
    for (at, (case, ty)) in with.iter().zip(&takes).enumerate() {
        if let Some(case) = case.filter(|it| !takes_it(ty, it)) {
            let message = format!(
                "Input {} of `{whole}` is a `{ty}`, and `.{case}` is none",
                at + 1
            );
            return Err((filled.with_at, message, format!("give it a `{ty}`")));
        }
    }
    Ok(())
}

/// Whether an input of Android can take this case of `os.Value`, as `fit` in the plugin does it. Yes when only the phone knows.
fn takes_it(ty: &str, case: &str) -> bool {
    const WHOLE: [&str; 5] = ["int", "long", "short", "byte", "char"];
    let is_plain = WHOLE.contains(&ty) || ["boolean", "float", "double"].contains(&ty);
    match case {
        "Nothing" => !is_plain,
        "Yes" => ty == "boolean" || !is_plain && !is_text(ty),
        "Whole" => ty != "boolean" && !is_text(ty),
        "Part" => ["float", "double"].contains(&ty) || !is_plain && !is_text(ty),
        "Words" | "Secret" => !is_plain,
        "Many" | "Pairs" | "App" | "Here" | "Screen" | "Type" | "Hears" => {
            !is_plain && !is_text(ty)
        }
        _ => true,
    }
}

fn is_text(ty: &str) -> bool {
    matches!(ty, "java.lang.String" | "java.lang.CharSequence")
}

/// The same for an app that is only checked. Nearly none has a plugin that takes names of Android, and then no file is read.
pub fn unsaid(app: &app::App, typed: &App) -> Vec<Error> {
    if !asks_for_parts(typed) {
        return vec![];
    }
    // What is wrong with the native code itself is said when it's built.
    let folders = crate::native::find(app, typed).0.folders;
    match names(typed, folders.iter()) {
        Ok(Some(android)) => android.unsaid(typed),
        _ => vec![],
    }
}

/// What each permission of this plugin is for.
pub fn uses<'p>(
    typed: &App,
    file: usize,
    path: &Path,
    plugin: &'p Plugin,
) -> Result<Vec<(Needs, &'p Permission)>, String> {
    let mut all = vec![];
    for permission in &plugin.permissions {
        for name in &permission.uses {
            let parts = parts(typed, file, name);
            if parts.is_empty() && !could(typed, file, name) {
                return Err(format!(
                    "{}: line {}: the plugin does nothing that is called `{name}`",
                    path.display(),
                    permission.line
                ));
            }
            all.extend(parts.into_iter().map(|it| (it, permission)));
        }
    }
    Ok(all)
}

/// Whether this plugin would do it if the app hadn't picked another one for that effect.
fn could(typed: &App, file: usize, name: &str) -> bool {
    let effect = name.split('.').next().unwrap_or(name);
    typed.decls.iter().any(|decl| match decl.kind {
        DeclKind::Answer {
            effect: id, with, ..
        } if (with, decl.file) == (file, file) => {
            let mut parts = parts_of(typed, id).into_iter();
            typed.decls[id].name == effect
                && typed.doer(id).is_some_and(|it| it.file != file)
                && (name == effect || parts.any(|(id, at)| shown_part(typed, id, at) == name))
        }
        _ => false,
    })
}

/// `Camera.scan`, or `Camera` for all of it, when this plugin does it. Or its native view with this name.
fn parts(typed: &App, file: usize, name: &str) -> Vec<Needs> {
    let (effect, part) = name.split_once('.').unwrap_or((name, ""));
    let mine = done(typed).into_iter();
    let mine = mine.filter(|&(id, doer)| doer == file && typed.decls[id].name == effect);
    let all = mine.flat_map(|(id, _)| parts_of(typed, id));
    let all = all.filter(|&(id, at)| part.is_empty() || shown_part(typed, id, at) == name);
    let is_view = phones(typed)
        .0
        .iter()
        .any(|it| (it.file, &*it.name) == (file, name));
    let view = is_view.then(|| Needs::View(format!("{}.{name}", typed.files[file].name)));
    all.map(|(id, at)| Needs::Part(id, at))
        .chain(view)
        .collect()
}

pub fn parts_of(typed: &App, effect: Id) -> Vec<(Id, usize)> {
    match &typed.decls[effect].kind {
        DeclKind::Effect { calls, .. } => (0..calls.len()).map(|at| (effect, at)).collect(),
        _ => vec![],
    }
}

/// The functions that the user has to allow, with the permissions that Android asks about.
pub fn asked(app: &app::App, typed: &App) -> Result<HashMap<(Id, usize), String>, Vec<String>> {
    let files: BTreeSet<usize> = done(typed).into_iter().map(|it| it.1).collect();
    let mut all: HashMap<(Id, usize), Vec<&str>> = HashMap::new();
    let mut wrong = vec![];
    let mut plugins = vec![];
    for file in files {
        let Some(native) = native(app, file) else {
            continue;
        };
        match read(&native) {
            Ok((path, plugin)) => plugins.push((file, path, plugin)),
            Err(why) => wrong.push(why),
        }
    }
    for (file, path, plugin) in &plugins {
        let uses = match uses(typed, *file, path, plugin) {
            Ok(uses) => uses,
            Err(why) => {
                wrong.push(why);
                continue;
            }
        };
        for (needs, permission) in uses {
            // What a view shows without its permission is up to the view.
            let (Needs::Part(id, at), true) = (needs, asks_user(&permission.name)) else {
                continue;
            };
            let DeclKind::Effect { calls, .. } = &typed.decls[id].kind else {
                continue;
            };
            match &calls[at].kind {
                // Nobody calls an event, so there is no moment to ask.
                EffectKind::Event(_) => {}
                EffectKind::Call {
                    result: Type::OrError(..),
                    ..
                } => {
                    let names = all.entry((id, at)).or_default();
                    if !names.contains(&&*permission.name) {
                        names.push(&permission.name);
                    }
                }
                EffectKind::Call { .. } => wrong.push(format!(
                    "{}: line {}: the user can say no to {}, and `{}` has no way to fail\n  \
                     Fix: write a `!` after its result, or `-> nil!` when it has none",
                    path.display(),
                    permission.line,
                    permission.name,
                    shown_part(typed, id, at)
                )),
            }
        }
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    Ok(all
        .into_iter()
        .map(|(part, names)| (part, names.join(" ")))
        .collect())
}
