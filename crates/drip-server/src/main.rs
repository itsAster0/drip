//! `drip-server`: makes the folder of a server, gives logins, and runs it.

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use drip_engine::release::{MAX_FILE, Name, sha256};
use drip_server::{
    Book, Logins, OPEN, PruneOptions, Settings, Store, clock, is_app, new, open, pack, prune,
    shown_span, span, start,
};

const USAGE: &str = "\
drip-server new <folder>             Makes the folder of a server, with a file for its settings
drip-server login <folder> <name>    Makes a login and shows it once. Whoever has it can change channels, shares and stops
drip-server logout <folder> <name>   Takes a login away, also in every browser. It counts from the next request on
drip-server check <folder>           Reads everything, says what is damaged and how much room it takes, and changes nothing
drip-server prune <folder>           Removes old unreferenced modules (--keep 10 --older-than 30d --try --yes)
drip-server run <folder>             Runs until it's stopped. It speaks HTTP, so something that does HTTPS belongs in front";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["new", home] => new(Path::new(home)).map(|()| {
            println!("Made {home}/settings. `drip-server login {home} <name>` is next, and then `drip-server run {home}`");
        }),
        ["login", home, name] => login(Path::new(home), name),
        ["logout", home, name] => home_of(home).and_then(|it| it.remove(name)),
        ["check", home] => check(Path::new(home)),
        ["prune", home, ref rest @ ..] => run_prune(Path::new(home), rest),
        ["run", home] => run(Path::new(home)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn home_of(home: &str) -> Result<Logins, String> {
    Settings::read(Path::new(home))?;
    Ok(Logins::new(Path::new(home)))
}

fn login(home: &Path, name: &str) -> Result<(), String> {
    Settings::read(home)?;
    let login = Logins::new(home).add(name)?;
    // On its own line, so that it can go straight into a file.
    println!("{login}");
    eprintln!(
        "Nobody can see it again. It belongs in `.keys/login` of each app, or in `DRIP_LOGIN`. It also opens the dashboard in a browser"
    );
    Ok(())
}

fn run(home: &Path) -> Result<(), String> {
    let settings = Settings::read(home)?;
    if !settings.listen.ip().is_loopback() {
        eprintln!(
            "Warning: others can reach {} without HTTPS, and read a login on its way\n  Fix: `listen 127.0.0.1:{}`, with something that does HTTPS in front",
            settings.listen,
            settings.listen.port()
        );
    }
    let dashboard = settings.dashboard;
    let running = start(open(&settings)?, Logins::new(home), settings)?;
    let address = running.address;
    let pages = match dashboard {
        true => format!("\nThe dashboard is at http://{address}/dashboard"),
        false => String::new(),
    };
    // At once, because whoever reads the first line may go away after it.
    println!("Runs on http://{address}{pages}");
    running.wait();
    Ok(())
}

fn check(home: &Path) -> Result<(), String> {
    let settings = Settings::read(home)?;
    let keeper = open(&settings)?;
    let store = &keeper.store;
    let read = |path: &str| store.read(path).map_err(|error| at(path, error));
    let list = |path: &str| store.list(path).map_err(|error| at(path, error));
    let mut bad = vec![];
    for app in list("apps")?.into_iter().filter(|it| is_app(it)) {
        let mut book: Option<Book> = None;
        let count = list(&format!("apps/{app}/log"))?.len() as u64;
        let paths: Vec<String> = (1..=count)
            .map(|it| format!("apps/{app}/log/{it}"))
            .collect();
        'log: for some in paths.chunks(64) {
            let texts = store.read_all(some).map_err(|error| at(&some[0], error))?;
            for (path, text) in some.iter().zip(texts) {
                let text = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
                let good = match &mut book {
                    None => {
                        book = Book::new(&text);
                        book.is_some()
                    }
                    Some(book) => book.add(&text).is_some(),
                };
                if !good {
                    bad.push(format!("{path} is missing or damaged"));
                    break 'log;
                }
            }
        }
        let Some(book) = book else { continue };
        let state = read(&format!("apps/{app}/state"))?.and_then(|it| Book::read(&it));
        if state.is_none_or(|it| !book.texts().starts_with(it.texts())) {
            bad.push(format!(
                "apps/{app}/state doesn't fit the log. The server makes it again when it needs it"
            ));
        }
        let releases = book.state.slips.len();
        println!(
            "{app}: {releases} releases, {} bytes of modules",
            book.state.room
        );
        check_names(&**store, &format!("apps/{app}/papers"), &mut bad)?;
        check_live_files(&**store, &app, &book.state, &mut bad)?;
        let state = format!("apps/{app}/state");
        if store.is_public(&state).map_err(|error| at(&state, error))? {
            bad.push(OPEN.into());
        }
    }
    check_files(&**store, &mut bad)?;
    if bad.is_empty() {
        println!("Nothing is damaged");
        return Ok(());
    }
    Err(bad.join("\n"))
}

