//! The program of the sample server: its commands and how it starts.
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use drip_server_core::{Core, PruneOptions, shown_span, span};

use crate::{Part, Settings, Setup};

const OLDEST_OLDER_THAN: u64 = 86_400;

const USAGE: &str = "\
drip-server-sample new <folder>             Makes the folder of a server, with a file for its settings
drip-server-sample login <folder> <name> [--app a] [--channel c] [--may state,share,stop]
                                            Makes a login and shows it once
drip-server-sample logout <folder> <name>   Takes a login away
drip-server-sample outside-secret <folder>  Shows the secret shared with the backend beside the server
drip-server-sample check <folder>           Reads everything, says what is damaged and how much room it takes, and changes nothing
drip-server-sample prune <folder>           Removes old unreferenced modules (--keep 10 --older-than 30d --try --yes)
drip-server-sample run <folder>             Runs until it's stopped. It speaks HTTP, so something that does HTTPS belongs in front";

/// Runs the program with the arguments it was given.
pub fn serve(parts: &[Part<'_>]) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match dispatch(&args, parts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) if why == USAGE => {
            eprintln!("{why}");
            ExitCode::from(2)
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn dispatch(args: &[&str], parts: &[Part<'_>]) -> Result<(), String> {
    match args {
        ["new", home] => new(Path::new(home)),
        ["login", home, name, rest @ ..] => {
            crate::logins::command_login(Path::new(home), name, rest)
        }
        ["logout", home, name] => crate::logins::command_logout(Path::new(home), name),
        ["outside-secret", home] => crate::outside::command_secret(Path::new(home)),
        ["check", home] => crate::check::check(Path::new(home)),
        ["prune", home, rest @ ..] => run_prune(Path::new(home), rest),
        ["run", home] => run(Path::new(home), parts),
        _ => Err(USAGE.into()),
    }
}

fn new(home: &Path) -> Result<(), String> {
    crate::new(home)?;
    println!(
        "Made {}/settings. `drip-server-sample login {} <name>` is next, and then `drip-server-sample run {}`",
        home.display(),
        home.display(),
        home.display()
    );
    Ok(())
}

fn run(home: &Path, parts: &[Part<'_>]) -> Result<(), String> {
    let settings = Settings::read(home)?;
    if !settings.listen.ip().is_loopback() {
        eprintln!(
            "Warning: others can reach {} without HTTPS, and read a login on its way\n  Fix: `listen 127.0.0.1:{}`, with something that does HTTPS in front",
            settings.listen,
            settings.listen.port()
        );
    }
    let setup = Setup::new(settings.clone())?;
    let builder = setup.build(parts)?;
    let running = builder
        .start(settings.listen)
        .map_err(|error| format!("{}: {error}", settings.listen))?;
    println!("Runs on http://{}", running.address);
    running.wait();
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
                        format!(
                            "`{value}` isn't a valid `--keep` count. Write a whole number of at least 1"
                        )
                    })?;
                options.keep = keep;
            }
            "--older-than" => {
                position += 1;
                let value = args
                    .get(position)
                    .ok_or("`--older-than` needs a time of at least `1d`, such as `30d`")?;
                let seconds = span(value)
                    .filter(|it| *it >= OLDEST_OLDER_THAN)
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
                    "Unknown option `{other}`\nUsage: drip-server-sample prune <folder> [--keep N] [--older-than D] [--try] [--yes]"
                ));
            }
        }
        position += 1;
    }
    let settings = Settings::read(home)?;
    let core = Core::open(settings.storage()?).map_err(|error| error.to_string())?;
    let plan = core.candidates(options)?;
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
    let done = core.prune(options)?;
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
