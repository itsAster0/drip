//! What is private never becomes plain, whichever way it goes. Each line of a list is tried alone in the same function.

use drip_compiler::{Source, check};

/// The message for each line, or what builds although it says a secret.
fn each_is_refused(types: &str, inputs: &str, lines: &[&str]) {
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
        if codes != ["E090"] {
            let shown: String = (errors.iter())
                .map(|it| it.show_in(&[("app", &text)]))
                .collect();
            wrong += &format!("{line}\n{codes:?}\n{shown}\n");
        }
    }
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