/// Checks that every module and air-asset file referenced by live channels, waiting releases, or builds exists in `files/`.
fn check_live_files(
    store: &dyn Store,
    app: &str,
    state: &drip_server::State,
    bad: &mut Vec<String>,
) -> Result<(), String> {
    let mut modules = std::collections::BTreeSet::new();
    let mut pictures = std::collections::BTreeSet::new();
    let mut inspect_list = |paper: Name, bytes: &[u8], signed: bool, bad: &mut Vec<String>| {
        let unsigned = if signed {
            let Some((len, rest)) = bytes.split_first_chunk::<4>() else {
                bad.push(format!("apps/{app}/papers/{paper} is damaged"));
                return;
            };
            let len = u32::from_le_bytes(*len) as usize;
            let Some(body) = rest.get(len..) else {
                bad.push(format!("apps/{app}/papers/{paper} is damaged"));
                return;
            };
            body
        } else {
            bytes
        };
        match drip_engine::release::List::decode(unsigned) {
            Ok(list) => {
                modules.extend(list.files.iter().map(|it| it.name));
                pictures.extend(list.air_assets.values().map(|it| it.name));
            }
            Err(why) => bad.push(format!("apps/{app}/papers/{paper}: {why}")),
        }
    };
    for signed in state.live_papers() {
        let path = format!("apps/{app}/papers/{signed}");
        match store.read(&path).map_err(|error| at(&path, error))? {
            Some(bytes) if sha256(&bytes) == signed => inspect_list(signed, &bytes, true, bad),
            Some(_) => {}
            None => bad.push(format!("{path} is missing")),
        }
    }
    for (_, slip) in state.slips.values() {
        if let Some((_, build_list, _)) = slip.build {
            let path = format!("apps/{app}/papers/{build_list}");
            match store.read(&path).map_err(|error| at(&path, error))? {
                Some(bytes) if sha256(&bytes) == build_list => {
                    inspect_list(build_list, &bytes, false, bad)
                }
                Some(_) => {}
                None => bad.push(format!("{path} is missing")),
            }
        }
    }
    let existing: std::collections::BTreeSet<String> = store
        .list("files")
        .map_err(|error| at("files", error))?
        .into_iter()
        .collect();
    for name in modules {
        let plain = name.to_string();
        let packed = format!("{plain}.gz");
        if !existing.contains(&plain) && !existing.contains(&packed) {
            bad.push(format!(
                "files/{plain} is missing for {app}. Whoever has the release sends it again with `drip sync`"
            ));
        }
    }
    for name in pictures {
        let plain = name.to_string();
        if !existing.contains(&plain) {
            bad.push(format!(
                "files/{plain} is missing for {app}. Whoever has the release sends it again with `drip sync`"
            ));
        }
    }
    Ok(())
}

/// Checks `files/`: plain `<sha256>` and pre-packed `<sha256>.gz`. Either alone is valid.
fn check_files(store: &dyn Store, bad: &mut Vec<String>) -> Result<(), String> {
    let names = store.list("files").map_err(|error| at("files", error))?;
    for some in names.chunks(64) {
        let paths: Vec<String> = some.iter().map(|it| format!("files/{it}")).collect();
        let all = store.read_all(&paths).map_err(|error| at("files", error))?;
        for (name, bytes) in some.iter().zip(all) {
            let good = match (name.strip_suffix(".gz"), bytes) {
                (Some(stem), Some(packed)) => Name::read(stem).is_some_and(|hash| {
                    pack::gunzip(&packed, MAX_FILE as usize)
                        .ok()
                        .is_some_and(|plain| sha256(&plain) == hash)
                }),
                (None, Some(plain)) => Name::read(name).is_some_and(|hash| sha256(&plain) == hash),
                (_, None) => false,
            };
            if !good {
                bad.push(format!(
                    "{name} is damaged. Whoever has the release sends it again with `drip sync`"
                ));
            }
        }
    }
    Ok(())
}

