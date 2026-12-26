//! `drip-server`: makes the folder of a server, gives logins, and runs it.

use std::path::Path;
use std::process::ExitCode;

use drip_server::{Book, Logins, OPEN, Settings, Store, is_app, new, open, start};

const USAGE: &str = "\
drip-server new <folder>             Makes the folder of a server, with a file for its settings
drip-server login <folder> <name>    Makes a login and shows it once. Whoever has it can change channels, shares and stops
drip-server logout <folder> <name>   Takes a login away, also in every browser. It counts from the next request on
drip-server check <folder>           Reads everything, says what is damaged and how much room it takes, and changes nothing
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
        let state = format!("apps/{app}/state");
        if store.is_public(&state).map_err(|error| at(&state, error))? {
            bad.push(OPEN.into());
        }
    }
    check_names(&**store, "files", &mut bad)?;
    if bad.is_empty() {
        println!("Nothing is damaged");
        return Ok(());
    }
    Err(bad.join("\n"))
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

fn at(path: &str, error: std::io::Error) -> String {
    format!("{path}: {error}")
}
