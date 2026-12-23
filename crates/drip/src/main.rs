//! The `drip` command.

use drip_compiler::{Error, format, read};
use std::process::ExitCode;

const USAGE: &str = "\
drip fmt <files> [--check]   Formats files. With --check it only says which ones it would change
drip check <files>           Finds mistakes";

/// More errors than this at once help nobody.
const SHOWN: usize = 20;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = args
        .split_first()
        .map_or(("", &[][..]), |(first, rest)| (first.as_str(), rest));
    let only_check = command == "fmt" && rest.iter().any(|arg| arg == "--check");
    let files: Vec<&String> = rest
        .iter()
        .filter(|arg| !(only_check && *arg == "--check"))
        .collect();
    let unknown = files.iter().any(|file| file.starts_with('-'));
    if files.is_empty() || unknown || !matches!(command, "fmt" | "check") {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }

    let mut good = true;
    for file in &files {
        let source = match std::fs::read_to_string(file) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("{file}: {error}");
                good = false;
                continue;
            }
        };
        good &= if command == "fmt" {
            fmt(file, &source, only_check)
        } else {
            check(file, &source)
        };
    }
    if command == "check" && good {
        let count = files.len();
        println!(
            "{count} {} read without mistakes",
            if count == 1 { "file" } else { "files" }
        );
        println!("Only the way they are written was checked. Types and names aren't checked yet");
    }
    if good {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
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

fn check(file: &str, source: &str) -> bool {
    let errors = read(source).errors;
    show(file, source, &errors);
    errors.is_empty()
}

fn show(file: &str, source: &str, errors: &[Error]) {
    for error in errors.iter().take(SHOWN) {
        eprintln!("{}", error.show(file, source));
    }
    if errors.len() > SHOWN {
        eprintln!("{file}: and {} more", errors.len() - SHOWN);
    }
}
