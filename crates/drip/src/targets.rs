//! What an app is built for: `targets` in `app.drip`, or `drip build --target`.

use crate::app::App;
use crate::count;
use crate::lists::phone_name;
use crate::native::{self, shown_part};
use crate::needs;
use crate::paint;
use crate::release::folder_of;
use crate::run::{built_for_phone, only, typed_for_phone_with};
use drip_compiler::native::phones;
use drip_compiler::typed::{self, DeclKind, From, Id};
use drip_compiler::{KNOWN_TARGETS, Spot, show_place};
use drip_release::Plugin;
use std::collections::HashMap;
use std::path::Path;

/// The targets that can be built, each with the folder that Android looks for its library in.
const BUILT: [(&str, &str); 3] = [
    ("android-arm64", "arm64-v8a"),
    ("android-x86", "x86_64"),
    ("android-arm32", "armeabi-v7a"),
];
/// Those of an app that lists none. Old phones make every download larger, or need an APK of their own, so an app asks for them.
const USUAL: [&str; 2] = ["android-arm64", "android-x86"];

/// The target whose library is in this folder of an APK.
pub fn of_folder(name: &str) -> Option<&'static str> {
    BUILT.iter().find(|it| it.1 == name).map(|it| it.0)
}

/// For the shell.
pub fn names() -> impl Iterator<Item = &'static str> {
    BUILT.iter().map(|it| it.0)
}

fn target(name: &str) -> Result<&'static str, String> {
    match BUILT.iter().find(|it| it.0 == name) {
        Some(it) => Ok(it.0),
        None if KNOWN_TARGETS.contains(&name) => {
            Err(format!("The target `{name}` can't be built yet"))
        }
        None => Err(format!(
            "Unknown target `{name}`\n  Fix: use one of: {}",
            KNOWN_TARGETS.join(", ")
        )),
    }
}

/// The targets that the app lists, or else the usual ones.
fn wanted(app: &App) -> Result<Vec<&'static str>, Vec<String>> {
    let mut all = vec![];
    let mut errors = vec![];
    for name in &app.targets {
        match target(name) {
            // `app.drip` lists it, and another file of the app too.
            Ok(target) if all.contains(&target) => {
                errors.push(format!("The target `{name}` is listed twice"));
            }
            Ok(target) => all.push(target),
            Err(why) => errors.push(why),
        }
    }
    if app.targets.is_empty() {
        all.extend(USUAL);
    }
    if errors.is_empty() {
        Ok(all)
    } else {
        Err(errors)
    }
}

/// Reads `plugin.drip` for each plugin file of the app that has a folder of its own.
fn plugins_of(app: &App) -> Result<HashMap<usize, Plugin>, Vec<String>> {
    let mut all = HashMap::new();
    let mut errors = vec![];
    for (file, entry) in app.files.iter().enumerate() {
        if !entry.plugin {
            continue;
        }
        let path = Path::new(&entry.path);
        if !path
            .parent()
            .is_some_and(|folder| folder.ends_with(&entry.name))
        {
            continue;
        }
        match needs::read(&path.with_file_name("native")) {
            Ok((_, plugin)) => {
                all.insert(file, plugin);
            }
            Err(why) => errors.push(why),
        }
    }
    if errors.is_empty() {
        Ok(all)
    } else {
        Err(errors)
    }
}

