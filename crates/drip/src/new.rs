//! `drip new`: makes an app that runs. Its files are those of the folder `template` and a few plugins, which the build put into this program.

use crate::cli::New;
use crate::older;
use crate::paint;
use drip_compiler::format;
use std::fs;
use std::io::{IsTerminal, stdin, stdout};
use std::path::Path;
use std::process::Command;

/// Each file of a new app with its place.
const FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/template.rs"));

/// The template is an app itself, and these are its name and its package.
const NAME: &str = "My app";
const PACKAGE: &str = "com.example.app";

/// More doesn't fit below an icon, nor on one line of the script.
const LONGEST_NAME: usize = 50;
/// Android makes the name of a file out of it.
const LONGEST_PACKAGE: usize = 223;

pub fn new(asked: &New) -> bool {
    match make(asked) {
        Ok(()) => true,
        Err(why) => {
            paint::err(why);
            false
        }
    }
}

fn make(asked: &New) -> Result<(), String> {
    let folder = &asked.folder;
    let shown = folder.display();
    let wrong = |error: std::io::Error| format!("{shown}: {error}");
    // Before any question, because nobody wants to answer for nothing.
    is_free(folder)?;
    let whole = std::path::absolute(folder).map_err(wrong)?;
    let own = whole.components().next_back().map(|it| it.as_os_str());
    let own = own.unwrap_or_default().to_string_lossy().into_owned();
    let name = match &asked.name {
        Some(name) => name.clone(),
        None => answer("Name of the app", name_of(&own), name),
    };
    let package = match &asked.package {
        Some(package) => package.clone(),
        None => answer(
            "Package, which can't change once people have the app",
            package_of(&own),
            package,
        ),
    };

    // The first folder that isn't there yet: all of that goes away again when something fails.
    let made = whole.ancestors().take_while(|it| !it.exists()).last();
    let done = write(folder, &name, &package).map_err(wrong);
    if done.is_err() {
        let _ = match made {
            Some(made) => fs::remove_dir_all(made),
            None => empty(folder),
        };
    }
    done?;
    let has_git = begin_git(folder);

    println!("Made {shown}: {name}, {package}");
    if older::COMMIT.is_empty() {
        paint::out(format!(
            "warning: This `drip` was built without git, so {} names the newest Drip instead of this one",
            older::FILE
        ));
    }
    let go = format!("cd {}", quoted(folder));
    anstream::println!("\n{}", paint::head("Next"));
    let mut steps = vec![
        (go.as_str(), ""),
        ("drip test main.drip", "runs its test"),
        ("drip show main.drip", "shows its screen as text"),
        ("mise trust", "lets mise read the tasks of the app, once"),
        (
            "mise run drip-install",
            "gets the Drip of the app, for the APK",
        ),
        ("mise run apk", "builds app.apk, to try on a phone"),
    ];
    if whole == std::env::current_dir().unwrap_or_default() {
        steps.remove(0);
    }
    paint::steps_of(&steps);
    if !has_git {
        println!("\nIt isn't in git yet. The file .gitignore keeps the keys out of it");
    }
    Ok(())
}

