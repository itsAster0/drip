//! The `drip` command.

mod app;
mod built;
mod channel;
mod costs;
mod explain;
mod guide;
mod json;
mod lists;
mod live;
mod look;
mod lsp;
mod maker;
mod native;
mod needs;
mod others;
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
mod ui;

use app::{App, load};
use drip_compiler::environment::{self, Mode};
use drip_compiler::{Error, NOT_YET, format};
use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "\
drip settings <app.drip>                   Lists limits, ranges and where each is set
drip env <app.drip> [--example]            Lists build-time environment names, types and origins without values. With --example writes .env.example
drip fmt <files> [--check]                 Formats files. With --check it only says which ones it would change
drip check <files> [--json] [--texts] [--error W09]
                                           Finds mistakes in files and in those they use. With --texts also what has no `tr`.
                                           Ends with 0 when there are only warnings
drip check <files> --ui [--json]           Draws each screen that the tests open on other phones, with large letters, in the dark and in each language,
                                           and finds what nobody can read, tap or hear there. `ui.txt` next to the app has its settings
drip fix <files>                           Makes the changes that have only one right answer
drip run <file>                            Calls the `main` of a file and prints what it gives
drip test <files>                          Runs the tests of files
drip sim <file> [test] [--seed <n>] [--runs <n>] [--time <dur>] [--replay <dir>] [--json]
                                           Runs an app's tests in many other orders to find timing, order and restart bugs.
                                           `sim.txt` next to the app holds optional settings
drip show <file> [test]                    Shows the screen of an app as text: what its `main` opens, or what a test has open at its end.
                                           A part of the test's name is enough
drip look network|screen|theme <file> [test] [--from <recording> [--step <n>]] [--set <name>=<value>] [--long <n>] [--json]
                                           Looks into a running app: what it asked for and what came back, why a part of the screen can't be seen
                                           and what was drawn again, or who says what a colour is. With --from it's a recording of `Replay`
drip profile <file> [test]                 Says what each step of a test takes, what it draws and fetches and why, and what each line takes
drip build <file> <module> [--target <t>] [--error W09]
                                           Makes the module of an app, to try it on a phone. With --target only for one target
drip native <file> <folder> [manifest]     Writes the types and interfaces for the native code of an app's plugins, and its manifest with theirs
drip texts <app.drip> [languages]          Adds what isn't translated yet to the files in `texts`, or begins one, as with `hi`
drip replay <file> <app.drip> [step]       Goes through what a user did, from the text that `Replay` wrote down on a phone, and says from where this app
                                           does something else. With a step it shows the screen after it. With --test it writes all of it as a test
drip bug <file of lines or release> <report>
                                           Shows the line of a bug on a phone. A release is `@`, `@-1` for the good one before it, or `42.7`
drip at <file>:<line>:<column> [--json]    What can stand there: the type, the names that fit, and whether it may pause
drip lsp                                   Answers an editor over standard input and output
drip docs <file, plugin or name> [--json]  What a file offers to others, such as `drip docs http`, or the language under a name such as `Error`
drip expand <file> [function]              What was made for the types of an app, such as `'json.decode<Mark>'`
                                           or the `outing` of `use form.of(Outing) as outing`
drip release <app.drip> <manifest> [--send [--share ..] [--for ..] [--at ..] [--steps ..]] [--try] [--weight usual|important|urgent] [--note <text>] [--note-in <lang> <text>]
                                           Makes an update for each app build in use, or says why the store is needed.
                                           Stops when git or the server has a release of somebody else that isn't here yet.
                                           With --send it says where it goes, asks, and brings it to the server in `release/settings`.
                                           With --try it says the same, needs no key and writes nothing.
                                           After a change of the first key, the file of the second one follows
drip rollback <app.drip> <manifest> [--to <release>] [--send] [--yes] [--try] [--weight ..] [--note ..] [--note-in ..]
                                           Makes a new release with the code of an older one: `@-1`, or what --to names. It says what that
                                           changes for people and asks first. With --yes it doesn't ask, and with --try it writes nothing
drip sync <app.drip> <manifest>            Gets the releases that are on the server and not here, and checks them. Gives the server what it has lost
drip counts <app.drip>                     Shows daily and monthly phones, starts, bugs and memory by release
drip switch <app.drip> [<name> [<value>] [--share ..] [--for ..] [--at ..] [--steps ..] | <name> --stop | <name> --cancel] [--yes] [--json]
                                           Lists switches or changes a value without making a release
drip channel <app.drip> [<channel> [<release>] [--share '10, 50 after 6h'] [--for 'android 12..'] [--at '2026-12-28 09:00'] [--steps 'mon-fri 9-17'] [--stop] [--cancel] [--new] [--add] | --remind 30d] [--yes]
                                           Shows what each channel gives to phones, or changes one: gives it a release such as `beta@`, sends
                                           that to more phones or to those fitting a rule, schedules it, stops or cancels it, or sets defaults. It says what will happen and asks first
drip built <app.drip> <manifest> <files>   Says whether the finished app is the one that its list promises. The files are each `libdrip.so`
                                           and `classes.dex` that goes into it