/// The files of a folder whose names are the SHA-256 of what they hold.
fn check_names(store: &dyn Store, folder: &str, bad: &mut Vec<String>) -> Result<(), String> {
    let names = store.list(folder).map_err(|error| at(folder, error))?;
    // Not all at once, because they would all be in memory.
    for some in names.chunks(64) {
        let paths: Vec<String> = some.iter().map(|it| format!("{folder}/{it}")).collect();
        let all = store.read_all(&paths).map_err(|error| at(folder, error))?;
        for (name, bytes) in some.iter().zip(all) {
            let is = bytes.map(|it| drip_engine::release::sha256(&it).to_string());
            if is.as_ref() != Some(name) {
                bad.push(format!(
                    "{name} is damaged. Whoever has the release sends it again with `drip sync`"
                ));
            }
        }
    }
    Ok(())
}

fn run_prune(home: &Path, args: &[&str]) -> Result<(), String> {
    let mut options = PruneOptions::default();
    let mut tries = false;
    let mut yes = false;
    let mut position = 0;
    while position < args.len() {
        match args[position] {
            "--keep" => {
                position += 1;
                let value = args
                    .get(position)
                    .ok_or("`--keep` needs a whole number of at least 1")?;
                let digits = !value.is_empty() && value.bytes().all(|it| it.is_ascii_digit());
                let keep = value
                    .parse::<usize>()
                    .ok()
                    .filter(|it| digits && *it >= 1)
                    .ok_or_else(|| {
                        format!("`{value}` isn't a valid `--keep` count. Write a whole number of at least 1")
                    })?;
                options.keep = keep;
            }
            "--older-than" => {
                position += 1;
                let value = args
                    .get(position)
                    .ok_or("`--older-than` needs a time of at least `1d`, such as `30d`")?;
                let seconds = span(value)
                    .filter(|it| *it >= prune::MIN_OLDER_THAN)
                    .ok_or_else(|| {
                        format!(
                            "`{value}` isn't a valid `--older-than` time. Write at least `1d`, such as `30d`"
                        )
                    })?;
                options.older_than = seconds;
            }
            "--try" => tries = true,
            "--yes" => yes = true,
            other => {
                return Err(format!(
                    "Unknown option `{other}`\nUsage: drip-server prune <folder> [--keep N] [--older-than D] [--try] [--yes]"
                ));
            }
        }
        position += 1;
    }
    let settings = Settings::read(home)?;
    let keeper = open(&settings)?;
    let plan = prune::plan(&*keeper.store, options, clock())?;
    let app_word = if plan.apps == 1 { "app" } else { "apps" };
    println!(
        "Checked {} {app_word} (keep {}, older than {}): {} files kept ({} bytes)",
        plan.apps,
        options.keep,
        shown_span(options.older_than),
        plan.kept_files,
        plan.kept_bytes
    );
    if plan.recent_files > 0 {
        let word = if plan.recent_files == 1 {
            "file"
        } else {
            "files"
        };
        println!(
            "Spared {} recent unreferenced {word} ({} bytes)",
            plan.recent_files, plan.recent_bytes
        );
    }
    if plan.remove.is_empty() {
        println!("Nothing to remove");
        return Ok(());
    }
    let count = plan.remove.len();
    let word = if count == 1 { "file" } else { "files" };
    println!(
        "Would remove {count} {word}, freeing {} bytes",
        plan.remove_bytes()
    );
    if tries {
        println!("This was only a try: nothing was removed");
        return Ok(());
    }
    if !yes {
        if !io::stdin().is_terminal() {
            return Err(
                "Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`".into(),
            );
        }
        print!("Remove {count} {word}? Type `yes`: ");
        let _ = io::stdout().flush();
        let mut answer = String::new();
        let _ = io::stdin().read_line(&mut answer);
        if !matches!(answer.trim(), "yes" | "y") {
            return Err("Nothing was done".into());
        }
    }
    let done = prune::apply(&*keeper.store, &plan, &clock)?;
    let removed_word = if done.removed == 1 { "file" } else { "files" };
    print!(
        "Removed {} {removed_word}, freed {} bytes",
        done.removed, done.freed_bytes
    );
    if done.spared > 0 {
        let spared_word = if done.spared == 1 { "file" } else { "files" };
        print!(
            ", spared {} {spared_word} needed by a new release",
            done.spared
        );
    }
    println!();
    Ok(())
}

