//! What is private never becomes plain, whichever way it goes. Each line of a list is tried alone in the same function.

use drip_compiler::{Source, build, check};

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
        let checked = check(&sources);
        let mut errors = checked.errors;
        if let Some(app) = checked.app.filter(|_| errors.is_empty()) {
            let f = app
                .decls
                .iter()
                .position(|it| it.name == "f" && it.file == 0);
            errors.extend(build(&app, &[f.unwrap()]).err().into_iter().flatten());
        }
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
fn an_item_of_a_map_is_set() {
    let types = "type Key = new private text\nstate all: private [text: int] = [:]\nstate keys: [private text: int] = [:]\nstate own: [Key: text] = [:]";
    let inputs = "secret: private text, part: private int, key: Key";
    each_builds(
        types,
        inputs,
        &[
            "all[\"a\"] = 1",
            "all[\"a\"] = part",
            "all[\"a\"] += part",
            "keys[secret] = 1",
            "keys[\"a\"] += 1",
            "own[key] = \"a\"",
        ],
    );
    // The key is private there and the value isn't.
    each_is_refused(types, inputs, &["keys[secret] = part", "own[key] = secret"]);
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

/// They are compared by what is in them.
#[test]
fn what_holds_something_private_is_compared() {
    each_is_refused(
        "enum Way { No, Code(is: private text), All(of: [private text]) }
type Id = new [private text]
type User { key code: private text, name: text }
fn same<T: Equal>(a: T, b: T) -> bool { a == b }",
        "secret: private text, all: [private text], by: [text: private int], keys: [private text: int], way: Way, id: Id, ways: [Way], users: [User], names: [text]",
        &[
            "yes(all == [\"guess\"])",
            "yes(all == all)",
            "yes(all != all)",
            "yes(by == by)",
            "yes(keys == keys)",
            "yes(way == .Code(\"guess\"))",
            "yes(way == way)",
            "yes(id == id)",
            "yes(ways == [way])",
            "yes(all.has(\"guess\"))",
            "yes(ways.has(.Code(\"guess\")))",
            "yes(keys.has(\"guess\"))",
            "count(keys[\"guess\"] ?? 0)",
            "count(keys.get(\"guess\") ?? 0)",
            "let user = users.find(\"guess\") else { return }\nshow(user.name)",
            "for user in users.sort(one => one.code) { show(user.name) }",
            "yes(same(secret, \"guess\"))",
            "yes(same(all, all))",
            "yes(same(way, .No))",
        ],
    );
}

#[test]
fn what_says_nothing_about_the_private_part_builds() {
    each_builds(
        "enum Way { No, Code(is: private text) }
enum Day { Work(hours: int), Free }
type User { key id: int, code: private text }
fn same<T: Equal>(a: T, b: T) -> bool { a == b }",
        "all: [private text], way: Way, day: Day, user: User, users: [User]",
        &[
            "yes(way == .No)",
            "yes(way != .No)",
            "yes(day == .Work(3))",
            "yes(user == user)",
            "yes(users.has(user))",
            "yes(same(user, user))",
            "yes(same(day, .Free))",
            "count(all.len)",
            "let one = users.find(3) else { return }\ncount(one.id)",
            "if way == way { count(1) }",
            "count(users.sort(one => one.id).len)",
        ],
    );
}

#[test]
fn what_is_in_a_private_scope() {
    each_is_refused(
        "scope Account(key id: text) { state name = \"\" }
fn hello() -> text in Account { name }",
        "account: private Account",
        &[
            "show(account.id)",
            "show(account.name)",
            "show(account.hello())",
        ],
    );
}

#[test]
fn what_else_comes_from_something_private() {
    each_is_refused(
        "enum Way { No, Code(is: text) }
type Page { body: text }",
        "secret: private text, n: private int, ok: private bool, all: private [text], way: private Way, page: private Page, maybe: private text?",
        &[
            "show(\"{secret}\")",
            "count(-n)",
            "yes(!ok)",
            "check(ok)",
            "count(secret.codes().count(it => it > 48))",
            "yes(ok && true)",
            "yes(n > 3)",
            "count(secret.len)",
            "count(all.len)",
            "show(all[0])",
            "for one in all { show(one) }",
            "show(page.body)",
            "show(maybe ?? \"\")",
            "if let it = maybe { show(it) }",
            "if maybe != nil { show(maybe) }",
            "if let .Code(is) = way { show(is) }",
            "match way { .Code(is) => show(is)\n.No => { } }",
            "show(match way { .Code(is) => is\n.No => \"\" })",
            "show(if ok { secret } else { \"\" })",
            "all.map(one => show(one))",
            "count(all.map(one => one.len).sum())",
            "yes(all.has(\"a\"))",
            "show([\"a\", \"b\"].join(secret))",
            "count(max(n, 3))",
            "yes(way == .No)",
        ],
    );
}

/// The build knows that such a value is never `nil`, and the check has to say the same.
#[test]
fn a_private_list_of_a_source_is_never_nil() {
    let types = "source codes: private [text] = fetch()\nfn fetch() -> private [text]! { [\"a\"] }";
    let wrong = each_with(types, "", &["for it in codes.value { let same = it }"], &[]);
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn text_slice_with_private_offsets() {
    let types = "fn hide(what: private text) { }";
    let inputs = "secret: private text, plain: text, n: private int, ok: private bool, plain_ok: bool, maybe: text?, part_num: private num";
    each_is_refused(
        types,
        inputs,
        &[
            "show(secret.slice(n, n + 1))",
            "show(secret.slice(0, n))",
            "show(secret.slice(n, 1))",
            "show(secret.slice(0, secret.len))",
            "show(plain.slice(n, n + 1))",
            "show(plain.slice(n, 5))",
            "show(plain.slice(0, n))",
            "show(plain.slice(to: n, from: 0))",
            "show(plain.slice(if ok { n } else { 0 }, 5))",
            "log(plain.slice(n, n + 1))",
            "span(plain.slice(n, n + 1)) { }",
            "let at = secret.find(\"x\") else { return }\nshow(secret.slice(at, secret.len))",
            "if let part = maybe?.slice(n, n + 1) { show(part) }",
        ],
    );
    each_builds(
        types,
        inputs,
        &[
            "hide(secret.slice(n, n + 1))",
            "hide(secret.slice(0, n))",
            "hide(secret.slice(n, 1))",
            "hide(secret.slice(0, secret.len))",
            "hide(plain.slice(n, n + 1))",
            "hide(plain.slice(n, 5))",
            "hide(plain.slice(0, n))",
            "hide(plain.slice(to: n, from: 0))",
            "hide(plain.slice(if ok { n } else { 0 }, 5))",
            "show(plain.slice(0, 5))",
            "show(plain.slice(if plain_ok { 0 } else { 1 }, 5))",
            "log(plain.slice(0, 5))",
            "let at = secret.find(\"x\") else { return }\nhide(secret.slice(at + 1, min(at + 7, secret.len)))",
        ],
    );
    // A `private int?` or `private num` reports its missing value or wrong type, not E090.
    let nil_wrong = each_with(
        types,
        inputs,
        &["hide(secret.slice(secret.find(\"x\"), 5))"],
        &["E013"],
    );
    assert!(nil_wrong.is_empty(), "{nil_wrong}");
    let num_wrong = each_with(
        types,
        inputs,
        &["hide(secret.slice(part_num, 5))"],
        &["E010"],
    );
    assert!(num_wrong.is_empty(), "{num_wrong}");
}