/// One release goes to all targets of the app, with one list of what its builds can do. So every plugin has to run on each of them, or a phone
/// would get scripts that ask for what isn't there.
pub fn one_release(app: &App) -> Result<(), Vec<String>> {
    let plugins = plugins_of(app)?;
    let mut problems = vec![];
    for target in wanted(app)? {
        let missing = plugins.iter().filter(|it| !it.1.runs_on(target));
        problems.extend(missing.map(|(file, _)| {
            format!(
                "The plugin `{}` doesn't run on `{}`, and a release is for all targets of the app\n  \
                 Fix: write `targets` in app.drip without `{1}`, or take the plugin out",
                app.files[*file].name,
                target
            )
        }));
    }
    problems.sort();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Checks and compiles the app for `target`, and gives the module with its lines.
fn build_one(
    app: &App,
    typed: &typed::App,
    main: Id,
    plugins: &HashMap<usize, Plugin>,
    target: &str,
) -> Result<(Vec<u8>, Vec<u8>), Vec<String>> {
    let phones = phones(typed).0;
    // A plugin of a single file has no `plugin.drip`, and runs everywhere.
    let runs = |file: usize| {
        let plugin = plugins.get(&file);
        plugin.is_none_or(|it| it.runs_on(target))
    };
    let has = |of: Id, part: usize| {
        if matches!(typed.decls[of].kind, DeclKind::View(_)) {
            let mut all = phones.iter().filter(|it| it.decl == of);
            return all.all(|it| runs(it.file));
        }
        typed.files[typed.decls[of].file].from == From::Language
            || typed.answer_of(of, part).is_some()
            || typed.doer(of).is_some_and(|doer| runs(doer.file))
            || native::never_comes(typed, of, part)
    };
    let sounds = crate::assets::sounds(&app.folder)?;
    let has_asset = |path: &str| {
        if path.starts_with("sounds/") {
            sounds.contains_key(path)
        } else {
            app.folder.join(path).is_file()
        }
    };
    let built = built_for_phone(app, typed, main, &has, &has_asset).ok_or(vec![])?;
    for used in built.assets() {
        if used.kind == drip_compiler::AssetKind::Sound
            && let Some(name) = used.name
            && !sounds.contains_key(&used.kind.path(&name))
        {
            let path = used.kind.path(&name);
            return Err(vec![format!(
                "There is no `{path}`. Fix: {}",
                crate::assets::fix(&app.folder, &path)
            )]);
        }
    }
    let shown = app.shown();
    let report = |what: &str, name: &str, place: Spot| {
        let why = format!("{what} isn't there on `{target}`");
        let shown = show_place(&shown, place.file, place.span, &why);
        format!(
            "{}\n  Fix: write `if has {name} {{ .. }} else {{ .. }}` around it",
            shown.trim_end()
        )
    };
    let asks = built.asks().into_iter();
    let asks = asks.filter_map(|ask| Some((ask.of?, ask.place)));
    let parts = asks.chain(built.screen_needs()).chain(built.events());
    let mut missing: Vec<String> = parts
        .filter(|((effect, part), _)| !has(*effect, *part))
        .map(|((effect, part), place)| {
            let name = shown_part(typed, effect, part);
            report(&format!("`{name}`"), &name, place)
        })
        .collect();
    for (view, place) in built.phones() {
        let of = |it: &&_| phone_name(typed, it) == view;
        if phones.iter().find(of).is_some_and(|it| !runs(it.file)) {
            missing.push(report(&format!("The native view `{view}`"), view, place));
        }
    }
    if !missing.is_empty() {
        missing.dedup();
        return Err(missing);
    }
    let lines = built.lines(&shown).encode();
    Ok((drip_code::encode(&built.module), lines))
}

/// `drip build app.drip out/app [--target <name>]`: the modules that phones run, for trying the app. Targets that can do the same get one
/// together. Next to each is a file for `drip bug`, which stays on this computer because the sources are in it.
pub fn build(file: &String, to: &str, only: Option<&str>, deny_missing: bool) -> bool {
    let done = build_all(file, to, only, deny_missing);
    // The build of an app from `drip new` puts the module into an APK, and does this step too.
    if done.is_ok() && folder_of(file).join("android/build").is_file() {
        paint::next(&[("mise run apk", "builds app.apk with it, to try on a phone")]);
    }
    if let Err(errors) = &done {
        errors.iter().for_each(paint::err);
    }
    done.is_ok()
}

/// `drip build marks.drip out/marks --export read_marks`: builds a pure module exporting named `pub fn`s.
pub fn build_exports(
    file: &String,
    to: &str,
    exports: &[String],
    only_target: Option<&str>,
    deny_missing: bool,
) -> bool {
    let done = build_exports_all(file, to, exports, only_target, deny_missing);
    if let Err(errors) = &done {
        errors.iter().for_each(paint::err);
    }
    done.is_ok()
}

fn build_exports_all(
    file: &String,
    to: &str,
    exports: &[String],
    only_target: Option<&str>,
    deny_missing: bool,
) -> Result<(), Vec<String>> {
    let one = |why| vec![why];
    if only_target.is_some() {
        return Err(one(
            "`--export` can't be combined with `--target` (exported pure modules are target-independent)".into(),
        ));
    }
    let app = &only(file).ok_or(vec![])?;
    let typed =
        crate::run::checked_with(app, drip_compiler::environment::Mode::Build, deny_missing)
            .ok_or(vec![])?;

    let mut ids = Vec::with_capacity(exports.len());
    let mut errors = Vec::new();
    for req in exports {
        let found = if req.contains('.') {
            typed.decls.iter().enumerate().find_map(|(id, decl)| {
                (typed.files[decl.file].from != From::Language && typed.path(id) == *req)
                    .then_some(id)
            })
        } else {
            typed
                .decls
                .iter()
                .enumerate()
                .find_map(|(id, decl)| (decl.file == 0 && decl.name == *req).then_some(id))
        };
        match found {
            Some(id) => ids.push(id),
            None => errors.push(format!(
                "There is no `{req}` to export\n  Fix: name a `pub fn` in {} or a loaded file such as `marks.read_marks`",
                app.files[0].path
            )),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let built = drip_compiler::build_exports(&typed, &ids).map_err(|errs| {
        errs.iter()
            .map(|err| crate::older::shown(app, err).trim_end().to_string())
            .collect::<Vec<_>>()
    })?;
    let shown = app.shown();
    let bytes = drip_code::encode(&built.module);
    let lines = built.lines(&shown).encode();
    let size = count(bytes.len(), "byte");
    write_module(to, &(bytes, lines)).map_err(one)?;
    let names: Vec<&str> = built
        .module
        .exports
        .iter()
        .map(|it| it.name.as_str())
        .collect();
    println!("{to}: {size} ({})", names.join(", "));
    Ok(())
}

/// Mistakes in the app are shown already, and then the list is empty.
fn build_all(
    file: &String,
    to: &str,
    chosen: Option<&str>,
    deny_missing: bool,
) -> Result<(), Vec<String>> {
    let one = |why| vec![why];
    let chosen = chosen.map(target).transpose().map_err(one)?;
    let app = &only(file).ok_or(vec![])?;
    let (typed, main) = typed_for_phone_with(app, deny_missing).ok_or(vec![])?;
    let all = chosen.map_or_else(|| wanted(app), |target| Ok(vec![target]))?;
    let plugins = plugins_of(app)?;
    let build =
        |&target: &&'static str| Ok((target, build_one(app, &typed, main, &plugins, target)?));
    let built: Vec<_> = all.iter().map(build).collect::<Result<_, Vec<String>>>()?;
    let (_, first) = &built[0];
    if built.iter().all(|(_, it)| it.0 == first.0) {
        write_module(to, first).map_err(one)?;
        let names: Vec<&str> = built.iter().map(|it| it.0).collect();
        let size = count(first.0.len(), "byte");
        // Whoever listed targets wants to see that all are done.
        if app.targets.is_empty() || names.len() == 1 {
            println!("{to}: {size}");
        } else {
            println!("{to}: {size} ({})", names.join(", "));
        }
        return Ok(());
    }
    for (target, one_built) in &built {
        let to = format!("{to}-{target}");
        write_module(&to, one_built).map_err(one)?;
        println!("{to}: {}", count(one_built.0.len(), "byte"));
    }
    Ok(())
}

fn write_module(to: &str, (module, lines): &(Vec<u8>, Vec<u8>)) -> Result<(), String> {
    let path = Path::new(to);
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))
        .and_then(|()| std::fs::write(path, module))
        .and_then(|()| std::fs::write(path.with_added_extension("lines"), lines))
        .map_err(|error| format!("{to}: {error}"))
}
