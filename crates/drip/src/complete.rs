//! What Tab offers in a shell. The scripts of `drip completions` give `drip __complete` the line up to the cursor and show its answer, so
//! they stay as they are when a command changes. It looks only at files, never at the network, and an app with mistakes is fine too.

use crate::app;
use crate::cli::{Shell, commands_of_drip};
use crate::release::Kept;
use crate::{explain, guide, targets};
use clap::ValueEnum;
use clap_complete::engine::{
    ArgValueCompleter, CompletionCandidate, PathCompleter, ValueCompleter,
};
use drip_compiler::read_once;
use drip_compiler::tree::ItemKind;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The words of the line, because the tests to offer are those of a file before the cursor.
static WORDS: OnceLock<Vec<String>> = OnceLock::new();

const ZSH: &str = r#"#compdef drip
# Tab after `drip`, made by `drip completions zsh`.
_drip() {
  local -a all folders
  all=("${(@f)$(drip __complete zsh "${(j: :)words[1,CURRENT]}" 2> /dev/null)}")
  folders=(${(M)all:#*/})
  all=(${${all:#*/}:#})
  (( $#all )) && _describe -V drip all
  (( $#folders )) && compadd -S '' -a folders
}
if [ "$funcstack[1]" = _drip ]; then
  _drip "$@"
else
  (( $+functions[compdef] )) || { autoload -Uz compinit && compinit }
  compdef _drip drip
fi
"#;

const BASH: &str = r#"# Tab after `drip`, made by `drip completions bash`.
_drip() {
  local one
  COMPREPLY=()
  while IFS= read -r one; do COMPREPLY+=("$one"); done < <(
    drip __complete bash "${COMP_LINE:0:COMP_POINT}" "$2" 2> /dev/null
  )
  if [ "${#COMPREPLY[@]}" = 1 ] && [[ $COMPREPLY == */ ]]; then compopt -o nospace 2> /dev/null; fi
}
complete -F _drip drip
"#;

const FISH: &str = r#"# Tab after `drip`, made by `drip completions fish`.
complete -c drip -f -k -a '(drip __complete fish (commandline -cp | string collect) 2> /dev/null)'
"#;

pub fn script(shell: Shell) -> &'static str {
    match shell {
        Shell::Zsh => ZSH,
        Shell::Bash => BASH,
        Shell::Fish => FISH,
    }
}

/// What follows `drip __complete`: the shell, the line up to the cursor, and for bash the part of it that gets replaced.
pub fn answer(args: &[String]) -> Option<String> {
    let [shell, line, rest @ ..] = args else {
        return None;
    };
    let shell = Shell::from_str(shell, false).ok()?;
    let (words, last) = split(line);
    let all = offers(words).into_iter();
    Some(match shell {
        Shell::Zsh => all.map(|it| zsh(&it)).collect(),
        Shell::Fish => all
            .map(|(value, about)| format!("{value}\t{about}\n"))
            .collect(),
        Shell::Bash => {
            // Bash begins a new word after `:` and `=`, and replaces only that.
            let given = rest.first().map_or("", String::as_str);
            let before = last.strip_suffix(given).unwrap_or("");
            let quote = last.chars().next().filter(|it| "'\"".contains(*it));
            let all = all.map(|(value, _)| for_bash(&value, quote));
            let before = before.trim_start_matches(['\'', '"']);
            all.filter_map(|it| Some(format!("{}\n", it.strip_prefix(before)?)))
                .collect()
        }
    })
}

/// Zsh reads what is before the first `:` as the value. It puts the marks in front of special letters itself.
fn zsh((value, about): &(String, String)) -> String {
    if value.ends_with('/') {
        return format!("{value}\n");
    }
    let value = value.replace('\\', "\\\\").replace(':', "\\:");
    match about.is_empty() {
        true => format!("{value}\n"),
        false => format!("{value}:{about}\n"),
    }
}

/// Bash writes it into the line as it is.
fn for_bash(value: &str, quote: Option<char>) -> String {
    let special = |c: char| match quote {
        Some('\'') => false,
        Some(_) => "\"\\$`".contains(c),
        None => !c.is_alphanumeric() && !"/._-+,@%:=".contains(c),
    };
    let marked = value.chars().flat_map(|c| {
        let mark = special(c).then_some('\\');
        mark.into_iter().chain([c])
    });
    marked.collect()
}

/// The words of a line as a program gets them, and the last one as it's written. A quote may still be open.
fn split(line: &str) -> (Vec<String>, String) {
    let (mut words, mut word, mut raw) = (vec![], String::new(), String::new());
    let (mut quote, mut inside) = (None, false);
    let mut letters = line.chars();
    while let Some(c) = letters.next() {
        if quote.is_none() && c.is_whitespace() {
            if inside {
                words.push(std::mem::take(&mut word));
            }
            raw.clear();
            inside = false;
            continue;
        }
        inside = true;
        raw.push(c);
        match (quote, c) {
            (Some(open), _) if open == c => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None | Some('"'), '\\') => {
                if let Some(next) = letters.next() {
                    raw.push(next);
                    word.push(next);
                }
            }
            _ => word.push(c),
        }
    }
    words.push(word);
    (words, raw)
}

/// What can stand at the last word, each with a few words about it.
fn offers(words: Vec<String>) -> Vec<(String, String)> {
    let last = words.last().cloned().unwrap_or_default();
    // After a wrong command, nothing fits.
    if words.len() > 2 && commands_of_drip().find_subcommand(&words[1]).is_none() {
        return vec![];
    }
    let args = words.iter().map(OsString::from).collect();
    let at = words.len() - 1;
    let _ = WORDS.set(words);
    let here = std::env::current_dir().ok();
    let found = clap_complete::engine::complete(&mut commands_of_drip(), args, at, here.as_deref());
    let all: Vec<(String, String)> = found
        .unwrap_or_default()
        .iter()
        .filter_map(|it| {
            let about = it.get_help().map(ToString::to_string);
            let about = about.unwrap_or_default();
            let about = about.lines().next().unwrap_or("").to_string();
            Some((it.get_value().to_str()?.to_string(), about))
        })
        // A name can't be given back to the shell when it has more than one line.
        .filter(|(value, _)| value.starts_with(&last) && !value.contains('\n'))
        .collect();
    let is_option = |it: &(String, String)| it.0.starts_with('-');
    // Options come when somebody begins one, or when nothing else fits.
    if last.is_empty() && all.iter().any(|it| !is_option(it)) {
        return all.into_iter().filter(|it| !is_option(it)).collect();
    }
    all
}

fn of(value: impl Into<OsString>, about: &str) -> CompletionCandidate {
    let about = (!about.is_empty()).then(|| about.to_string().into());
    CompletionCandidate::new(value).help(about)
}

/// The `.drip` files before the cursor, expanding any folders.
fn files_before() -> Vec<PathBuf> {
    let words = WORDS.get().map_or(&[][..], |all| all);
    let before = words.split_last().map_or(&[][..], |it| it.1);
    let mut files = Vec::new();
    for word in before {
        let path = Path::new(word);
        if word.ends_with(".drip") {
            files.push(path.to_path_buf());
        } else if path.is_dir()
            && let Ok(found) = app::files_in(path)
        {
            files.extend(found.into_iter().map(PathBuf::from));
        }
    }
    files
}

/// The folder of the app before the cursor.
fn project() -> Option<PathBuf> {
    let file = files_before().into_iter().next()?;
    Some(app::home_of(&file, &app::Open::new()).0)
}

fn named(end: &'static str) -> PathCompleter {
    PathCompleter::any().filter(move |path| {
        let is_it = path.extension().is_some_and(|it| it == end);
        // What a plugin needs of the phone isn't written in the language.
        path.is_file() && is_it && !path.ends_with("plugin.drip")
    })
}

pub fn app_files() -> ArgValueCompleter {
    ArgValueCompleter::new(named("drip"))
}

pub fn manifests() -> ArgValueCompleter {
    ArgValueCompleter::new(named("xml"))
}

fn test_names() -> Vec<CompletionCandidate> {
    let mut seen = BTreeSet::new();
    let mut all = vec![];
    for file in files_before() {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        for item in &read_once(&text).file.items {
            if let ItemKind::Test(test) = &item.kind
                && seen.insert(test.name.clone())
            {
                all.push(of(&test.name, "test"));
            }
        }
    }
    all
}

pub fn tests() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| test_names())
}

/// `drip test` takes both. Without a file there are no tests yet.
pub fn test_files() -> ArgValueCompleter {
    ArgValueCompleter::new(|current: &OsStr| {
        let mut all = test_names();
        all.extend(named("drip").complete(current));
        all
    })
}

pub fn docs_names() -> ArgValueCompleter {
    ArgValueCompleter::new(|current: &OsStr| {
        let names = app::names().into_iter();
        let mut all: Vec<_> = names
            .map(|(name, plugin)| of(name, if plugin { "plugin" } else { "file" }))
            .collect();
        all.extend(named("drip").complete(current));
        all
    })
}

pub fn topics() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        let all = guide::TOPICS.iter();
        all.map(|(name, about, _)| of(*name, about)).collect()
    })
}

pub fn codes() -> ArgValueCompleter {
    ArgValueCompleter::new(|current: &OsStr| {
        // `e0` finds them too, because `drip explain e013` works.
        let small = current
            .to_str()
            .is_some_and(|it| it.starts_with('e') || it.starts_with('w'));
        let codes = explain::titles().filter_map(|it| it.split_once(' '));
        let codes = codes.map(|(code, about)| match small {
            true => of(code.to_lowercase(), about),
            false => of(code, about),
        });
        codes.collect()
    })
}

pub fn commands() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        let all = commands_of_drip();
        let all = all.get_subcommands().map(|it| {
            let about = it.get_about().map(ToString::to_string);
            let about = about.unwrap_or_default();
            of(it.get_name(), about.lines().next().unwrap_or(""))
        });
        all.collect()
    })
}