fn at(path: &str, error: std::io::Error) -> String {
    format!("{path}: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_engine::release::{AirAsset, File, Key, List, sha256};
    use drip_release::{Keys, Listed, Slip, Went};
    use drip_server::Part;
    use std::collections::BTreeMap;

    #[test]
    fn check_catches_missing_and_damaged_air_assets() {
        let home = std::env::temp_dir().join(format!(
            "drip-server-check-air-assets-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        drip_server::new(&home).unwrap();
        let keys_dir = home.join("keys");
        let keys = Keys::new(&keys_dir);
        keys.make_unprotected().unwrap();
        let first_pub = keys.first_public().unwrap();
        let second_pub = keys.second_public().unwrap();

        let settings = Settings::read(&home).unwrap();
        let keeper = open(&settings).unwrap();
        let app = "in.example";
        let key = Key {
            turn: 1,
            public: first_pub,
        };
        keeper.add_app(app, key.clone(), second_pub, "ann").unwrap();

        let module = b"DRIP\x01\x00\x00\x00module".to_vec();
        let mod_name = sha256(&module);
        let picture = b"\x89PNG\r\n\x1a\nair picture payload".to_vec();
        let pic_name = sha256(&picture);

        let mut base = List {
            app: app.into(),
            number: 1,
            made_at: 1000,
            key: key.clone(),
            files: vec![File {
                name: mod_name,
                size: module.len() as u32,
            }],
            air_assets: BTreeMap::from([(
                "pictures/hero.png".into(),
                AirAsset {
                    name: pic_name,
                    size: picture.len() as u32,
                    width: 64,
                    height: 32,
                },
            )]),
            ..List::default()
        };
        base.made_for = base.short_name();
        let list_bytes = base.encode().unwrap();
        let list_name = sha256(&list_bytes);
        let engine = b"engine\n".to_vec();
        let engine_name = sha256(&engine);

        let slip = Slip {
            app: app.into(),
            number: 1,
            version: "1.0".into(),
            at: 1000,
            by: "ann".into(),
            build: Some((1, list_name, engine_name)),
            lists: vec![Listed {
                list: list_name,
                went: Went::Inside,
            }],
            ..Slip::default()
        };
        let signed_slip = keys.signed(None, slip.encode().as_bytes()).unwrap();
        let mut parts: BTreeMap<Part, Vec<u8>> = BTreeMap::new();
        parts.insert(Part::File(mod_name), module);
        parts.insert(Part::File(pic_name), picture.clone());
        parts.insert(Part::Paper(list_name), list_bytes);
        parts.insert(Part::Paper(engine_name), engine);

        for (part, bytes) in parts {
            keeper.put(app, part, &bytes).unwrap();
        }
        keeper.take(app, &signed_slip).unwrap();

        // Healthy store passes `check`.
        check(&home).unwrap();

        // Missing live air_asset is caught by `check`.
        let pic_path = home.join(format!("store/files/{pic_name}"));
        std::fs::remove_file(&pic_path).unwrap();
        let err = check(&home).unwrap_err();
        assert!(
            err.contains(&format!("files/{pic_name} is missing")),
            "{err}"
        );

        // Damaged live air_asset is caught by `check`.
        std::fs::write(&pic_path, b"corrupted").unwrap();
        let err = check(&home).unwrap_err();
        assert!(err.contains(&format!("{pic_name} is damaged")), "{err}");

        // Restored air_asset passes `check` again.
        std::fs::write(&pic_path, &picture).unwrap();
        check(&home).unwrap();
        let _ = std::fs::remove_dir_all(&home);
    }
}
