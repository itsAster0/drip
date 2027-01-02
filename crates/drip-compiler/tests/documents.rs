//! The code in the documents is right: all of it has the types and names that it needs, and what can run gives what the text says.
//!
//! A block stands in the document as a reader wants to see it. `documents.txt` has the names around it, and `claims.txt` what
//! the text beside the blocks says. A block that has to be refused says so after its fence: "```drip W01".

use drip_code::Bug;
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{
    Looked, Source, Why, build_to_run, check_and_make, format, read, read_fragment,
};
use drip_engine::window::Seen;
use drip_vm::Limits;
use live::{MadeUp, Outcome};
use std::collections::BTreeSet;

// Every test runs with its `earlier { }`, so the shorter `run` isn't used here.
#[expect(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const DOCUMENTS: [(&str, &str); 32] = [
    ("README.md", include_str!("../../../README.md")),
    ("spec.md", include_str!("../../../docs/spec.md")),
    ("guide.md", include_str!("../../../docs/guide/guide.md")),
    ("habits.md", include_str!("../../../docs/guide/habits.md")),
    ("types.md", include_str!("../../../docs/guide/types.md")),
    ("errors.md", include_str!("../../../docs/guide/errors.md")),
    ("sources.md", include_str!("../../../docs/guide/sources.md")),
    (
        "connections.md",
        include_str!("../../../docs/guide/connections.md"),
    ),
    ("sockets.md", include_str!("../../../docs/guide/sockets.md")),
    ("uploads.md", include_str!("../../../docs/guide/uploads.md")),
    ("state.md", include_str!("../../../docs/guide/state.md")),
    ("workers.md", include_str!("../../../docs/guide/workers.md")),
    ("slow.md", include_str!("../../../docs/guide/slow.md")),
    ("screens.md", include_str!("../../../docs/guide/screens.md")),
    ("looks.md", include_str!("../../../docs/guide/looks.md")),
    ("plugins.md", include_str!("../../../docs/guide/plugins.md")),
    ("phone.md", include_str!("../../../docs/guide/phone.md")),
    ("camera.md", include_str!("../../../docs/guide/camera.md")),
    ("sound.md", include_str!("../../../docs/guide/sound.md")),
    ("extend.md", include_str!("../../../docs/guide/extend.md")),
    (
        "settings.md",
        include_str!("../../../docs/guide/settings.md"),
    ),
    ("tests.md", include_str!("../../../docs/guide/tests.md")),
    ("sim.md", include_str!("../../../docs/guide/sim.md")),
    ("release.md", include_str!("../../../docs/guide/release.md")),
    (
        "switches.md",
        include_str!("../../../docs/guide/switches.md"),
    ),
    ("counts.md", include_str!("../../../docs/guide/counts.md")),
    ("views.md", include_str!("../../../docs/views.md")),
    ("forms.md", include_str!("../../../docs/forms.md")),
    ("editing.md", include_str!("../../../docs/editing.md")),
    ("pages.md", include_str!("../../../docs/pages.md")),
    ("arrive.md", include_str!("../../../docs/arrive.md")),
    ("flow.md", include_str!("../../../docs/flow.md")),
];
const EXAMPLES: [(&str, &str); 3] = [
    (
        "attendance",
        include_str!("../../../docs/examples/attendance.drip"),
    ),
    ("signin", include_str!("../../../docs/examples/signin.drip")),
    ("chat", include_str!("../../../docs/examples/chat.drip")),
];

const AROUND: &str = include_str!("documents.txt");
const CLAIMS: &str = include_str!("claims.txt");