pub fn targets() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| targets::names().map(|it| of(it, "")).collect())
}

pub fn catalog_plugins() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        crate::plugin::catalog_names()
            .into_iter()
            .map(|(name, about)| of(name, &about))
            .collect()
    })
}

pub fn installed_plugins() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        crate::plugin::installed_names()
            .into_iter()
            .map(|(name, about)| of(name, &about))
            .collect()
    })
}

/// Versions of the releases that are here, the newest first.
pub fn releases() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        let Some(kept) = project().and_then(|it| Kept::read(&it.join("release")).ok()) else {
            return vec![];
        };
        let numbers: BTreeSet<u64> = kept.sent.iter().map(|it| it.number).collect();
        let numbers = numbers.into_iter().rev();
        numbers
            .map(|it| of(kept.history.version(it), &format!("release {it}")))
            .collect()
    })
}

/// The switches that the releases here declare.
pub fn switches() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        let Some(kept) = project().and_then(|it| Kept::read(&it.join("release")).ok()) else {
            return vec![];
        };
        let builds = kept.builds.iter().map(|it| &it.app.list);
        let lists = builds.chain(&kept.sent).flat_map(|it| &it.exports);
        let names = lists.filter(|it| it.plugin == "switches");
        let names: BTreeSet<&str> = names.map(|it| it.name.as_str()).collect();
        names.into_iter().map(|it| of(it, "switch")).collect()
    })
}

