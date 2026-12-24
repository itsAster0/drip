//! What a name means, where it's made, who uses it, and a new one for it. `@` marks the place that is asked for.

use drip_compiler::{Edit, Home, Meaning, Renames, Source, Texts, Use, meaning, uses};

#[allow(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const BUS: &str = include_str!("plugins/bus.drip");
const HTTP: &str = include_str!("plugins/http.drip");
const FORM: &str = include_str!("plugins/form.drip");
const JSON: &str = include_str!("../../../plugins/json.drip");

fn with<T>(code: &str, ask: impl FnOnce(&[Source], usize) -> T) -> T {
    let at = code.find('@').unwrap_or_else(|| panic!("no place: {code}"));
    let code = code.replacen('@', "", 1);
    let source = |name, text, plugin| Source { name, text, plugin };
    let sources = [
        source("app", code.as_str(), false),
        source("bus", BUS, false),
        source("http", HTTP, true),
        source("form", FORM, true),
        source("json", JSON, true),
    ];
    ask(&sources, at)
}

fn ask(code: &str) -> Meaning {
    let found = with(code, |sources, at| meaning(sources, 0, at, &maker::run));
    found.unwrap_or_else(|| panic!("nothing: {code}"))
}

/// The text of a meaning, and what it is.
fn shown(code: &str) -> String {
    let it = ask(code);
    let may = it.may.map_or(String::new(), |may| format!(" ({may})"));
    format!("{} | {}{may}", it.text.unwrap_or_default(), it.what)
}

/// The app with each use in `[ ]`, and the other files that have one.
fn used(code: &str) -> String {
    let all = with(code, |sources, at| uses(sources, 0, at, &maker::run));
    let mut text = code.replacen('@', "", 1);
    let own = |it: &&Use| it.file == 0;
    for it in all.iter().filter(own).rev() {
        text.insert(it.span.end, ']');
        text.insert_str(it.span.start, if it.made { "[=" } else { "[" });
    }
    for it in all.iter().filter(|it| it.file > 0) {
        text += &format!(" +{}", it.file);
    }
    text
}

fn changed(text: &str, file: usize, edits: &[Edit]) -> String {
    let mut text = text.to_string();
    for edit in edits.iter().rev().filter(|it| it.file == file) {
        text.replace_range(edit.span.start..edit.span.end, &edit.text);
    }
    text
}

/// The app and `texts/hi.txt` with the new name.
fn renamed(
    code: &str,
    new: &str,
    released: &[&str],
    hindi: &str,
) -> Result<(String, String), String> {
    let released: Vec<String> = released.iter().map(|it| it.to_string()).collect();
    let texts = [Texts {
        language: "hi",
        text: hindi,
    }];
    with(code, |sources, at| {
        let renames = Renames {
            sources,
            texts: &texts,
            released: &released,
            run: &maker::run,
        };
        let edits = renames.to(0, at, new)?.edits;
        Ok((
            changed(sources[0].text, 0, &edits),
            changed(hindi, sources.len(), &edits),
        ))
    })
}

fn new_name(code: &str, new: &str) -> String {
    renamed(code, new, &[], "")
        .unwrap_or_else(|why| panic!("{why}\n{code}"))
        .0
}

fn refused(code: &str, new: &str) -> String {
    match renamed(code, new, &[], "") {
        Err(why) => why,
        Ok(it) => panic!("it was changed to {}", it.0),
    }
}

#[test]
fn it_says_what_a_name_is() {
    for (code, want) in [
        (
            "/// So many.\nlet size = 3\nfn f() -> int { @size }",
            "let size: int = 3 | a `let`",
        ),
        ("fn f(n: int) -> int { @n }", "n: int | an input"),
        (
            "fn f() -> text { let a = \"x\"  return @a }",
            "let a: text | a `let`",
        ),
        (
            "use bus\nfn f(it: bus.Stop) -> text { it.@name }",
            "name: text | a field of `bus.Stop`, from `bus`",
        ),
        (
            "enum Day { Mon, Tue }\nfn f() -> Day { .@Tue }",
            "Tue | a case of `Day`",
        ),
        (
            "use http\nfn f() -> text { let page = http.Http.@get(\"a\") else { return \"\" }  return page.text }",
            "may pause, may fail",
        ),
    ] {
        let got = shown(code);
        assert!(got.contains(want), "{code}\n{got}\nnot {want}");
    }
    assert_eq!(
        ask("/// So many.\nlet size = 3\nfn f() -> int { @size }")
            .doc
            .as_deref(),
        Some("So many.")
    );
}