/// Stand-ins for the plugins, and for files of the app. The ones in `plugins/` are the real ones.
const OTHERS: [(&str, &str, bool); 28] = [
    // The bridge that some of the others are written with.
    ("os", include_str!("../../../plugins/os/os.drip"), true),
    ("audio", include_str!("../../../plugins/audio.drip"), true),
    (
        "sensors",
        include_str!("../../../plugins/sensors.drip"),
        true,
    ),
    (
        "battery",
        include_str!("../../../plugins/battery.drip"),
        true,
    ),
    (
        "network",
        include_str!("../../../plugins/network.drip"),
        true,
    ),
    ("apps", include_str!("../../../plugins/apps.drip"), true),
    (
        "clipboard",
        include_str!("../../../plugins/clipboard.drip"),
        true,
    ),
    ("unlock", include_str!("../../../plugins/unlock.drip"), true),
    ("pick", include_str!("../../../plugins/pick.drip"), true),
    ("share", include_str!("../../../plugins/share.drip"), true),
    ("lines", include_str!("../../../plugins/lines.drip"), true),
    (
        "sockets",
        include_str!("../../../plugins/sockets.drip"),
        true,
    ),
    (
        "switches",
        include_str!("../../../plugins/switches.drip"),
        true,
    ),
    ("json", include_str!("../../../plugins/json.drip"), true),
    ("design", include_str!("../../../plugins/design.drip"), true),
    ("edit", include_str!("../../../plugins/edit.drip"), true),
    ("form", include_str!("../../../plugins/form.drip"), true),
    ("flow", include_str!("../../../plugins/flow.drip"), true),
    ("counts", include_str!("../../../plugins/counts.drip"), true),
    ("http", include_str!("plugins/http.drip"), true),
    ("alerts", include_str!("plugins/alerts.drip"), true),
    ("push", include_str!("plugins/push.drip"), true),
    (
        "camera",
        include_str!("../../../plugins/camera/camera.drip"),
        true,
    ),
    ("captcha", include_str!("plugins/captcha.drip"), true),
    ("background", include_str!("plugins/background.drip"), true),
    ("bus", include_str!("plugins/bus.drip"), false),
    ("vtop", include_str!("plugins/vtop.drip"), false),
    ("vtop_pages", include_str!("plugins/vtop_pages.drip"), false),
];

/// `outbox` needs the real plugin for jobs, so whoever uses it gets both.
const FOR_OUTBOX: [(&str, &str); 2] = [
    (
        "background",
        include_str!("../../../plugins/background.drip"),
    ),
    ("outbox", include_str!("../../../plugins/outbox.drip")),
];

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

struct Block {
    document: &'static str,
    line: usize,
    code: String,
    /// The code of its mistake, when it has to have one.
    refused: Option<String>,
}

impl Block {
    fn place(&self) -> String {
        format!("{}, block at {}", self.document, self.line)
    }
}

/// Every block of code in the documents.
fn blocks() -> Vec<Block> {
    let mut blocks = vec![];
    for (document, text) in DOCUMENTS {
        let mut open: Option<Block> = None;
        for (at, line) in text.lines().enumerate() {
            if let Some(fence) = line.strip_prefix("```") {
                match open.take() {
                    Some(block) => blocks.push(block),
                    None => {
                        open = Some(Block {
                            document,
                            line: at + 2,
                            code: String::new(),
                            refused: fence.strip_prefix("drip ").map(str::to_string),
                        });
                    }
                }
            } else if let Some(block) = &mut open {
                block.code.push_str(line);
                block.code.push('\n');
            }
        }
        assert!(open.is_none(), "{document}: a block has no end");
    }
    blocks
}

/// The entries of `documents.txt` or `claims.txt`: what is after `=== `, and the lines below it.
fn entries(text: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    let entries = text.split("=== ").skip(1);
    entries.map(|entry| entry.split_once('\n').unwrap())
}

/// `let n = f() // = 3` says what comes out, so it's compared.
fn compared(code: &str) -> String {
    let line = |line: &str| {
        let parts = line.split_once("// = ").and_then(|(code, value)| {
            let name = code.trim_start().strip_prefix("let ")?.split(' ').next()?;
            Some(format!(
                "{}  check({name} == {value})\n",
                code.trim_end_matches(' ')
            ))
        });
        parts.unwrap_or_else(|| format!("{line}\n"))
    };
    code.lines().map(line).collect()
}