drip keys <app.drip>                       Makes the keys that sign releases
drip explain <code>                        Explains a mistake, such as E013, with an example
drip guide [topic or word]                 Explains the language, or shows where the guide has a word";

/// More errors than this at once help nobody.
const SHOWN: usize = 20;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = args
        .split_first()
        .map_or(("", &[][..]), |(first, rest)| (first.as_str(), rest));
    let own = match command {
        "release" => Some(release::command(rest)),
        "rollback" => Some(rollback::command(rest)),
        "channel" => Some(channel::command(rest)),
        "switch" => Some(switch::command(rest)),
        "look" => Some(look::command(rest)),
        "sim" => Some(sim::command(rest)),
        _ => None,
    };
    if let Some(done) = own {
        return match done {
            Some(true) => ExitCode::SUCCESS,
            Some(false) => ExitCode::FAILURE,
            None => {
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        };
    }
    let known: &[&str] = match command {
        "env" => &["--example"],
        "fmt" => &["--check"],
        "check" => &["--json", "--texts", "--ui"],
        "at" | "docs" => &["--json"],
        "replay" => &["--test"],
        _ => &[],
    };
    let (flags, rest): (Vec<&String>, Vec<&String>) =
        rest.iter().partition(|arg| known.contains(&arg.as_str()));
    let (deny_missing, rest) = if matches!(command, "check" | "build") {
        match split_error(&rest) {
            Some(parsed) => parsed,
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    } else {
        (false, rest)
    };
    let (target, rest) = if command == "build" {
        match split_target(&rest) {
            Some(parsed) => parsed,
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    } else {
        (None, rest)
    };
    let has = |name: &str| flags.iter().any(|flag| *flag == name);
    let flag = has("--json") || has("--check");
    let unknown = rest.iter().any(|arg| arg.starts_with('-'));
    let good = match (command, rest.as_slice()) {
        _ if unknown => None,
        ("settings", [file]) => Some(settings(file)),
        ("env", [file]) => Some(env_command(file, has("--example"))),
        ("guide", []) => print(guide::page(None)),
        ("guide", [topic]) => print(guide::page(Some(topic))),
        ("explain", [code]) => print(explain::explain(code)),
        ("at", [place]) => question(place, flag),
        ("docs", [name]) => Some(docs(name, flag)),
        ("expand", [file]) => Some(expand(file, "")),
        ("expand", [file, function]) => Some(expand(file, function)),
        ("fmt", [_, ..]) => Some(fmt_all(&rest, flag)),
        ("check", [_, ..]) if has("--ui") => Some(ui::check(&rest, flag)),
        ("check", [_, ..]) => Some(check(&rest, flag, has("--texts"), deny_missing)),
        ("fix", [_, ..]) => Some(fix(&rest)),
        ("built", [file, manifest, files @ ..]) => Some(built::built(file, manifest, files)),
        ("lsp", []) => Some(lsp::serve()),
        ("keys", [file]) => Some(release::keys(file)),
        ("counts", [file]) => Some(release::say(channel::counts(file))),
        ("sync", [file, manifest]) => Some(sync::command(file, manifest)),
        ("run", [file]) => Some(run::run(file)),
        ("show", [file]) => Some(run::show(file, None)),
        ("show", [file, test]) => Some(run::show(file, Some(test))),
        ("profile", [file]) => Some(run::profile(file, None)),
        ("profile", [file, test]) => Some(run::profile(file, Some(test))),
        ("build", [file, to]) => Some(targets::build(file, to, target, deny_missing)),
        ("native", [file, to, own @ ..]) if own.len() < 2 => {
            Some(native::write(file, to, own.first().copied()))
        }
        ("texts", [file, languages @ ..]) => Some(texts::texts(file, languages)),
        ("replay", [file, app]) => Some(replay::replay(file, app, None, has("--test"))),
        ("replay", [file, app, step]) => match step.parse() {
            Ok(step) => Some(replay::replay(file, app, Some(step), has("--test"))),
            Err(_) => None,
        },
        ("bug", [file, report]) => Some(run::bug(file, report)),
        ("test", [_, ..]) => Some(run::test(&rest)),
        _ => None,
    };
    match good {
        Some(true) => ExitCode::SUCCESS,
        Some(false) => ExitCode::FAILURE,
        None => {
            // What was asked for doesn't exist. `print` has said so already.
            if !matches!(command, "guide" | "explain") || rest.len() != 1 {
                eprintln!("{USAGE}");
            }
            ExitCode::from(2)
        }
    }
}

/// Extracts `--error W09` or `--error=W09` from command arguments. `None` when malformed.
fn split_error<'a>(args: &[&'a String]) -> Option<(bool, Vec<&'a String>)> {
    let mut deny_missing = false;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--error" {
            let code = args.get(i + 1)?.as_str();
            if code != "W09" {
                return None;
            }
            deny_missing = true;
            i += 2;
        } else if let Some(code) = arg.strip_prefix("--error=") {
            if code != "W09" {
                return None;
            }
            deny_missing = true;
            i += 1;
        } else {
            rest.push(args[i]);
            i += 1;
        }
    }
    Some((deny_missing, rest))
}

