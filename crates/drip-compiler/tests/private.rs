//! What is private never becomes plain, whichever way it goes. Each line of a list is tried alone in the same function.

use drip_compiler::{Source, check};

/// A program with each line, and what is wrong with it.
fn each_with(types: &str, inputs: &str, lines: &[&str], good: &[&str]) -> String {
    let mut wrong = String::new();
    for line in lines {
        let text = format!(
            "fn show(what: text) {{ }}\nfn yes(what: bool) {{ }}\nfn count(what: int) {{ }}\n{types}\nfn f({inputs}) {{\n{line}\n}}"
        );
        let sources = [Source {
            name: "app",
            text: &text,
            plugin: false,
        }];
        let errors = check(&sources).errors;
        let codes: Vec<&str> = errors.iter().map(|it| &*it.code).collect();
        if codes != good {
            let shown = errors.iter().map(|it| it.show_in(&[("app", &text)]));
            wrong += &format!("{line}\n{codes:?}\n{}\n", shown.collect::<String>());
        }
    }
    wrong
}

fn each_is_refused(types: &str, inputs: &str, lines: &[&str]) {
    let wrong = each_with(types, inputs, lines, &["E090"]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// What is fine stays so.
fn each_builds(types: &str, inputs: &str, lines: &[&str]) {
    let wrong = each_with(types, inputs, lines, &[]);
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_new_type_of_something_private() {
    each_is_refused(
        "type Token = new private text
type Key = new Token
type Pin = new private int?
type Box<T> { it: T }
type Login { user: text, token: Token }",
        "login: Login, secret: private text, token: Token, all: [Key], box: Box<Token>, pin: Pin",
        &[
            "log(\"{Token(secret)}\")",
            "log(\"{Token(\"plain\")}\")",
            "log(\"{token}\")",
            "span(\"{token}\") { }",
            "show(tr(\"{token}\"))",
            "show(token.raw)",
            "show(\"{login.token}\")",
            "show(\"{Key(token)}\")",
            "show(\"{Key(token).raw}\")",
            "show(\"{all[0]}\")",
            "show(\"{box.it}\")",
            "for key in all { show(\"{key}\") }",
            "yes(token == Token(\"guess\"))",
            "yes(token != login.token)",
            "count(pin.raw ?? 0)",
        ],
    );
}

#[test]
fn a_map() {
    each_is_refused(
        "",
        "secret: private text, all: private [text: int], keys: [private text: int]",
        &[
            "count([secret: 1].len)",
            "for name, n in [secret: 1] { show(name) }",
            "let made: [text: int] = [secret: 1]\nlog(\"{made.len}\")",
            "for name, n in all { show(name) }",
            "for name, n in all { count(n) }",
            "for name, n in keys { show(name) }",
            "yes(all.has(\"guess\"))",
            "yes([secret: 1].has(\"guess\"))",
            "count([secret: 1][\"guess\"] ?? 0)",
        ],
    );
}

#[test]
fn a_change_with_something_private() {
    each_is_refused(
        "fn wait_for(it: duration) { }",
        "secret: private int, part: private num, long: private duration",
        &[
            "var d = 1s\nd *= secret",
            "var d = 1s\nd *= part",
            "var d = 1s\nd /= secret",
            "var d = 1s\nd += long",
            "var n = 1\nn += secret",
            "var n = 1.0\nn *= secret",
            "wait_for(1s * secret)",
        ],
    );
}

#[test]
fn what_stays_private_builds() {
    each_builds(
        "fn hide(what: private text) { }
fn all_of(what: private [text: int]) { }",
        "secret: private text, part: private int, all: private [text: int], list: private [text]",
        &[
            "let made: private [text: int] = [secret: 1]\nall_of(made)",
            "all_of([secret: 1])",
            "all_of([\"a\": part])",
            "let keys: [private text: int] = [secret: 1]",
            "let items: [private text] = [secret]",
            "for name, n in all { hide(name) }",
            "for name, at in list { hide(name)\ncount(at) }",
            "var long: private duration = 1s\nlong *= part",
            "var d = 1s\nd *= 2",
            "count([\"a\": 1].len)",
            "all_of(all)",
        ],
    );
}
