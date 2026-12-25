//! Warnings from plugins: what a check hears of a use, where its warning stands, what `drip fix` changes, and what happens when the
//! check itself goes wrong.

use drip_compiler::{
    Built, Checked, Error, Source, check_and_make, fix, format, ignored, warnings,
};

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const CAREFUL: &str = include_str!("plugins/careful.drip");
const PROGRAMS: &str = include_str!("warnings.txt");

/// The app, then each file after a line `>>> name` or `>>> name plugin`, and `careful`.
fn sources(text: &str) -> Vec<Source<'_>> {
    let source = |name, text, plugin| Source { name, text, plugin };
    let mut parts = text.split("\n>>> ");
    let mut all = vec![source("app", parts.next().unwrap(), false)];
    for part in parts {
        let (name, text) = part.split_once('\n').unwrap();
        let plugin = name.ends_with(" plugin");
        all.push(source(name.trim_end_matches(" plugin"), text, plugin));
    }
    all.push(source("careful", CAREFUL, true));
    all
}

fn off(sources: &[Source]) -> Vec<String> {
    let own = sources.iter().filter(|it| !it.plugin);
    own.flat_map(|it| ignored(it.text)).collect()
}

fn all(sources: &[Source]) -> (Checked, Vec<Error>) {
    let mut checked = check_and_make(sources, &maker::run);
    let mut errors = std::mem::take(&mut checked.errors);
    if let Some(app) = &checked.app {
        let made = &checked.made;
        errors.extend(warnings(app, sources, made, &off(sources), &maker::run));
    }
    (checked, errors)
}

/// What is said, and the lines that `drip fix` changes.
fn shown(text: &str) -> String {
    let sources = sources(text);
    let (checked, errors) = all(&sources);
    let files = sources.iter().map(|it| (it.name, it.text));
    let made = checked.made.iter().map(|it| (&*it.name, &*it.text));
    let files: Vec<(&str, &str)> = files.chain(made).collect();
    let mut out: String = errors.iter().map(|it| it.show_in(&files)).collect();
    let fixed = fix(&sources, &off(&sources), &maker::run);
    for (new, old) in fixed.iter().zip(&sources) {
        for (new, old) in new.lines().zip(old.text.lines()) {
            if new != old {
                out += &format!("fixed: {new}\n");
            }
        }
    }
    out
}

#[test]
fn each_program_gives_its_warnings() {
    let (mut wrong, mut new) = (String::new(), String::new());
    let (head, all) = PROGRAMS.split_once("\n=== ").unwrap();
    for case in all.split("\n=== ") {
        let (program, want) = case.split_once("\n--- gives\n").unwrap();
        let got = shown(program.split_once('\n').unwrap().1);
        new += &format!("\n=== {program}\n--- gives\n{}\n", got.trim_end());
        if got.trim_end() != want.trim_end() {
            wrong += &format!("{program}\ngave {got}\nnot  {want}\n\n");
        }
    }
    if std::env::var_os("DRIP_WRITE").is_some() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/warnings.txt");
        std::fs::write(file, format!("{head}{new}")).unwrap();
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn the_plugin_is_formatted() {
    assert_eq!(format(CAREFUL).unwrap(), CAREFUL);
}

/// The app is the same, whatever the plugin says of it, also when its check never ends.
#[test]
fn a_warning_changes_nothing_in_the_app() {
    let text = "use careful\nfn main() -> int { careful.endless(1) + careful.bug(1) }";
    let bytes = |plugin: &str| {
        let mut sources = sources(text);
        sources.last_mut().unwrap().text = plugin;
        let checked = check_and_make(&sources, &maker::run);
        let app = checked.app.unwrap();
        let main = app.decls.iter().position(|it| it.name == "main").unwrap();
        let built = drip_compiler::build(&app, &[main]);
        drip_code::encode(&built.unwrap_or_else(|_| panic!("no module")).module)
    };
    let without = CAREFUL
        .replace(" checked by for_ever", "")
        .replace(" checked by with_bug", "");
    assert_ne!(without, CAREFUL);
    assert!(bytes(CAREFUL) == bytes(&without));
}

/// Equal uses are looked at once, so a long app with one habit takes no longer.
#[test]
fn equal_uses_are_looked_at_once() {
    let calls = "careful.day(\"YYYY\")\n  ".repeat(500);
    let text = format!("use careful\nfn main() {{\n  {calls}careful.endless(1)\n}}\n");
    let calls = std::cell::Cell::new(0);
    let sources = sources(&text);
    let checked = check_and_make(&sources, &maker::run);
    let run = |built: &Built<'_>, start: &str| {
        calls.set(calls.get() + 1);
        maker::run(built, start)
    };
    let found = warnings(&checked.app.unwrap(), &sources, &[], &[], &run);
    assert_eq!((found.len(), calls.get()), (501, 2));
}

/// Batched `checked by` runs (>4 distinct calls) still report every warning and fall back cleanly when one checker bugs.
#[test]
fn batched_warnings_still_report_all_warnings_and_broken_checker() {
    let mut text = String::from("use careful\nfn main() -> int {\n");
    for i in 1..=6 {
        text += &format!("  careful.now(\"zone-{i}\")\n");
    }
    text += "  careful.day(\"YYYY\")\n  return careful.bug(1)\n}\n";
    let out = shown(&text);
    assert_eq!(out.matches("`now` goes away").count(), 6, "{out}");
    assert!(out.contains("`YYYY` is the year of the week"), "{out}");
    assert!(out.contains("with_bug"), "{out}");
}

/// Each use is looked at as if it were the only one, however many there are.
#[test]
fn a_check_never_finds_what_the_last_one_did() {
    let uses: Vec<String> = (1..=6).map(|n| format!("many.val({n})")).collect();
    let app = |plugin: &str| {
        format!(
            "use many\nfn main() -> int {{ {} }}\n>>> many plugin\n{plugin}",
            uses.join(" + ")
        )
    };
    let counts = "pub fn val(x: int) -> int checked by look { x }
fn look(of: Use) -> [UseWarning] {
  SEEN += 1
  return if SEEN > 1 { [UseWarning { code: 1, message: \"seen {SEEN}\" }] } else { [] }
}
";
    let state = app(&format!(
        "state seen = 0\n{}",
        counts.replace("SEEN", "seen")
    ));
    assert_eq!(shown(&state), "");
    let record = "type Counter { n: int }\nlet counter = Counter { n: 0 }\n";
    let record = app(&format!("{record}{}", counts.replace("SEEN", "counter.n")));
    assert_eq!(shown(&record), "");
    // One that gives nonsense isn't asked again, as with fewer uses.
    let wrong = app("pub fn val(x: int) -> int checked by look { x }
fn look(of: Use) -> [UseWarning] {
  match of.inputs[0].value {
    .Int(1) => [UseWarning { code: 1, message: \"one\" }]
    .Int(2) => [UseWarning { code: 0, message: \"zero\" }]
    _ => [UseWarning { code: 1, message: \"more\" }]
  }
}
");
    let out = shown(&wrong);
    assert_eq!(out.matches(": warning ").count(), 2, "{out}");
    assert!(!out.contains("more"), "{out}");
}