/// Extracts `--target <name>` or `--target=<name>` from `build` arguments. `None` when malformed or repeated.
fn split_target<'a>(args: &[&'a String]) -> Option<(Option<&'a str>, Vec<&'a String>)> {
    let mut target = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--target" {
            if target.is_some() || i + 1 >= args.len() {
                return None;
            }
            target = Some(args[i + 1].as_str());
            i += 2;
        } else if let Some(value) = arg.strip_prefix("--target=") {
            if target.is_some() || value.is_empty() {
                return None;
            }
            target = Some(value);
            i += 1;
        } else {
            rest.push(args[i]);
            i += 1;
        }
    }
    Some((target, rest))
}

/// Prints a page, or what is wrong with the question.
fn print(page: Result<String, String>) -> Option<bool> {
    match page {
        Ok(page) => {
            // A reader such as `head` may stop early, which is no mistake.
            let _ = std::io::stdout().write_all(page.as_bytes());
            Some(true)
        }
        Err(message) => {
            eprint!("{message}");
            None
        }
    }
}

fn fmt_all(files: &[&String], only_check: bool) -> bool {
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
        eprintln!("{}", error.show(file, source));
    }
    if errors.len() > SHOWN {
        eprintln!("{file}: and {} more", errors.len() - SHOWN);
    }
}

/// Reads the apps, and says which files it couldn't read.
fn read_apps(files: &[&String]) -> (Vec<App>, bool) {
    let (apps, problems) = load(files);
    for problem in &problems {
        eprintln!("{problem}");
    }
    (apps, problems.is_empty())
}

fn check(files: &[&String], as_json: bool, texts: bool, deny_missing: bool) -> bool {
    let (apps, mut good) = read_apps(files);
    let mut messages = vec![];
    let (mut warnings, mut not_yet) = (0, 0);
    for app in &apps {
        let (typed, mut errors) = app.check_with(Mode::Build, deny_missing);
        if let Some(typed) = typed {
            if texts {
                errors.extend(drip_compiler::untranslated(&typed));
            }
            errors.extend(app.more(&typed));
        }
        for error in &errors {
            let shown = app.shown_for(error);
            let later = error.code == NOT_YET;
            good &= error.warning || later;
            warnings += usize::from(error.warning);
            not_yet += usize::from(later);
            messages.push(if as_json {
                json::message(error, &shown)
            } else {
                error.show_in(&shown)
            });
        }
    }
    if as_json {
        println!("{}", json::messages(good, &messages));
        return good;
    }
    // All of it goes to one place, so nobody sees "1 warning" without the warning.
    for message in messages.iter().take(SHOWN) {
        println!("{message}");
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
            0 => println!("{checked}, no mistakes"),
            _ => println!("{checked}, {}", count(warnings, "warning")),
        }
        if not_yet > 0 {
            println!(
                "{} can't run yet. That is no mistake in the script: Drip doesn't have it yet",
                count(not_yet, "place")
            );
        }
    }
    good
}

fn fix(files: &[&String]) -> bool {
    let (apps, mut good) = read_apps(files);
    let mut left = 0;
    for mut app in apps {
        let texts = environment::with_inputs(app.env_inputs(Mode::Build, false), || {
            drip_compiler::fix(&app.sources(), &app.ignored, &maker::run)
        });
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
    let file = if name.ends_with(".drip") {
        name.to_string()
    } else {
        let file = format!("{name}.drip");
        let plugin = format!("plugins/{file}");
        let own = format!("plugins/{name}/{file}");
        let found = [file, own, plugin]
            .into_iter()
            .find(|path| std::path::Path::new(path).is_file());
        let Some(found) = found else {
            return built_in(name, as_json);
        };
        found
    };
    let (apps, good) = read_apps(&[&file]);
    let Some(app) = apps.first().filter(|_| good) else {
        return false;
    };
    let docs = match environment::with_inputs(app.env_inputs(Mode::Build, false), || {
        drip_compiler::docs(&app.sources(), 0)
    }) {
        Ok(docs) => docs,
        Err(errors) => {
            show(&file, &app.files[0].text, &errors);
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
    let (apps, good) = read_apps(&[file]);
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
fn question(place: &str, as_json: bool) -> Option<bool> {
    let (rest, column) = place.rsplit_once(':')?;
    let (file, line) = rest.rsplit_once(':')?;
    let (line, column): (usize, usize) = (line.parse().ok()?, column.parse().ok()?);
    let (apps, good) = read_apps(&[&file.to_string()]);
    let Some(app) = apps.first().filter(|_| good) else {
        return Some(false);
    };
    let Some(byte) = byte_of(&app.files[0].text, line, column) else {
        eprintln!("{file} has no line {line} with a column {column}");
        return Some(false);
    };
    let Some(place) = environment::with_inputs(app.env_inputs(Mode::Build, false), || {
        drip_compiler::at(&app.sources(), 0, byte, &maker::run)
    }) else {
        eprintln!("No value can stand there");
        return Some(false);
    };
    if as_json {
        println!("{}", json::question(&place));
        return Some(true);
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
    Some(true)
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
