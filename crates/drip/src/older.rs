//! Which Drip this program is, and a hint when it may be older than an app: when the app names another one in its file `drip.commit`, or
//! when a file begins a line with a word that this one doesn't know. Nothing here asks the network.

use crate::app::{App, Open, home_of};
use crate::guide::distance;
use crate::paint;
use drip_compiler::Error;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The commit that this program was built from, or nothing when it was built without git.
pub const COMMIT: &str = env!("DRIP_COMMIT");
const DATE: &str = env!("DRIP_DATE");
/// The file with the commit that an app is built with.
pub const FILE: &str = "drip.commit";

/// The first word of a declaration that this program doesn't know.
static WORD: OnceLock<String> = OnceLock::new();

/// What can begin a line at the top of a file. A word that is nearly one of them is a typing mistake, and no reason for a hint.
const KNOWN: [&str; 32] = [
    "always", "answer", "app", "behavior", "effect", "enum", "env", "fn", "ignore", "job", "let",
    "look", "needs", "on", "pub", "saved", "scope", "screen", "settings", "single", "source",
    "state", "targets", "test", "theme", "type", "use", "value", "var", "view", "word", "worker",
];

/// A mistake as it's shown, with its place and its line.
pub fn shown(app: &App, error: &Error) -> String {
    let files = app.shown_for(error);
    let plugin_has = |word: &str| {
        let made = format!("word fn {word}(");
        app.files.iter().any(|file| file.text.contains(&made))
    };
    if let Some((_, source)) = files.get(error.file) {
        note(error, source, plugin_has);
    }
    error.show_in(&files)
}

/// Looks whether a mistake can come from a word that is newer than this program. `is_there` says that a plugin of the app has it.
pub fn note(error: &Error, source: &str, is_there: impl Fn(&str) -> bool) {
    // `shader { }` gives the first message, and `shader Glow { }` the second one, because a plugin could have that word.
    let messages = [
        "Only declarations can be at the top of a file",
        "Expected the inputs in `( )`",
    ];
    if error.code != "E001" || !messages.iter().any(|it| error.message.starts_with(it)) {
        return;
    }
    let line = source[..error.span.start]
        .rfind('\n')
        .map_or(0, |at| at + 1);
    let line = &source[line..];
    let line = line.strip_prefix("pub ").unwrap_or(line);
    let end = line.find(|c: char| !c.is_ascii_lowercase() && c != '_');
    let (word, after) = line.split_at(end.unwrap_or(line.len()));
    // A new declaration has a name or a block after its word. `print("a")` and `count = 3` are from inside a function.
    let after = after.trim_start_matches(' ');
    let begins = after.starts_with(|c: char| c.is_alphabetic() || c == '{' || c == '"');
    let near = |it: &str| distance(word, it) <= if it.len() < 5 { 1 } else { 2 };
    let inside = ["if", "for", "while", "match", "return", "fail"];
    if !word.is_empty()
        && begins
        && !inside.contains(&word)
        && !KNOWN.iter().any(|it| near(it))
        && !is_there(word)
    {
        let _ = WORD.set(word.into());
    }
}

/// The nearest `drip.commit` above a file of an app.
fn named(file: &Path) -> Option<(PathBuf, String)> {
    let home = std::path::absolute(home_of(file, &Open::new()).0).ok()?;
    home.ancestors().find_map(|folder| {
        let text = std::fs::read_to_string(folder.join(FILE)).ok()?;
        Some((folder.to_path_buf(), text.trim().to_string()))
    })
}

/// Says that this program may be older than the app, when there is a reason to think so.
pub fn hint(file: &str) {
    let is_commit = |it: &str| it.len() >= 7 && it.bytes().all(|b| b.is_ascii_hexdigit());
    let named = named(Path::new(file)).filter(|it| is_commit(&it.1));
    let own = &COMMIT[..COMMIT.len().min(8)];
    let hint = match (named, WORD.get()) {
        (Some((_, commit)), _) if COMMIT.starts_with(&commit) => return,
        (Some((folder, commit)), _) if !COMMIT.is_empty() => {
            let tasks = std::fs::read_to_string(folder.join("mise.toml"));
            let how = match tasks.is_ok_and(|it| it.contains("[tasks.drip-install]")) {
                true => format!("run `mise run drip-install` in {}", folder.display()),
                false => format!("build Drip from the commit {commit}"),
            };
            format!(
                "This `drip` is from the commit {own} of {DATE}, and the app wants {} in {FILE}. One of them may be older\n  Fix: {how}",
                &commit[..8.min(commit.len())]
            )
        }
        (_, Some(word)) => format!(
            "This `drip` doesn't know the word `{word}`. If it's from a newer Drip, this program is too old{}\n  Fix: {}",
            if DATE.is_empty() {
                String::new()
            } else {
                format!(": it's from {DATE}")
            },
            update()
        ),
        _ => return,
    };
    paint::err_apart(hint);
}

/// How to get a newer one, by where this one was built.
fn update() -> String {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    match source.filter(|it| it.join(".git").exists()) {
        Some(folder) => format!(
            "`git pull` and `mise run build` in {}, or `mise run drip-update` in an app from `drip new`",
            folder.display()
        ),
        None => "`git pull` and `mise run build` in the folder of Drip, or `mise run drip-update` in an app from `drip new`".into(),
    }
}