#[test]
fn it_knows_where_a_name_is_made() {
    let made = |code: &str| match ask(code).made {
        Some(Home::Given(file, span)) => with(code, |sources, _| {
            (
                sources[file].name.to_string(),
                sources[file].text[span.start..span.end].to_string(),
            )
        }),
        Some(Home::Other(name, text, span)) => (name, text[span.start..span.end].to_string()),
        None => panic!("nowhere: {code}"),
    };
    let place = |file: &str, name: &str| (file.to_string(), name.to_string());
    assert_eq!(
        made("// 🚌 बस\nlet size = 3\nfn f() -> int { @size }"),
        place("app", "size")
    );
    assert_eq!(
        made("use http\nfn f(it: http.@Page) { }"),
        place("http", "Page")
    );
    let form =
        "use form.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: outing.@Draft) { }";
    let (file, name) = made(form);
    assert!(
        file.starts_with("form.of<") && name == "Draft",
        "{file} {name}"
    );
    assert_eq!(made("fn f() { @wait(1s) }").1, "wait");
}

/// The app has mistakes while someone types.
#[test]
fn it_answers_beside_mistakes() {
    let code = "let size = 3\nfn f() -> int { @size }\nfn broken( {\nfn g() -> int { nothing }\n";
    assert!(shown(code).contains("size: int"));
}

#[test]
fn it_finds_who_uses_a_name() {
    for (code, want) in [
        (
            "let s@ize = 3\nfn f() -> int { size + size }",
            "let [=size] = 3\nfn f() -> int { [size] + [size] }",
        ),
        (
            "fn f(a: int) -> int { let b = a  return @b + a }",
            "fn f(a: int) -> int { let [=b] = a  return [b] + a }",
        ),
        // The same name inside is another one.
        (
            "let a = 1\nfn f() -> int { a }\nfn g() -> int { let a = 2  return @a }",
            "let a = 1\nfn f() -> int { a }\nfn g() -> int { let [=a] = 2  return [a] }",
        ),
        (
            "type A { id: int }\nfn f(id: int) -> int { A { @id }.id }",
            "type A { id: int }\nfn f([=id]: int) -> int { A { [id] }.id }",
        ),
        (
            "use bus\nfn f(it: bus.@Stop) { }",
            "use bus\nfn f(it: bus.[Stop]) { }",
        ),
    ] {
        let got = used(code);
        assert!(got.starts_with(want), "{got}\nnot {want}");
    }
    assert!(used("use bus\nfn f(it: bus.@Stop) { }").contains(" +1"));
}

#[test]
fn a_new_name_goes_everywhere() {
    for (code, new, want) in [
        (
            "let s@ize = 3\nfn f() -> text { \"🚌 बस {size}\" }",
            "most",
            "let most = 3\nfn f() -> text { \"🚌 बस {most}\" }",
        ),
        // One of the two that `A { id }` says.
        (
            "type A { id: int }\nfn f(id: int) -> int { A { @id }.id }",
            "n",
            "type A { id: int }\nfn f(n: int) -> int { A { id: n }.id }",
        ),
        (
            "type A { @id: int }\nfn f(id: int) -> int { A { id }.id }",
            "n",
            "type A { n: int }\nfn f(id: int) -> int { A { n: id }.n }",
        ),
        (
            "enum Day { Mon, @Tue }\nfn f(it: Day) -> int { match it { .Mon => 1, .Tue => 2 } }",
            "Wed",
            "enum Day { Mon, Wed }\nfn f(it: Day) -> int { match it { .Mon => 1, .Wed => 2 } }",
        ),
        // What was made from it has the name too.
        (
            "use form.of(Outing) as outing\ntype Outing { pl@ace: text }\nfn f(it: outing.Draft) -> text { it.place }",
            "town",
            "use form.of(Outing) as outing\ntype Outing { town: text }\nfn f(it: outing.Draft) -> text { it.town }",
        ),
        (
            "use form.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: ou@ting.Draft) { }",
            "trip",
            "use form.of(Outing) as trip\ntype Outing { place: text }\nfn f(it: trip.Draft) { }",
        ),
        // The server still calls it `score`.
        (
            "use json\ntype Mark { sc@ore: int }\nfn f(it: text) -> [Mark]! { json.decode(it) }",
            "points",
            "use json\ntype Mark { points: int as \"score\" }\nfn f(it: text) -> [Mark]! { json.decode(it) }",
        ),
    ] {
        assert_eq!(new_name(code, new), want);
    }
}

