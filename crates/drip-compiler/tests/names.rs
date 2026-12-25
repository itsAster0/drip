//! What a name means, where it's made, who uses it, and a new one for it. `@` marks the place that is asked for.

use drip_compiler::{Edit, Home, Meaning, Renames, Source, Texts, Use, meaning, uses};

#[allow(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const BUS: &str = include_str!("plugins/bus.drip");
const HTTP: &str = include_str!("plugins/http.drip");
const PANE: &str = include_str!("plugins/pane.drip");
const JSON: &str = include_str!("../../../plugins/json.drip");

fn with<T>(code: &str, ask: impl FnOnce(&[Source], usize) -> T) -> T {
    let at = code.find('@').unwrap_or_else(|| panic!("no place: {code}"));
    let code = code.replacen('@', "", 1);
    let source = |name, text, plugin| Source { name, text, plugin };
    let sources = [
        source("app", code.as_str(), false),
        source("bus", BUS, false),
        source("http", HTTP, true),
        source("pane", PANE, true),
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
            "use bus\nfn f(it: bus.Stop?) -> text? { it?.@name }",
            "name: text | a field of `bus.Stop`, from `bus`",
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
    let pane =
        "use pane.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: outing.@Draft) { }";
    let (file, name) = made(pane);
    assert!(
        file.starts_with("pane.of<") && name == "Draft",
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
            "type A { @id: int }\nfn f(a: A?) -> int { a?.id ?? 0 }",
            "type A { [=id]: int }\nfn f(a: A?) -> int { a?.[id] ?? 0 }",
        ),
        (
            "type A { id: int }\nfn f(a: A) -> int { let { @id } = a  return id }",
            "type A { id: int }\nfn f(a: A) -> int { let { [=id] } = a  return [id] }",
        ),
        (
            "type A { @id: int }\nfn f(a: A) -> int { let { id } = a  return id }",
            "type A { [=id]: int }\nfn f(a: A) -> int { let { [id] } = a  return id }",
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
        // The same with the short input, whose `:` is there already.
        (
            "fn g(id: int) -> int { id }\nfn f(id: int) -> int { g(@id:) }",
            "n",
            "fn g(id: int) -> int { id }\nfn f(n: int) -> int { g(id: n) }",
        ),
        (
            "fn g(@id: int) -> int { id }\nfn f(id: int) -> int { g(id :) }",
            "n",
            "fn g(n: int) -> int { n }\nfn f(id: int) -> int { g(n: id) }",
        ),
        // The names that a `let` takes from the fields go along, also where they are an input.
        (
            "type A { @id: int, n: int }\nfn g(id: int) -> int { id }\nfn f(a: A) -> int { let { id, n } = a  return g(id:) + id + n }",
            "key_id",
            "type A { key_id: int, n: int }\nfn g(id: int) -> int { id }\nfn f(a: A) -> int { let { key_id, n } = a  return g(id: key_id) + key_id + n }",
        ),
        (
            "enum Day { Mon, @Tue }\nfn f(it: Day) -> int { match it { .Mon => 1, .Tue => 2 } }",
            "Wed",
            "enum Day { Mon, Wed }\nfn f(it: Day) -> int { match it { .Mon => 1, .Wed => 2 } }",
        ),
        // What was made from it has the name too.
        (
            "use pane.of(Outing) as outing\ntype Outing { pl@ace: text }\nfn f(it: outing.Draft) -> text { it.place }",
            "town",
            "use pane.of(Outing) as outing\ntype Outing { town: text }\nfn f(it: outing.Draft) -> text { it.town }",
        ),
        (
            "use pane.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: ou@ting.Draft) { }",
            "trip",
            "use pane.of(Outing) as trip\ntype Outing { place: text }\nfn f(it: trip.Draft) { }",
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
        (
            "type A { id: int }\nfn f(a: A) -> int { let { id } = a  return @id }",
            "n",
            "`id` has the name of the field that is taken here. Write `let n = ..id` on a line of its own for another one",
        ),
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
            "use pane.of(Outing) as outing\ntype Outing { place: text }\nfn f(it: outing.@Draft) { }",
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

const TRIP: &str = "type Trip {
  leave: int
  back: int = MOST
  rule back > leave, \"Come back after {leave}\"
  rule back < MOST, \"At most {MOST}\"
}
let MOST = 9
fn f(it: Trip) -> Trip! { Trip { ..it, leave: it.back } }";

/// The app of `TRIP` with a mark in front of the nth time that this stands there.
fn trip(what: &str, nth: usize) -> String {
    let at = TRIP.match_indices(what).nth(nth).unwrap().0;
    format!("{}@{}", &TRIP[..at], &TRIP[at..])
}

/// A rule takes the fields as inputs of a function that nobody sees. For whoever reads the source they are the fields.
#[test]
fn a_name_in_a_rule_is_the_field() {
    let it = ask(&trip("leave", 1));
    assert_eq!(it.text.as_deref(), Some("leave: int"));
    assert_eq!(it.what, "a field of `Trip`");
    let want = TRIP
        .replace("leave", "[leave]")
        .replacen("[leave]", "[=leave]", 1);
    // The field, the rule, its text, and the copy.
    for nth in 0..4 {
        assert_eq!(used(&trip("leave", nth)), want);
    }
    // The type itself, which the made functions take and give.
    let want = TRIP
        .replace("Trip", "[Trip]")
        .replacen("[Trip]", "[=Trip]", 1);
    assert_eq!(used(&trip("Trip", 2)), want);
    // A default is looked at twice, and stands there once.
    let want = TRIP.replace("MOST", "[MOST]").replace("let [", "let [=");
    for nth in 0..4 {
        assert_eq!(used(&trip("MOST", nth)), want);
    }
}

#[test]
fn a_new_name_goes_into_the_rules() {
    for (old, new) in [
        ("leave", "start"),
        ("back", "home"),
        ("MOST", "LIMIT"),
        ("Trip", "Tour"),
    ] {
        // `Come back` is no name.
        let want = TRIP
            .replace(old, new)
            .replace(&format!("Come {new}"), &format!("Come {old}"));
        for nth in 0..2 {
            assert_eq!(new_name(&trip(old, nth), new), want);
        }
    }
    let hindi = "Come back after {leave}\n  = {leave} के बाद लौटें\n";
    let (_, hindi) = renamed(&trip("leave", 0), "start", &[], hindi).unwrap();
    assert_eq!(hindi, "Come back after {start}\n  = {start} के बाद लौटें\n");
}

/// What `json` makes calls the rule and the default by the names of the type and of the field.
#[test]
fn a_new_name_goes_into_what_was_made_with_rules() {
    let code = |ty: &str, field: &str| {
        format!(
            "use json\ntype {ty} {{ {field} = 3, rule {} > 0, \"No\" }}\nfn f(it: text) -> [{ty}]! {{ json.decode(it) }}",
            field.split(':').next().unwrap().trim_start_matches('@')
        )
    };
    assert_eq!(
        new_name(&code("Mark", "@score: int"), "points"),
        code("Mark", "points: int as \"score\"")
    );
    let marked = code("Mark", "score: int").replacen("Mark", "@Mark", 1);
    assert_eq!(new_name(&marked, "Grade"), code("Grade", "score: int"));
}

#[test]
fn the_old_type_of_a_saved_value() {
    let code = "type Old { days: int }\nsaved most = 0 was weekly: Old => weekly.days";
    let new = |old: &str, new: &str| {
        let code = code.replacen(old, &format!("@{old}"), 1);
        renamed(&code, new, &["app.weekly", "app.most"], "").map(|it| it.0)
    };
    // What a type is called doesn't count under an old name, but what is in it does.
    assert_eq!(new("Old", "Before").unwrap(), code.replace("Old", "Before"));
    assert!(new("days", "count").unwrap_err().contains("`app.most`"));
    // The name of a release stays, and the new one gets one more.
    assert_eq!(
        new("most", "limit").unwrap(),
        "type Old { days: int }\nsaved limit = 0 was most, weekly: Old => weekly.days"
    );
    for nth in [0, 1] {
        let at = code.match_indices("weekly").nth(nth).unwrap().0;
        let code = format!("{}@{}", &code[..at], &code[at..]);
        let why = renamed(&code, "often", &[], "").unwrap_err();
        assert!(why.contains("so it stays"), "{why}");
    }
}