/// A folder that isn't there or has nothing in it.
fn is_free(folder: &Path) -> Result<(), String> {
    let shown = folder.display();
    match fs::read_dir(folder).map(Iterator::count) {
        Ok(0) => Ok(()),
        Ok(_) => Err(format!(
            "{shown} has files in it, and `drip new` never writes between them\n  Fix: name a new folder"
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{shown}: {error}")),
    }
}

fn empty(folder: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        match path.is_dir() {
            true => fs::remove_dir_all(path)?,
            false => fs::remove_file(path)?,
        }
    }
    Ok(())
}

fn write(folder: &Path, name: &str, package: &str) -> std::io::Result<()> {
    for (place, bytes) in FILES {
        let path = folder.join(place);
        fs::create_dir_all(path.parent().unwrap_or(folder))?;
        let text = std::str::from_utf8(bytes).map_err(std::io::Error::other)?;
        // The plugins are the same in every app.
        let text = match place.starts_with("plugins/") {
            true => text.to_string(),
            false => filled(place, text, name, package),
        };
        let is_program = text.starts_with("#!");
        fs::write(&path, text)?;
        if is_program {
            may_run(&path)?;
        }
    }
    let commit = match older::COMMIT {
        "" => "origin/main",
        commit => commit,
    };
    fs::write(folder.join(older::FILE), format!("{commit}\n"))
}

/// A file of the template with the name and the package of this app, written as this kind of file needs it.
fn filled(place: &str, text: &str, name: &str, package: &str) -> String {
    let text = text.replace(PACKAGE, package);
    let marked = |special: &[(char, &str)]| {
        let letters = name.chars().map(|c| {
            let found = special.iter().find(|it| it.0 == c);
            found.map_or(c.to_string(), |it| it.1.to_string())
        });
        letters.collect::<String>()
    };
    if place.ends_with(".drip") {
        let name = marked(&[('\\', "\\\\"), ('"', "\\\""), ('{', "\\{")]);
        let text = text.replace(NAME, &name);
        // A long name can need a line of its own.
        return format(&text).unwrap_or(text);
    }
    if place.ends_with(".xml") {
        let name = marked(&[
            ('&', "&amp;"),
            ('<', "&lt;"),
            ('>', "&gt;"),
            ('"', "&quot;"),
            // Android reads this one itself.
            ('\\', "\\\\"),
        ]);
        return text.replace(NAME, &name);
    }
    text.replace(NAME, name)
}

#[cfg(unix)]
fn may_run(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn may_run(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Whether the app is in a repository then. Without git it's an app all the same.
fn begin_git(folder: &Path) -> bool {
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .output();
        out.is_ok_and(|it| it.status.success())
    };
    git(&["rev-parse", "--is-inside-work-tree"]) || git(&["init", "--quiet"])
}

/// Asks somebody at a terminal, who can take what is offered with Enter. Without one, that is the answer.
fn answer(question: &str, offered: String, read: fn(&str) -> Result<String, String>) -> String {
    if !stdin().is_terminal() || !stdout().is_terminal() {
        return offered;
    }
    loop {
        paint::ask(&format!("{question} [{offered}]:"), false);
        let mut line = String::new();
        let there = stdin().read_line(&mut line).is_ok_and(|it| it > 0);
        if !there || line.trim().is_empty() {
            return offered;
        }
        match read(line.trim()) {
            Ok(it) => return it,
            Err(why) => paint::err(format!("That can't be: {why}")),
        }
    }
}

/// `my-app` becomes `My app`.
fn name_of(folder: &str) -> String {
    let words = folder.split(|c: char| "-_ .".contains(c));
    let words: Vec<&str> = words.filter(|it| !it.is_empty()).collect();
    let words = words.join(" ");
    let mut letters = words.chars();
    let first = letters.next().map(|it| it.to_uppercase().to_string());
    let made = first.unwrap_or_default() + letters.as_str();
    name(&made).unwrap_or_else(|_| NAME.into())
}

/// `my-app` becomes `com.example.my_app`.
fn package_of(folder: &str) -> String {
    let small = folder.to_lowercase();
    let words = small.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|it| !it.is_empty()).collect();
    let last = words.join("_");
    if last.is_empty() {
        return PACKAGE.into();
    }
    [last.clone(), format!("app_{last}")]
        .iter()
        .find_map(|it| package(&format!("com.example.{it}")).ok())
        .unwrap_or_else(|| PACKAGE.into())
}

/// The name of an app, or what is wrong with it.
pub fn name(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("a name has at least one letter".into());
    }
    if text.chars().any(char::is_control) {
        return Err("a name is one line".into());
    }
    // Android takes such a text for the name of another one.
    if text.starts_with(['@', '?']) {
        return Err("a name can't begin with `@` or `?`".into());
    }
    if text.chars().count() > LONGEST_NAME {
        return Err(format!("a name has at most {LONGEST_NAME} letters"));
    }
    Ok(text.into())
}