#[test]
fn a_new_name_that_would_change_the_app_is_refused() {
    for (code, new, why) in [
        (
            "let @a = 1\nfn f() -> int { let b = 2  return a + b }",
            "b",
            "means something else",
        ),
        ("let @a = 1\nlet b = 2", "b", "can't be used"),
        ("let @a = 1", "match", "can't be a name"),
        ("let @a = 1", "a b", "can't be a name"),
        (
            "let @a = 1\nfn f() -> int { nothing }",
            "b",
            "First repair `app.drip` in line 2",
        ),
        ("fn f() { @wait(1s) }", "sleep", "part of the language"),
        (
            "use http\nfn f(it: http.@Page) { }",
            "Sheet",
            "from the plugin `http`",
        ),
        (
            "use @bus\nfn f(it: bus.Stop) { }",
            "tram",
            "the name of a file",
        ),
        (
            "use form.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: outing.@Draft) { }",
            "Sheet",
            "was made by",
        ),
        ("let a = 1 @", "b", "no name here"),
    ] {
        let got = refused(code, new);
        assert!(got.contains(why), "{code}\n{got}");
    }
}

#[test]
fn what_phones_have_saved_stays() {
    let new =
        |code: &str, new: &str, released: &[&str]| renamed(code, new, released, "").map(|it| it.0);
    let plain = "saved @weekly = false\nfn f() { weekly = true }";
    assert_eq!(
        new(plain, "often", &[]).unwrap(),
        "saved often = false\nfn f() { often = true }"
    );
    let released = ["app.weekly", "app.memo in app.Account(text)", "app.marks"];
    assert_eq!(
        new(plain, "often", &released).unwrap(),
        "saved often = false was weekly\nfn f() { often = true }"
    );
    let again = "saved @weekly = false was daily";
    assert_eq!(
        new(again, "often", &released).unwrap(),
        "saved often = false was weekly, daily"
    );
    let scope = "scope @Account(key id: text) { saved memo = \"\" }";
    assert_eq!(
        new(scope, "User", &released).unwrap(),
        "scope User(key id: text) was Account { saved memo = \"\" }"
    );
    let inside = "scope Account(key id: text) { saved @memo = \"\" }";
    assert_eq!(
        new(inside, "note", &released).unwrap(),
        "scope Account(key id: text) { saved note = \"\" was memo }"
    );
    let turned = "saved @many = 0 was weekly: bool => if weekly { 1 } else { 0 }";
    let got = new(turned, "count", &["app.many"]).unwrap();
    assert_eq!(
        got,
        "saved count = 0 was many, weekly: bool => if weekly { 1 } else { 0 }"
    );
    let old = "saved many = 0 was weekly: bool => if week@ly { 1 } else { 0 }";
    assert!(new(old, "often", &[]).unwrap_err().contains("so it stays"));
    let field = "type Mark { @score: int }\nsaved marks: [Mark] = []";
    assert!(
        new(field, "points", &released)
            .unwrap_err()
            .contains("`app.marks`")
    );
    assert!(new(field, "points", &[]).is_ok());
}

#[test]
fn translations_follow() {
    let code = "fn f(na@me: text) -> text { tr(\"Hello {name}\") }";
    let hindi = "Hello {name}\n  = नमस्ते {name} 🙏\n\nBye\n  = अलविदा\n";
    let Ok((app, hindi)) = renamed(code, "who", &[], hindi) else {
        panic!("refused")
    };
    assert_eq!(app, "fn f(who: text) -> text { tr(\"Hello {who}\") }");
    assert_eq!(hindi, "Hello {who}\n  = नमस्ते {who} 🙏\n\nBye\n  = अलविदा\n");

    // Another function still has the text with the old name.
    let code = "fn f(na@me: text) -> text { tr(\"Hello {name}\") }\nfn g(name: text) -> text { tr(\"Hello {name}\") }";
    let hindi = "Hello {name}\n  = नमस्ते {name}\n";
    let Ok((_, hindi)) = renamed(code, "who", &[], hindi) else {
        panic!("refused")
    };
    assert_eq!(
        hindi,
        "Hello {name}\n  = नमस्ते {name}\n\nHello {who}\n  = नमस्ते {who}\n"
    );
}
