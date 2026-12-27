//! `drip lsp`, asked as an editor does. `@` in a file marks the place that is asked for.

#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "../src/lsp/wire.rs"]
mod wire;

use drip_engine::release::{Key, List, Type};
use json::text;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use wire::{Json, path_of, receive, uri_of};

struct Editor {
    server: Child,
    to: ChildStdin,
    comes: Receiver<String>,
    folder: PathBuf,
    asked: usize,
}

/// Longer than anything takes, also beside other tests.
const LONG: Duration = Duration::from_secs(60);

impl Editor {
    /// Starts the server for a folder that has these files.
    fn new(test: &str, files: &[(&str, &str)]) -> Editor {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("lsp {test} बस"));
        let _ = std::fs::remove_dir_all(&folder);
        for (name, source) in files {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).unwrap();
        }
        let mut server = Command::new(env!("CARGO_BIN_EXE_drip"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut from = BufReader::new(server.stdout.take().unwrap());
        let (sender, comes) = channel();
        std::thread::spawn(move || {
            while let Some(message) = receive(&mut from) {
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        let to = server.stdin.take().unwrap();
        let mut editor = Editor {
            server,
            to,
            comes,
            folder,
            asked: 0,
        };
        let can = r#"{"capabilities":{"textDocument":{"completion":{"completionItem":{"snippetSupport":true}}}}}"#;
        let can = editor.ask("initialize", can);
        assert_eq!(
            can.get("capabilities").get("positionEncoding").text(),
            Some("utf-16")
        );
        editor.tell("initialized", "{}");
        editor
    }

    fn send(&mut self, message: &str) {
        write!(
            self.to,
            "Content-Length: {}\r\n\r\n{message}",
            message.len()
        )
        .unwrap();
    }

    fn tell(&mut self, method: &str, params: &str) {
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","method":"{method}","params":{params}}}"#
        ));
    }

    fn next(&mut self) -> Json {
        let message = self
            .comes
            .recv_timeout(LONG)
            .expect("the server says nothing");
        Json::read(&message).unwrap_or_else(|| panic!("no JSON: {message}"))
    }

    /// The whole answer, which can be an error.
    fn answer(&mut self, method: &str, params: &str) -> Json {
        self.asked += 1;
        let id = self.asked;
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#
        ));
        loop {
            let message = self.next();
            if message.get("id").number() == Some(id) && message.get("method") == &Json::Null {
                return message;
            }
        }
    }

    fn ask(&mut self, method: &str, params: &str) -> Json {
        let answer = self.answer(method, params);
        assert_eq!(answer.get("error"), &Json::Null, "{method}");
        answer.get("result").clone()
    }

    fn uri(&self, name: &str) -> String {
        uri_of(&self.folder.join(name))
    }

    fn open(&mut self, name: &str, source: &str) {
        let (uri, source) = (self.uri(name), text(source));
        self.tell("textDocument/didOpen", &format!(r#"{{"textDocument":{{"uri":"{uri}","languageId":"drip","version":1,"text":{source}}}}}"#));
    }

    fn change(&mut self, name: &str, range: Option<&str>, new: &str) {
        let (uri, new) = (self.uri(name), text(new));
        let range = range.map_or(String::new(), |it| format!(r#""range":{it},"#));
        self.tell("textDocument/didChange", &format!(r#"{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{{range}"text":{new}}}]}}"#));
    }

    /// Asks for the place in a file with a mark.
    fn at(&self, name: &str, marked: &str, more: &str) -> String {
        let before = &marked[..marked.find('@').unwrap()];
        let line = before.matches('\n').count();
        let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
        format!(
            r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":{line},"character":{character}}}{more}}}"#,
            self.uri(name)
        )
    }

    /// The next messages for this file, each with its line and its first character.
    fn said(&mut self, name: &str) -> Vec<String> {
        let uri = self.uri(name);
        loop {
            let message = self.next();
            let params = message.get("params");
            if message.get("method").text() == Some("textDocument/publishDiagnostics")
                && params.get("uri").text() == Some(&uri)
            {
                return params.get("diagnostics").list().iter().map(said).collect();
            }
        }
    }

    fn ends(mut self) {
        assert_eq!(self.ask("shutdown", "null"), Json::Null);
        self.tell("exit", "null");
        assert!(self.server.wait().unwrap().success());
    }
}

fn said(message: &Json) -> String {
    let start = message.get("range").get("start");
    let number = |it: &Json| it.number().unwrap();
    let code = message.get("code").text().unwrap();
    let text = message.get("message").text().unwrap();
    format!(
        "{}:{} {code} {text}",
        number(start.get("line")),
        number(start.get("character"))
    )
}

/// The text with the changes that the server gave for this file.
fn changed(source: &str, edit: &Json, uri: &str) -> String {
    let edits = if edit.list().is_empty() {
        edit.get("changes").get(uri)
    } else {
        edit
    };
    let places = wire::Places::new(source);
    let mut edits: Vec<_> = edits
        .list()
        .iter()
        .map(|it| {
            (
                places.span(it.get("range")).unwrap(),
                it.get("newText").text().unwrap(),
            )
        })
        .collect();
    edits.sort_by_key(|it| it.0.start);
    let mut out = source.to_string();
    for (span, new) in edits.iter().rev() {
        out.replace_range(span.start..span.end, new);
    }
    out
}

fn plugin(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../drip-compiler/tests/plugins");
    std::fs::read_to_string(path.join(name)).unwrap()
}

#[test]
fn mistakes_come_and_go_while_typing() {
    let good = "let bus = \"🚌 बस\"\nlet size = 3\n";
    let mut editor = Editor::new(
        "typing",
        &[
            ("main.drip", good),
            ("other.drip", "use main\nlet a: text = main.size\n"),
        ],
    );
    editor.open("main.drip", good);
    // Nobody has opened this one.
    assert_eq!(editor.said("other.drip").len(), 1);
    let line = "let bus = \"🚌 बस {none}\"";
    editor.change("main.drip", None, &format!("{line}\nlet size = 3\n"));
    let said = editor.said("main.drip");
    let at = line.find("none").unwrap();
    let units = line[..at].encode_utf16().count();
    assert!(
        said.len() == 1 && said[0].contains(&format!("0:{units} ")),
        "{said:?} not at {units}"
    );
    // One letter, by its place: the file can't be read for a moment.
    let range = r#"{"start":{"line":1,"character":4},"end":{"line":1,"character":8}}"#;
    editor.change("main.drip", Some(range), "");
    assert!(editor.said("main.drip")[0].starts_with("1:"));
    editor.change("main.drip", None, good);
    assert_eq!(editor.said("main.drip"), [""; 0]);
    editor.ends();
}

#[test]
fn it_says_the_same_as_the_check() {
    let app = "use careful\nuse pane.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: outing.Draft) -> int { it.place }\nfn g() -> int { nothing(\"बस\") }\n";
    let warned = "fn f(name: text) -> text { let a = 1  return tr(\"Hello {name}\") }\n";
    let texts = "Hello {name}\n  = नमस्ते {who}\n";
    for (test, source) in [("same", app), ("same later", warned)] {
        let careful = plugin("careful.drip");
        let pane = plugin("pane.drip");
        let files = [
            ("main.drip", source),
            ("plugins/careful.drip", &careful),
            ("plugins/pane.drip", &pane),
            ("texts/hi.txt", texts),
        ];
        let mut editor = Editor::new(test, &files);
        let out = Command::new(env!("CARGO_BIN_EXE_drip"))
            .args(["check", "main.drip", "--json"])
            .current_dir(&editor.folder)
            .output()
            .unwrap();
        let check = Json::read(&String::from_utf8(out.stdout).unwrap()).unwrap();
        let check = check.get("messages").list().iter();
        let check = check.map(|it| {
            let fix = it
                .get("fix")
                .text()
                .map_or(String::new(), |fix| format!("\nFix: {fix}"));
            (
                it.get("file").text().unwrap().to_string(),
                format!(
                    "{} {}{fix}",
                    it.get("code").text().unwrap(),
                    it.get("message").text().unwrap()
                ),
            )
        });
        let mut check: Vec<(String, String)> = check.collect();
        assert!(!check.is_empty());
        editor.open("main.drip", source);
        let mut all = vec![];
        while all.len() < check.len() {
            let message = editor.next();
            let params = message.get("params");
            let path = path_of(params.get("uri").text().unwrap()).unwrap();
            let file = path
                .strip_prefix(&editor.folder)
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            let said = params.get("diagnostics").list().iter().map(said);
            all.extend(said.map(|it| (file.clone(), it.split_once(' ').unwrap().1.to_string())));
        }
        check.sort();
        all.sort();
        assert_eq!(all, check);
        editor.ends();
    }
}

#[test]
fn names_are_known_after_an_emoji() {
    let main = "/// How many 🚌 come.\nlet size = 3\nfn f() -> text { \"🚌 बस {si@ze}\" }\n";
    let other = "use main\nuse http\nfn g(it: http.Page) -> int { main.size }\n";
    let http = plugin("http.drip");
    let plain = main.replacen('@', "", 1);
    let other_marked = other.replacen("http.Page", "http.Pa@ge", 1);
    let main_pub = plain.replacen("let size", "pub let size", 1);
    let mut editor = Editor::new(
        "names",
        &[
            ("main.drip", &main_pub),
            ("other.drip", other),
            ("plugins/http.drip", &http),
        ],
    );
    editor.open("main.drip", &main_pub);
    editor.open("other.drip", other);
    let place = editor.at("main.drip", main, "");
    let hover = editor.ask("textDocument/hover", &place);
    let shown = hover.get("contents").get("value").text().unwrap();
    assert!(
        shown.contains("```drip\nlet size: int = 3\n```") && shown.contains("How many 🚌 come."),
        "{shown}"
    );
    let made = editor.ask("textDocument/definition", &place);
    assert_eq!(made.get("uri").text().unwrap(), editor.uri("main.drip"));
    let all = editor.at(
        "main.drip",
        main,
        r#","context":{"includeDeclaration":true}"#,
    );
    assert_eq!(editor.ask("textDocument/references", &all).list().len(), 3);
    let place = editor.at("main.drip", main, r#","newName":"most""#);
    let edit = editor.ask("textDocument/rename", &place);
    assert_eq!(
        changed(&main_pub, &edit, &editor.uri("main.drip")),
        main_pub.replace("size", "most")
    );
    assert_eq!(
        changed(other, &edit, &editor.uri("other.drip")),
        other.replace("size", "most")
    );
    // Into a plugin, and into the language.
    let place = editor.at("other.drip", &other_marked, "");
    let made = editor.ask("textDocument/definition", &place);
    assert_eq!(
        made.get("uri").text().unwrap(),
        editor.uri("plugins/http.drip")
    );
    let refused = editor.answer("textDocument/prepareRename", &place);
    assert!(
        refused
            .get("error")
            .get("message")
            .text()
            .unwrap()
            .contains("the plugin `http`")
    );
    let code = "fn f() { wa@it(1s) }\n";
    editor.change("main.drip", None, &code.replace('@', ""));
    let place = editor.at("main.drip", code, "");
    let made = editor.ask("textDocument/definition", &place);
    let path = path_of(made.get("uri").text().unwrap()).unwrap();
    let language = std::fs::read_to_string(&path).unwrap();
    let line = made.get("range").get("start").get("line").number().unwrap();
    assert!(language.lines().nth(line).unwrap().contains("fn wait("));
    editor.ends();
    assert!(!path.exists());
}

#[test]
fn it_offers_changes_and_names() {
    let code = "enum Day { Mon, Tue }\nfn many(n: int) -> int { n }\nfn f(it: Day) -> bool { it == .T@ }\n";
    let plain = code.replace('@', "");
    let mut editor = Editor::new(
        "offers",
        &[
            ("main.drip", &plain),
            ("other.drip", ""),
            ("plugins/http.drip", &plugin("http.drip")),
        ],
    );
    editor.open("main.drip", &plain);
    let place = editor.at("main.drip", code, "");
    let items = editor.ask("textDocument/completion", &place);
    let find = |items: &Json, label: &str| {
        items
            .list()
            .iter()
            .find(|it| it.get("label").text() == Some(label))
            .cloned()
    };
    let tue = find(&items, ".Tue").expect("no .Tue");
    let edit = Json::List(vec![tue.get("textEdit").clone()]);
    assert_eq!(changed(&plain, &edit, ""), plain.replace(".T ", ".Tue "));

    let code = "fn many(n: int) -> int { n }\nfn f() -> int { ma@ }\n";
    editor.change("main.drip", None, &code.replace('@', ""));
    let place = editor.at("main.drip", code, "");
    let many = find(&editor.ask("textDocument/completion", &place), "many(..)").expect("no many");
    assert_eq!(many.get("textEdit").get("newText").text(), Some("many($0)"));

    let code = "type Room { name: text }\nfn f(it: Room?) -> text? { it?.@ }\n";
    editor.change("main.drip", None, &code.replace('@', ""));
    let place = editor.at("main.drip", code, "");
    let name = find(&editor.ask("textDocument/completion", &place), "name").expect("no name");
    let edit = Json::List(vec![name.get("textEdit").clone()]);
    assert_eq!(
        changed(&code.replace('@', ""), &edit, ""),
        code.replace('@', "name")
    );

    editor.change("main.drip", None, "use \n");
    let place = editor.at("main.drip", "use @\n", "");
    let items = editor.ask("textDocument/completion", &place);
    let names: Vec<_> = items
        .list()
        .iter()
        .map(|it| it.get("label").text().unwrap())
        .collect();
    assert_eq!(names, ["http", "other"]);

    // The change of `drip fix`, and all of them.
    let wrong = "let size = 3\nfn f() -> int { sise }\nfn g() -> int { sise + 1 }\n";
    editor.change("main.drip", None, wrong);
    let uri = editor.uri("main.drip");
    let range = r#"{"start":{"line":1,"character":17},"end":{"line":1,"character":17}}"#;
    let asks = |only: &str| {
        format!(
            r#"{{"textDocument":{{"uri":"{uri}"}},"range":{range},"context":{{"diagnostics":[]{only}}}}}"#
        )
    };
    let one = editor.ask("textDocument/codeAction", &asks(r#","only":["quickfix"]"#));
    assert_eq!(one.list().len(), 1);
    assert!(changed(wrong, one.list()[0].get("edit"), &uri).contains("fn f() -> int { size }"));
    let all = editor.ask("textDocument/codeAction", &asks(r#","only":["source"]"#));
    assert_eq!(
        changed(wrong, all.list()[0].get("edit"), &uri),
        wrong.replace("sise", "size")
    );
    editor.ends();
}

#[test]
fn it_formats_and_shows_the_shape() {
    let ugly = "let a = \"🚌\"\nlet   b=2\ntype Stop { id: int }\nlet c = 3\n";
    let mut editor = Editor::new("shape", &[("main.drip", ugly)]);
    editor.open("main.drip", ugly);
    let uri = editor.uri("main.drip");
    let document = format!(
        r#"{{"textDocument":{{"uri":"{uri}"}},"options":{{"tabSize":2,"insertSpaces":true}}}}"#
    );
    let edits = editor.ask("textDocument/formatting", &document);
    assert_eq!(
        changed(ugly, &edits, &uri),
        ugly.replace("   b=2", " b = 2")
    );
    let start = edits.list()[0]
        .get("range")
        .get("start")
        .get("line")
        .number();
    assert_eq!(start, Some(1));
    let shape = editor.ask("textDocument/documentSymbol", &document);
    let names: Vec<_> = shape
        .list()
        .iter()
        .map(|it| it.get("name").text().unwrap())
        .collect();
    assert_eq!(names, ["a", "b", "Stop", "c"]);
    assert_eq!(
        shape.list()[2].get("children").list()[0].get("name").text(),
        Some("id")
    );
    editor.change("main.drip", None, "let a = \n");
    assert_eq!(
        editor.ask("textDocument/formatting", &document),
        Json::List(vec![])
    );
    editor.ends();
}

#[test]
fn a_new_name_keeps_what_phones_have_saved() {
    let main = "saved week@ly = false\nfn f() { weekly = true }\n";
    let plain = main.replace('@', "");
    let mut editor = Editor::new(
        "released",
        &[("main.drip", &plain), ("release/sent/1.list", "")],
    );
    editor.open("main.drip", &plain);
    let place = editor.at("main.drip", main, r#","newName":"often""#);
    let refused = editor.answer("textDocument/rename", &place);
    let why = refused.get("error").get("message").text().unwrap();
    assert!(
        why.contains("What phones have saved can't be read"),
        "{why}"
    );

    let list = List {
        app: "app".into(),
        made_for: "build".into(),
        key: Key {
            turn: 0,
            public: vec![1],
        },
        saved: [("main.weekly".to_string(), Type::Bool)].into(),
        ..List::default()
    };
    let list = list.encode().unwrap();
    std::fs::write(editor.folder.join("release/sent/1.list"), list).unwrap();
    let edit = editor.ask("textDocument/rename", &place);
    let want = "saved often = false was weekly\nfn f() { often = true }\n";
    assert_eq!(changed(&plain, &edit, &editor.uri("main.drip")), want);
    editor.ends();
}

#[test]
fn wrong_questions_get_an_answer() {
    let mut editor = Editor::new("wrong", &[]);
    let answer = editor.answer("textDocument/unknown", "{}");
    assert_eq!(answer.get("error").get("code"), &Json::Num(-32601.0));
    editor.tell("unknown/thing", "{}");
    editor.send("{no json");
    assert_eq!(editor.next().get("error").get("code"), &Json::Num(-32700.0));
    for method in [
        "hover",
        "definition",
        "references",
        "rename",
        "completion",
        "formatting",
        "documentSymbol",
        "codeAction",
        "prepareRename",
    ] {
        let method = format!("textDocument/{method}");
        for params in [
            "null",
            r#"{"textDocument":{"uri":"untitled:1"},"position":{"line":0,"character":0}}"#,
            r#"{"textDocument":{"uri":"file:///nowhere/a.drip"},"position":{"line":-1,"character":1e99}}"#,
        ] {
            assert_eq!(editor.ask(&method, params), Json::Null, "{method} {params}");
        }
    }
    editor.ends();

    // An editor that goes away without a word.
    let mut editor = Editor::new("gone", &[]);
    drop(editor.to);
    assert!(!editor.server.wait().unwrap().success());
}

/// Files that are damaged in any way, with a question at any place in each.
#[test]
fn damaged_files_never_stop_it() {
    let mut random = 7u64;
    let mut below = |count: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % count.max(1) as u64) as usize
    };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples");
    let good = ["attendance.drip", "signin.drip"]
        .map(|it| std::fs::read_to_string(examples.join(it)).unwrap());
    let mut editor = Editor::new("damage", &[]);
    editor.open("main.drip", &good[0]);
    let uri = editor.uri("main.drip");
    let pieces = [
        "🚌",
        "\"",
        "{",
        "}",
        "(",
        "बस",
        "\n",
        ".",
        "tr(\"",
        "fn ",
        "use ",
        "\r\n",
        "@",
        "\\",
        "/*",
        "type A { a: A }",
    ];
    for round in 0..250 {
        if round % 25 == 0 {
            editor.change("main.drip", None, &good[below(2)]);
        }
        // Places outside of the file are wrong too, and the server takes the nearest one.
        let (line, character, more) = (below(150), below(60), below(3));
        let range = format!(
            r#"{{"start":{{"line":{line},"character":{character}}},"end":{{"line":{},"character":{}}}}}"#,
            line + more,
            below(60)
        );
        editor.change("main.drip", Some(&range), pieces[below(pieces.len())]);
        let methods = [
            "hover",
            "definition",
            "references",
            "rename",
            "completion",
            "formatting",
            "documentSymbol",
            "codeAction",
            "prepareRename",
        ];
        let method = methods[below(methods.len())];
        let (line, character) = (below(150), below(60));
        editor.answer(
            &format!("textDocument/{method}"),
            &format!(r#"{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":{line},"character":{character}}},"newName":"other","range":{range},"context":{{"diagnostics":[],"includeDeclaration":true}}}}"#),
        );
    }
    editor.ends();
}

/// How long an answer takes after one letter in an app of 10,000 lines. For a build with `--release`:
/// `cargo test --release -p drip --test lsp -- --ignored --nocapture`
#[test]
#[ignore = "it measures"]
fn an_answer_is_there_in_time() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples");
    let one = std::fs::read_to_string(examples.join("attendance.drip")).unwrap();
    let count = 10_000usize.div_ceil(one.lines().count());
    let names: Vec<String> = (0..count).map(|it| format!("part{it}.drip")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (&**it, &*one)).collect();
    let vtop = plugin("vtop.drip");
    let http = plugin("http.drip");
    let plugins = vec![("plugins/vtop.drip", &*vtop), ("plugins/http.drip", &*http)];
    let files = [files, plugins].concat();
    let mut editor = Editor::new("speed", &files);
    println!("{} files with {} lines", count, count * one.lines().count());
    editor.open(&names[0], &one);
    // A name that each of the files has.
    let marked = one.replacen("s: Sessions", "s: Sess@ions", 1);
    let place = editor.at(&names[0], &marked, "");
    // The first check is over.
    editor.ask("textDocument/hover", &place);
    let end = one.lines().count();
    let range = |from: usize, to: usize| {
        format!(
            r#"{{"start":{{"line":{end},"character":{from}}},"end":{{"line":{end},"character":{to}}}}}"#
        )
    };
    let show = |what: &str, mut times: Vec<Duration>| {
        times.sort();
        println!(
            "{what}: median {:?}, longest {:?}",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    };
    // Each letter makes a mistake or takes it away.
    let mut times = vec![];
    for round in 0..40 {
        // What the round before had left to say.
        std::thread::sleep(Duration::from_millis(200));
        while editor.comes.try_recv().is_ok() {}
        let from = Instant::now();
        if round % 2 == 0 {
            editor.change(&names[0], Some(&range(0, 0)), "x");
        } else {
            editor.change(&names[0], Some(&range(0, 1)), "");
        }
        assert_eq!(editor.said(&names[0]).is_empty(), round % 2 == 1);
        times.push(from.elapsed());
    }
    show("mistakes", times);
    for method in [
        "hover",
        "completion",
        "definition",
        "references",
        "documentSymbol",
        "formatting",
    ] {
        let mut times = vec![];
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(150));
            let from = Instant::now();
            editor.change(&names[0], Some(&range(0, 0)), " ");
            let answer = editor.ask(&format!("textDocument/{method}"), &place);
            assert_ne!(answer, Json::Null);
            times.push(from.elapsed());
        }
        show(method, times);
    }
    editor.ends();
}

#[test]
fn a_file_in_another_folder_can_move_or_live_only_in_the_editor() {
    let other = "use otp\nlet n = otp.size\n";
    let source = "pub let size = 3\n";
    let mut editor = Editor::new(
        "folders",
        &[
            ("main.drip", ""),
            ("time/week.drip", other),
            ("login/otp.drip", source),
        ],
    );
    editor.open("time/week.drip", other);
    let place = editor.at("time/week.drip", "use otp\nlet n = otp.si@ze", "");
    let definition = |editor: &mut Editor| {
        editor
            .ask("textDocument/definition", &place)
            .get("uri")
            .text()
            .unwrap()
            .to_string()
    };
    assert_eq!(definition(&mut editor), editor.uri("login/otp.drip"));
    std::fs::rename(
        editor.folder.join("login/otp.drip"),
        editor.folder.join("time/otp.drip"),
    )
    .unwrap();
    editor.tell("workspace/didChangeWatchedFiles", "{}");
    assert_eq!(definition(&mut editor), editor.uri("time/otp.drip"));
    std::fs::remove_file(editor.folder.join("time/otp.drip")).unwrap();
    editor.tell("workspace/didChangeWatchedFiles", "{}");
    assert!(editor.said("time/week.drip")[0].contains("E002"));
    let new = "codes/new/otp.drip";
    editor.open(new, source);
    assert!(editor.said("time/week.drip").is_empty());
    assert_eq!(definition(&mut editor), editor.uri(new));
    let place = editor.at(new, "pub let si@ze = 3", r#","newName":"count""#);
    let edit = editor.ask("textDocument/rename", &place);
    assert_eq!(
        changed(other, &edit, &editor.uri("time/week.drip")),
        other.replace("size", "count")
    );
    editor.change("time/week.drip", None, "use \n");
    let at = editor.at("time/week.drip", "use @", "");
    let all = editor.ask("textDocument/completion", &at);
    assert!(
        all.list()
            .iter()
            .any(|it| it.get("label").text() == Some("otp"))
    );
    editor.change(new, None, "let = 1\n");
    assert!(editor.said(new)[0].contains("E001"));
    editor.open("spare/otp.drip", source);
    let said = editor.said(new);
    assert!(said[0].contains("rename") && said[0].contains("spare/otp.drip"));
    editor.ends();
}

#[test]
fn lsp_supports_over_panels() {
    let source = "view Paper(open: bool, close: () -> nil, body: view) { dialog(open, close) { body() } }\nscreen Sure() -> bool over Paper { button(\"Yes\") { back(true) } }\n";
    let mut editor = Editor::new("over_panel", &[("main.drip", source)]);
    editor.open("main.drip", source);

    let at_paper = editor.at(
        "main.drip",
        "view Paper(open: bool, close: () -> nil, body: view) { dialog(open, close) { body() } }\nscreen Sure() -> bool over Pa@per { button(\"Yes\") { back(true) } }\n",
        "",
    );
    let def = editor.ask("textDocument/definition", &at_paper);
    assert_eq!(
        def.get("uri").text(),
        Some(editor.uri("main.drip").as_str())
    );
    assert_eq!(def.get("range").get("start").get("line").number(), Some(0));

    let hover = editor.ask("textDocument/hover", &at_paper);
    assert!(
        hover
            .get("contents")
            .get("value")
            .text()
            .is_some_and(|it| it.contains("view Paper")),
        "{hover:?}"
    );

    let rename_params = editor.at(
        "main.drip",
        "view Paper(open: bool, close: () -> nil, body: view) { dialog(open, close) { body() } }\nscreen Sure() -> bool over Pa@per { button(\"Yes\") { back(true) } }\n",
        r#","newName":"Modal""#,
    );
    let edit = editor.ask("textDocument/rename", &rename_params);
    assert_eq!(
        changed(source, &edit, &editor.uri("main.drip")),
        source.replace("Paper", "Modal")
    );

    let bad = "view Boxed(body: view) { card { body() } }\nscreen Sure() -> bool over Boxed { text(\"Hi\") }\n";
    editor.change("main.drip", None, bad);
    let said = editor.said("main.drip");
    assert!(said.iter().any(|it| it.contains("E071")), "{said:?}");

    let incomplete = "view Paper(open: bool, close: () -> nil, body: view) { dialog(open, close) { body() } }\nscreen Sure() -> bool over  { text(\"Hi\") }\n";
    editor.change("main.drip", None, incomplete);
    let at_over = editor.at(
        "main.drip",
        "view Paper(open: bool, close: () -> nil, body: view) { dialog(open, close) { body() } }\nscreen Sure() -> bool over @ { text(\"Hi\") }\n",
        "",
    );
    let items = editor.ask("textDocument/completion", &at_over);
    let labels: Vec<&str> = items
        .list()
        .iter()
        .filter_map(|it| it.get("label").text())
        .collect();
    for want in ["dialog", "sheet", "menu", "Paper"] {
        assert!(labels.contains(&want), "{want} not in {labels:?}");
    }
    editor.ends();
}

#[test]
fn lsp_supports_screen_looks() {
    let source =
        "screen Detail() { text(\"Hi\") }\nlook Detail { enter: .Fade  transition: 200ms }\n";
    let mut editor = Editor::new("screen_look", &[("main.drip", source)]);
    editor.open("main.drip", source);

    let at_detail = editor.at(
        "main.drip",
        "screen Detail() { text(\"Hi\") }\nlook De@tail { enter: .Fade  transition: 200ms }\n",
        "",
    );
    let def = editor.ask("textDocument/definition", &at_detail);
    assert_eq!(
        def.get("uri").text(),
        Some(editor.uri("main.drip").as_str())
    );
    assert_eq!(def.get("range").get("start").get("line").number(), Some(0));

    let at_field = editor.at(
        "main.drip",
        "screen Detail() { text(\"Hi\") }\nlook Detail { en@ter: .Fade  transition: 200ms }\n",
        "",
    );
    let items = editor.ask("textDocument/completion", &at_field);
    let labels: Vec<&str> = items
        .list()
        .iter()
        .filter_map(|it| it.get("label").text())
        .collect();
    for want in ["enter", "transition", "dark", "wide", "less_motion"] {
        assert!(labels.contains(&want), "{want} not in {labels:?}");
    }
    for unwanted in ["exit", "pad", "pressed"] {
        assert!(!labels.contains(&unwanted), "{unwanted} in {labels:?}");
    }
    editor.ends();
}