/// The block with what is around it. Each `HERE` takes one part of it, up to an empty line, and a `HERE` alone takes all.
fn placed(block: &str, around: &str) -> String {
    let markers = around.matches("HERE\n").count();
    let parts: Vec<&str> = match markers {
        0 => return format!("{block}\n{around}"),
        1 => vec![block],
        _ => block.split("\n\n").collect(),
    };
    assert_eq!(parts.len(), markers, "parts of\n{block}");
    let mut parts = parts.into_iter();
    let mut out = String::new();
    for line in around.lines() {
        if line.trim() == "HERE" {
            out += parts.next().unwrap();
        } else {
            out += line;
        }
        out.push('\n');
    }
    out
}

/// A block is a file with this name, because the keys of saved values have the name of a file, which has no spaces.
const FILE: &str = "page";

/// The files in `code`, where `>>> name` starts another one. They come before the stand-ins with the same name.
fn sources<'t>(name: &'t str, code: &'t str) -> Vec<Source<'t>> {
    let mut sources: Vec<Source> = vec![];
    for (at, part) in code.split(">>> ").enumerate() {
        let (name, text) = if at == 0 {
            (name, part)
        } else {
            part.split_once('\n').unwrap()
        };
        if text.is_empty() {
            continue;
        }
        let (name, plugin) = name
            .strip_suffix(" plugin")
            .map_or((name, false), |name| (name, true));
        sources.push(Source { name, text, plugin });
    }
    if code.lines().any(|line| line == "use outbox") {
        let plugin = true;
        sources.extend(FOR_OUTBOX.map(|(name, text)| Source { name, text, plugin }));
    }
    for (name, text, plugin) in OTHERS {
        if !sources.iter().any(|source| source.name == name) {
            sources.push(Source { name, text, plugin });
        }
    }
    sources
}

struct Checked {
    app: Option<App>,
    codes: BTreeSet<String>,
    shown: String,
}

fn checked(sources: &[Source]) -> Checked {
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let checked = check_and_make(sources, &maker::run);
    Checked {
        app: checked.app,
        codes: checked
            .errors
            .iter()
            .map(|error| error.code.to_string())
            .collect(),
        shown: checked.errors.iter().map(|it| it.show_in(&files)).collect(),
    }
}

/// Runs the tests of the app's files. Gives how many passed, and what went wrong with the others. A test that needs sources or screens
/// can't run yet and is left out.
fn run(app: &App) -> (usize, String) {
    let tests: Vec<usize> = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Test(_)))
        .collect();
    let mut built = build_to_run(app, &tests).unwrap_or_else(|errors| panic!("{errors:?}"));
    let (mut passed, mut wrong) = (0, String::new());
    for (at, &id) in tests.iter().enumerate() {
        let name = &app.decls[id].name;
        if let Err(errors) = &built.runs[at].func {
            if let Some(error) = errors.iter().find(|error| error.code != "E100") {
                wrong += &format!("{name}: {}\n", error.message);
            }
            continue;
        }
        let results = match live::run_test(
            &built.module,
            &built.runs[at].earlier,
            &built.runs[at].start,
            LIMITS,
            &mut MadeUp { left: 100_000 },
            &mut Seen::default(),
            live::Eyes::default(),
        ) {
            Outcome::Gave(results) => results,
            Outcome::Bug(failure) => {
                let why = match failure.bug {
                    Bug::Stop(number) => built.stop(number).unwrap_or("").to_string(),
                    bug => format!("{bug:?}"),
                };
                wrong += &format!("{name}: bug {why}\n");
                continue;
            }
            Outcome::Stopped | Outcome::TooLong(_) => {
                wrong += &format!("{name}: stopped\n");
                continue;
            }
            Outcome::Needs(effect) => {
                wrong += &format!("{name}: needs {effect}\n");
                continue;
            }
        };
        match built.failed(id, &results).map(|(_, why)| why) {
            None => passed += 1,
            Some(Why::Error(message)) => wrong += &format!("{name}: {message}\n"),
            Some(Why::Check(halves)) => {
                wrong += &match &halves[0].looked {
                    Looked::Sides(left, right) => format!("{name}: {left} == {right}\n"),
                    _ => format!("{name}: a check is false\n"),
                };
            }
        }
    }
    (passed, wrong)
}