/// Only the server knows all channels. The app itself names the one that it was built for, and those that people can join.
pub fn channels() -> ArgValueCompleter {
    ArgValueCompleter::new(|_: &OsStr| {
        let Some(project) = project() else {
            return vec![];
        };
        let mut all = BTreeSet::new();
        for folder in [project.clone(), project.join("android")] {
            channels_in(&folder, &mut all);
        }
        all.iter().map(|it| of(it, "channel")).collect()
    })
}

fn channels_in(folder: &Path, all: &mut BTreeSet<String>) {
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        let is_code = path
            .extension()
            .is_some_and(|it| it == "drip" || it == "kt");
        let text = is_code
            .then(|| std::fs::read_to_string(&path).ok())
            .flatten();
        for line in text.iter().flat_map(|it| it.lines()) {
            let begins = ["Updates.join(", "channel = "];
            let after = begins.iter().find_map(|it| Some(line.split_once(it)?.1));
            // Every second part is between quotes.
            let names = after
                .into_iter()
                .flat_map(|it| it.split('"').skip(1).step_by(2));
            all.extend(names.filter(|it| !it.is_empty()).map(String::from));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_the_shell_reads_it() {
        let words = |line: &str| split(line).0;
        assert_eq!(words("drip"), ["drip"]);
        assert_eq!(words("drip  test "), ["drip", "test", ""]);
        assert_eq!(words("drip a\\ b \"c d\" 'e"), ["drip", "a b", "c d", "e"]);
        assert_eq!(split("drip \"it's").1, "\"it's");
        assert_eq!(split("drip channel main\\ a@").1, "main\\ a@");
    }

    #[test]
    fn a_name_comes_back_as_one_word() {
        assert_eq!(for_bash("it's 1 + 1", None), "it\\'s\\ 1\\ +\\ 1");
        assert_eq!(for_bash("a \"b\" $c", Some('"')), "a \\\"b\\\" \\$c");
        assert_eq!(zsh(&("a: b".into(), "test".into())), "a\\: b:test\n");
        assert_eq!(zsh(&("plugins/".into(), String::new())), "plugins/\n");
    }
}