/// The words that a package in Java or Kotlin can't have.
const RESERVED: &str = "abstract as assert boolean break byte case catch char class const continue default do double else enum extends \
    false final finally float for fun goto if implements import in instanceof int interface is long native new null object package private \
    protected public return short static strictfp super switch synchronized this throw throws transient true try typealias typeof val var \
    void volatile when while";

/// The package of an app, by the rules of Android and of the code in it.
pub fn package(text: &str) -> Result<String, String> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() < 2 {
        return Err("a package has at least two parts, such as `com.example`".into());
    }
    for part in &parts {
        if !part.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err(format!(
                "each part begins with a letter from a to z, and `{part}` doesn't"
            ));
        }
        if !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(format!(
                "`{part}` has more than letters from a to z, numbers and `_`"
            ));
        }
        if RESERVED.split_whitespace().any(|it| it == *part) {
            return Err(format!("`{part}` is a word of Java or Kotlin"));
        }
    }
    if text.len() > LONGEST_PACKAGE {
        return Err(format!("a package has at most {LONGEST_PACKAGE} letters"));
    }
    Ok(text.into())
}

/// A folder as a shell takes it.
fn quoted(folder: &Path) -> String {
    let text = folder.display().to_string();
    let plain = |c: char| c.is_alphanumeric() || "/._-+,@%".contains(c);
    match text.chars().all(plain) && !text.starts_with('-') {
        true => text,
        false => format!("'{}'", text.replace('\'', "'\\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_a_name_and_a_package() {
        for (folder, name, package) in [
            ("my-app", "My app", "com.example.my_app"),
            ("Weather", "Weather", "com.example.weather"),
            ("2048 game", "2048 game", "com.example.app_2048_game"),
            ("new", "New", "com.example.app_new"),
            ("बस", "बस", "com.example.app"),
            ("--", "My app", "com.example.app"),
        ] {
            assert_eq!(
                (name_of(folder), package_of(folder)),
                (name.into(), package.into())
            );
        }
    }

    #[test]
    fn a_package_is_one_that_android_takes() {
        for good in ["com.example.app", "a.b", "org.Me.app_2"] {
            assert_eq!(package(good).as_deref(), Ok(good));
        }
        let long = format!("com.{}", "a".repeat(220));
        for bad in [
            "",
            "app",
            "com.",
            ".com",
            "com..app",
            "com.2app",
            "com._app",
            "com.my-app",
            "com.in.app",
            "com.बस",
            "com.a b",
            &long,
        ] {
            assert!(package(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_name_fits_every_file() {
        let name = "Tom & \"{x}\" \\ <b>'s";
        let script = filled("main.drip", "let a = \"My app\"\n", name, "a.b");
        assert_eq!(script, "let a = \"Tom & \\\"\\{x}\\\" \\\\ <b>'s\"\n");
        let manifest = filled("android/AndroidManifest.xml", "\"My app\"", name, "a.b");
        assert_eq!(manifest, "\"Tom &amp; &quot;{x}&quot; \\\\ &lt;b&gt;'s\"");
        for bad in ["", " ", "a\nb", "@string/a", &"a".repeat(51)] {
            assert!(super::name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let folder = std::env::temp_dir().join(format!("drip-new-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // A folder can't be made below a file, so this stops in the middle.
        fs::write(folder.join("file"), "").unwrap();
        let asked = |to: std::path::PathBuf| New {
            folder: to,
            name: Some("A".into()),
            package: Some("a.b".into()),
        };
        assert!(make(&asked(folder.join("file/app"))).is_err());
        assert!(
            make(&asked(folder.clone()))
                .unwrap_err()
                .contains("has files in it")
        );
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }
}