#[test]
fn blocks_are_right() {
    let (mut wrong, mut passed) = (String::new(), 0);
    let mut unused: BTreeSet<&str> = entries(AROUND).map(|(name, _)| name).collect();
    let (mut document, mut before) = ("", String::new());
    for block in blocks() {
        let code = compared(&block.code);
        if document != block.document {
            (document, before) = (block.document, String::new());
        }
        before = format!("{before}{code}\n");
        let first = block.code.lines().next().unwrap();
        let key = format!("{document}: {first}");
        let around = entries(AROUND).find(|(name, _)| *name == key);
        if let Some((name, _)) = around {
            assert!(unused.remove(name), "two blocks begin with {name}");
        }
        let around = around.map_or("", |(_, around)| around);
        let place = block.place();
        // A block is whole with what is around it, or goes on where the ones before it on the page ended.
        let mut result = checked(&sources(FILE, &placed(&code, around)));
        if result.app.is_none() && !around.contains("HERE\n") {
            result = checked(&sources(FILE, &placed(&before, around)));
        }
        if result.codes != block.refused.clone().into_iter().collect() {
            let expected = block.refused.as_deref().unwrap_or("nothing");
            wrong += &format!("{place} should give {expected}:\n{}\n", result.shown);
        } else if let Some(app) = &result.app {
            let (good, bad) = run(app);
            passed += good;
            if !bad.is_empty() {
                wrong += &format!("{place}: {bad}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
    assert!(unused.is_empty(), "no block begins like these: {unused:?}");
    assert!(passed >= 17, "only {passed} tests ran");
}

/// Each claim is a sentence of a document, with a test for it. After `bug` it has to stop with one.
#[test]
fn the_text_is_right() {
    let mut wrong = String::new();
    for (head, code) in entries(CLAIMS) {
        let (bug, claim) = head
            .strip_prefix("bug ")
            .map_or((false, head), |claim| (true, claim));
        let (document, sentence) = claim.split_once(": ").unwrap();
        let (_, text) = DOCUMENTS
            .iter()
            .find(|(name, _)| *name == document)
            .unwrap();
        // A sentence can go over the end of a line.
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !flat.contains(sentence) {
            wrong += &format!("{document} doesn't say: {sentence}\n");
        }
        let (top, body) = code.split_once("---\n").unwrap_or(("", code));
        let code = format!("{top}test \"it\" {{\n{body}}}\n");
        let result = checked(&sources("claim", &code));
        let Some(app) = &result.app else {
            wrong += &format!("{claim}:\n{}\n", result.shown);
            continue;
        };
        let (passed, bad) = run(app);
        if (passed == 1) == bug || bad.starts_with("it: bug") != bug {
            wrong += &format!("{claim}: {passed} passed. {bad}\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn examples_are_right() {
    for (name, text) in EXAMPLES {
        let result = checked(&sources(name, text));
        assert_eq!(result.shown, "");
        let (passed, wrong) = run(&result.app.unwrap());
        assert_eq!(wrong, "");
        assert_eq!(passed, if name == "attendance" { 4 } else { 2 });
    }
}

#[test]
fn examples_are_formatted() {
    for (name, source) in EXAMPLES {
        let formatted = format(source).unwrap();
        for (line, (left, right)) in source.lines().zip(formatted.lines()).enumerate() {
            // The formatter puts one space before a comment that stands alone behind code.
            let code = |line: &str| {
                line.split("//")
                    .map(|part| part.trim_end().to_string())
                    .collect::<Vec<_>>()
            };
            assert_eq!(code(left), code(right), "{name}, line {}", line + 1);
        }
        assert_eq!(source.lines().count(), formatted.lines().count());
    }
}

#[test]
fn every_block_can_be_read_alone() {
    let mut shown = String::new();
    for block in blocks() {
        for error in read_fragment(&block.code).errors {
            shown += &error.show(&block.place(), &block.code);
        }
    }
    assert_eq!(shown, "");
}

#[test]
fn whole_files_in_the_documents_can_be_formatted() {
    let mut files = 0;
    for block in blocks() {
        if !read(&block.code).errors.is_empty() {
            continue;
        }
        let once = format(&block.code).unwrap();
        files += 1;
        assert_eq!(format(&once).unwrap(), once, "{}", block.place());
    }
    assert!(files >= 30, "only {files} files");
}
