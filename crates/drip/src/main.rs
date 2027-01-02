//! The `drip` command.

mod android;
mod app;
mod assets;
mod built;
mod channel;
mod cli;
mod complete;
mod costs;
mod counts;
mod curl;
mod diff;
mod explain;
mod guard;
mod guide;
mod image_size;
mod json;
mod lists;
mod live;
mod look;
mod lsp;
mod maker;
mod native;
mod needs;
mod new;
mod older;
mod others;
mod paint;
mod partial;
mod patches;
mod plugin;
mod preview;
mod qr;
mod release;
mod replay;
mod rollback;
mod run;
mod seen;
mod send;
mod server;
mod sim;
mod switch;
mod sync;
mod targets;
mod texts;
mod time;
mod ui;
mod words;

use app::App;
use cli::{Command, Place};
use drip_compiler::environment::{self, Mode};
use drip_compiler::{Error, format};
use std::process::ExitCode;
use std::time::Instant;

/// More errors than this at once help nobody.
const SHOWN: usize = 20;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|it| it.to_string_lossy().into_owned())
        .collect();
    match args.split_first() {
        None => {
            anstream::eprint!("{}", cli::overview());
            return ExitCode::from(2);
        }
        // Only the scripts of `drip completions` ask this. Whatever goes wrong, nobody wants to read it while writing a line.
        Some((first, rest)) if first == "__complete" => {
            print!("{}", complete::answer(rest).unwrap_or_default());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let command = cli::read();
    let app = command.app().map(String::from);
    let done = run(command);
    if let Some(file) = app {
        older::hint(&file);
    }
    done
}

fn run(command: Command) -> ExitCode {
    let good = match command {
        Command::New(asked) => new::new(&asked),
        Command::Plugin(asked) => plugin::command(&asked),
        Command::Guide { topic } => return print(guide::page(topic.as_deref())),
        Command::Explain { code } => {
            return print(explain::explain(&code).map(|it| paint::marked(&it)));
        }
        Command::Help { command } => return cli::help(command.as_deref()),
        Command::Completions { shell } => {
            print!("{}", complete::script(shell));
            true
        }
        Command::Check(it) if it.ui => ui::check(&it.all.files, it.json),
        Command::Check(it) => check(&it.all.files, it.json, it.texts, it.strict.on()),
        Command::Fix(it) => fix(&it.files),
        Command::Fmt { all, check } => fmt_all(&all.files, check),
        Command::Docs { name, json } => docs(&name, json),
        Command::Expand { app, function } => {
            expand(&app.file, function.as_deref().unwrap_or_default())
        }
        Command::Texts {
            app,
            languages,
            export,
            import,
        } => texts::texts(&app.file, &languages, export.as_deref(), import.as_deref()),
        Command::Test { files } => run::test(&files),
        Command::Show(it) => run::show(&it.app.file, it.test.as_ref()),
        Command::Run(app) => run::run(&app.file),
        Command::Sim(it) => sim::command(&it),
        Command::Look(it) => look::command(&it),
        Command::Profile(it) => run::profile(&it.app.file, it.test.as_ref()),
        Command::Replay {
            recording,
            app,
            step,
            test,
        } => replay::replay(&recording, &app.file, step, test),
        Command::Bug { file, report } => run::bug(&file, &report),
        Command::Settings(app) => settings(&app.file),
        Command::Env { app, example } => env_command(&app.file, example),
        Command::Build {
            app,
            to,
            target,
            exports,
            strict,
        } => {
            if exports.is_empty() {
                targets::build(&app.file, &to, target.as_deref(), strict.on())
            } else {
                targets::build_exports(&app.file, &to, &exports, target.as_deref(), strict.on())
            }
        }
        Command::Native { app, to, manifest } => native::write(&app.file, &to, manifest.as_ref()),
        Command::Android {
            classes,
            to,
            file,
            sdk,
            jars,
            extend,
            list,
        } => {
            let out = match (extend, &file) {
                _ if list => android::Out::List,
                (true, _) => android::Out::Kotlin,
                (false, Some(name)) => android::Out::File(name),
                (false, None) => android::Out::Files,
            };
            android::command(&classes, &to, sdk.as_deref(), &jars, out)
        }
        Command::Keys(it) => release::keys(it),
        Command::Release(it) => release::command(it),
        Command::Preview(it) => preview::command(it),
        Command::Built { app, files } => built::built(&app.app.file, &app.manifest, &files),
        Command::Rollback(it) => rollback::command(it),
        Command::Sync(it) => sync::command(it),
        Command::Channel(it) => channel::command(&it),
        Command::Switch(it) => switch::command(&it),
        Command::Counts(it) => counts::command(it),
        Command::At { place, json } => question(&place, json),
        Command::Lsp => lsp::serve(),
    };
    match good {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}

/// Prints a page. A question for one that doesn't exist ends with 2, as any other that can't be read.
fn print(page: Result<String, String>) -> ExitCode {
    match page {
        Ok(page) => {
            paint::page(&page);
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprint!("{message}");
            ExitCode::from(2)
        }
    }
}

fn fmt_all(files: &[String], only_check: bool) -> bool {
    let mut good = true;
    for file in files {
        good &= match std::fs::read_to_string(file) {
            Ok(source) => fmt(file, &source, only_check),
            Err(error) => {
                eprintln!("{file}: {error}");
                false
            }
        };
    }
    good
}

fn fmt(file: &str, source: &str, only_check: bool) -> bool {
    let formatted = match format(source) {
        Ok(formatted) => formatted,
        Err(errors) => {
            show(file, source, &errors);
            return false;
        }
    };
    if formatted == source {
        return true;
    }
    if only_check {
        println!("{file} isn't formatted");
        return false;
    }
    match std::fs::write(file, formatted) {
        Ok(()) => println!("Formatted {file}"),
        Err(error) => {
            eprintln!("{file}: {error}");
            return false;
        }
    }
    true
}

fn show(file: &str, source: &str, errors: &[Error]) {
    for error in errors.iter().take(SHOWN) {
        // The settings of a plugin are in a language of their own.
        if !file.ends_with("plugin.drip") {
            older::note(error, source, |_| false);
        }
        paint::err(error.show(file, source));
    }
    if errors.len() > SHOWN {
        eprintln!("{file}: and {} more", errors.len() - SHOWN);
    }
}

/// The apps of these files, and what couldn't be read.
fn load(files: &[String]) -> (Vec<App>, Vec<String>) {
    app::load(&files.iter().collect::<Vec<_>>())
}

/// Reads the apps, and says which files it couldn't read.
fn read_apps(files: &[String]) -> (Vec<App>, bool) {
    let (apps, problems) = load(files);
    for problem in &problems {
        paint::err(problem);
    }
    (apps, problems.is_empty())
}

fn check(files: &[String], as_json: bool, texts: bool, deny_missing: bool) -> bool {
    let began = Instant::now();
    let (apps, mut good) = read_apps(files);
    let mut messages = vec![];
    let mut warnings = 0;
    for app in &apps {
        let (typed, mut errors) = app.check_with(Mode::Build, deny_missing);
        if let Some(typed) = typed {
            if texts {
                errors.extend(drip_compiler::untranslated(&typed));
            }
            errors.extend(app.more(&typed));
            errors.extend(native::missing_views(app, &typed));
        }
        for error in &errors {
            good &= error.warning;
            warnings += usize::from(error.warning);
            let message = if as_json {
                json::message(error, &app.shown_for(error))
            } else {
                older::shown(app, error)
            };
            messages.push((error.warning, message));
        }
    }
    // Many warnings must not hide a mistake.
    messages.sort_by_key(|it| it.0);
    let messages: Vec<String> = messages.into_iter().map(|it| it.1).collect();
    if as_json {
        println!("{}", json::messages(good, &messages));
        return good;
    }
    // All of it goes to one place, so nobody sees "1 warning" without the warning.
    for message in messages.iter().take(SHOWN) {
        paint::out(message);
    }
    if messages.len() > SHOWN {
        println!("And {} more", messages.len() - SHOWN);
    }
    if good {
        let files = count(apps.iter().map(|app| app.files.len()).sum(), "file");
        let mut checked = format!("{files} checked");
        // Nobody gave these, so their names say where the number comes from.
        let also: Vec<_> = apps
            .iter()
            .flat_map(|app| &app.files[app.given..])
            .collect();
        if (1..=3).contains(&also.len()) {
            let names: Vec<_> = also.iter().map(|file| file.path.as_str()).collect();
            checked += &format!(" (also {})", names.join(", "));
        }
        match warnings {
            0 => anstream::println!(
                "{checked}, {}{}",
                paint::paint(paint::GOOD, "no mistakes"),
                paint::took(began)
            ),
            _ => anstream::println!(
                "{checked}, {}{}",
                paint::paint(paint::WARN, count(warnings, "warning")),
                paint::took(began)
            ),
        }
    }
    good
}

fn fix(files: &[String]) -> bool {
    let (apps, mut good) = read_apps(files);
    let mut left = 0;
    for mut app in apps {
        let texts = match app.fixed(&app::Open::new()) {
            Ok(texts) => texts,
            Err(why) => {
                eprintln!("{why}");
                good = false;
                continue;
            }
        };
        for (file, text) in app.files.iter_mut().zip(texts) {
            if file.text == text {
                continue;
            }
            match std::fs::write(&file.path, &text) {
                Ok(()) => println!("Changed {}", file.path),
                Err(error) => {
                    eprintln!("{}: {error}", file.path);
                    good = false;
                }
            }
            file.text = text;
        }
        let (_, errors) = app.check();
        left += errors.iter().filter(|error| !error.warning).count();
    }
    match left {
        0 if good => println!("No mistakes left"),
        0 => {}
        _ => println!("{} left, which `drip check` shows", count(left, "mistake")),
    }
    good && left == 0
}

fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// `drip docs Error`: what the language has under this name, or where the guide has it.
fn built_in(name: &str, as_json: bool) -> bool {
    // `Clock.now` is in what `Clock` shows.
    let first = name.split('.').next().unwrap_or(name);
    if let Some(docs) = drip_compiler::built_in(first) {
        if as_json {
            println!("{}", json::docs(&docs));
        } else {
            print!("{}", docs.show());
            let view = docs.offers.iter().any(|it| it.kind == "view");
            if let Some(topic) = guide::topic_of(first, view) {
                println!("\n`drip guide {topic}` says more");
            }
        }
        return true;
    }
    eprintln!("There is no `{name}.drip` here, and none in `plugins`");
    if let Some(found) = guide::find(name) {
        eprint!("\n{found}");
    }
    false
}

/// `drip docs stops.drip`, or `drip docs http` for `http.drip` here or in `plugins`.
fn docs(name: &str, as_json: bool) -> bool {
    let app = if name.ends_with(".drip") {
        let Some(app) = run::only(&name.to_string()) else {
            return false;
        };
        app
    } else {
        match app::named(name) {
            Ok(Some(app)) => app,
            Ok(None) => return built_in(name, as_json),
            Err(why) => {
                eprintln!("{why}");
                return false;
            }
        }
    };
    let docs = match environment::with_inputs(app.env_inputs(Mode::Build, false), || {
        drip_compiler::docs(&app.sources(), 0)
    }) {
        Ok(docs) => docs,
        Err(errors) => {
            show(&app.files[0].path, &app.files[0].text, &errors);
            return false;
        }
    };
    if as_json {
        println!("{}", json::docs(&docs));
    } else {
        print!("{}", docs.show());
    }
    true
}

/// `drip expand app.drip 'json.decode<Mark>'`: the code that was made for this type. Without the type it's all that was made for
/// `json.decode`, and without a name everything. For `use form.of(Outing) as outing` the name is `outing`. It's there also when it has a mistake.
fn expand(file: &String, name: &str) -> bool {
    let (apps, good) = read_apps(std::slice::from_ref(file));
    let Some(app) = apps.first().filter(|_| good) else {
        return false;
    };
    let good = run::checked(app).is_some();
    let made = app.made.get().map_or(&[][..], |all| all);
    // `Mark` is enough for `trial.Mark`.
    let short = |name: &str| {
        let words = name.split_inclusive(|c: char| !c.is_alphanumeric() && !"_.".contains(c));
        words
            .map(|word| word.rsplit_once('.').map_or(word, |it| it.1))
            .collect::<String>()
    };
    let is_it = |it: &&drip_compiler::Written| {
        let of = it.name.split('<').next().unwrap_or("");
        let given = name.split('<').next().unwrap_or("");
        name.is_empty()
            || it.name == name
            // The `outing` of `use form.of(Outing) as outing` in this file.
            || it.used_as.iter().any(|(file, used)| *file == 0 && used == name)
            || of == name
            || of == given && short(&it.name[of.len()..]) == name[given.len()..]
    };
    let found: Vec<_> = made.iter().filter(is_it).collect();
    for (at, it) in found.iter().enumerate() {
        let line = if at > 0 { "\n" } else { "" };
        print!("{line}// {}\n{}", it.name, it.text);
    }
    if found.is_empty() && good {
        let all: Vec<String> = made.iter().map(|it| format!("  {}\n", it.name)).collect();
        match (name, all.is_empty()) {
            (_, true) => eprintln!("Nothing in this app is made from a type"),
            _ => eprint!("Nothing was made for `{name}`. There is\n{}", all.concat()),
        }
        return false;
    }
    good
}

/// `drip at stops.drip:12:7`
fn question(place: &Place, as_json: bool) -> bool {
    let Place { file, line, column } = place;
    let (apps, good) = read_apps(std::slice::from_ref(file));
    let Some(app) = apps.first().filter(|_| good) else {
        return false;
    };
    let Some(byte) = byte_of(&app.files[0].text, *line, *column) else {
        eprintln!("{file} has no line {line} with a column {column}");
        return false;
    };
    let Some(place) = environment::with_inputs(app.env_inputs(Mode::Build, false), || {
        drip_compiler::at(&app.sources(), 0, byte, &maker::run)
    }) else {
        eprintln!("No value can stand there");
        return false;
    };
    if as_json {
        println!("{}", json::question(&place));
        return true;
    }
    println!("Wants: {}", place.wants.as_deref().unwrap_or("anything"));
    let may = |may: bool| if may { "yes" } else { "no" };
    let (pause, change) = (may(place.may_pause), may(place.may_change));
    println!("May pause: {pause}. May change state: {change}");
    if let Some(why) = &place.why {
        println!("Because {why}");
    }
    for it in &place.names {
        println!("  {}: {} ({})", it.name, it.ty, it.kind);
    }
    true
}

/// Both are counted from 1. The end of a line is a place too.
fn byte_of(text: &str, line: usize, column: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 1..line {
        start += text[start..].find('\n')? + 1;
    }
    let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
    let before = column.checked_sub(1).filter(|_| line > 0)?;
    let mut places = text[start..end].char_indices().map(|(at, _)| start + at);
    places.nth(before).or_else(|| {
        let length = text[start..end].chars().count();
        (length == before).then_some(end)
    })
}

fn settings(file: &String) -> bool {
    use drip_compiler::settings::display;
    let Some(app) = run::only(file) else {
        return false;
    };
    let Some(typed) = run::checked(&app) else {
        return false;
    };
    for (key, n, low, high) in typed.settings.fields() {
        let source = typed.set_at.get(key).map_or_else(
            || "default".to_owned(),
            |&(at, span)| {
                let f = &app.files[at];
                format!("{}:{}", f.path, drip_compiler::place(&f.text, span.start).0)
            },
        );
        println!(
            "{key} {}  ({source}, {} to {})  {}",
            display(key, n),
            display(key, low),
            display(key, high),
            drip_compiler::settings::help(key)
        );
    }
    for setting in typed.plugin_settings {
        let source = setting.origin.map_or_else(
            || "default".to_owned(),
            |(file, span)| {
                let f = &app.files[file];
                format!("{}:{}", f.path, drip_compiler::place(&f.text, span.start).0)
            },
        );
        let range = setting.range();
        println!(
            "{}.{} {}  ({source}, {range})  {}",
            app.files[setting.file].name, setting.name, setting.shown, setting.doc
        );
    }
    true
}

fn env_command(file: &String, example: bool) -> bool {
    let Some(app) = run::only(file) else {
        return false;
    };
    let (entries, dotenv_errors, _) = app.env_entries(Mode::Build, false);
    if !dotenv_errors.is_empty() {
        for err in dotenv_errors {
            eprintln!("{err}");
        }
        return false;
    }
    if example {
        let mut out = String::new();
        for entry in &entries {
            if let Some(doc) = &entry.doc {
                for line in doc.lines() {
                    out += &format!("# {}\n", line.trim());
                }
            }
            let note = if entry.has_default {
                format!("{}, has default", entry.ty)
            } else if entry.optional {
                format!("{}, optional", entry.ty)
            } else {
                entry.ty.clone()
            };
            out += &format!("# {note}\n{}=\n", entry.name);
        }
        let path = app.folder.join(".env.example");
        if let Err(error) = std::fs::write(&path, out) {
            eprintln!("{}: {error}", path.display());
            return false;
        }
        println!("Wrote {}", path.display());
        return true;
    }
    if entries.is_empty() {
        println!("No environment names");
        return true;
    }
    for entry in &entries {
        println!("{}: {}  ({})", entry.name, entry.ty, entry.origin);
    }
    true
}
