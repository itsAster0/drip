//! What `drip at` says about a place, which is marked with `@`.

use drip_compiler::{Place, Source, at};

fn ask(code: &str) -> Option<Place> {
    let place = code.find('@').unwrap();
    let app = code.replacen('@', "", 1);
    let bus = include_str!("plugins/bus.drip");
    let http = include_str!("plugins/http.drip");
    let source = |name, text, plugin| Source { name, text, plugin };
    let sources = [
        source("app", app.as_str(), false),
        source("bus", bus, false),
        source("http", http, true),
    ];
    at(&sources, 0, place)
}

fn wants(code: &str) -> Option<String> {
    ask(code).unwrap_or_else(|| panic!("nothing: {code}")).wants
}

#[test]
fn it_knows_the_type_that_is_wanted() {
    for (code, ty) in [
        ("fn f(n: int) -> int { @ }", "int"),
        ("fn f(n: int) -> int { n + @ }", "int"),
        (
            "fn f(n: int) -> text { if @ { \"a\" } else { \"b\" } }",
            "bool",
        ),
        ("fn f() { wait(@) }", "duration"),
        ("fn f(n: int) { let name: text? = @ }", "text?"),
        ("use bus\nstate all: [bus.Stop] = @", "[bus.Stop]"),
        (
            "use bus\nfn f() -> bus.Stop { bus.Stop { id: @, name: \"a\" } }",
            "bus.StopId",
        ),
        ("fn f(n: int) -> int { return n@ }", "int"),
    ] {
        assert_eq!(wants(code).as_deref(), Some(ty), "{code}");
    }
    assert_eq!(wants("fn f() {\n  @\n}"), None);
    assert!(ask("fn f() { }\n// a note@\n").is_none());
}

#[test]
fn it_offers_the_names_that_fit() {
    let code = "let size = 3\nlet name = \"a\"\nfn many() -> int { 1 }\nfn f(n: int, t: text) -> int { @ }";
    let names = ask(code).unwrap().names;
    let has = |name: &str| names.iter().any(|it| it.name == name);
    assert!(["size", "n", "many(..)"].into_iter().all(has));
    assert!(!["name", "t"].into_iter().any(has));

    let members = ask("use bus\nfn f(stop: bus.Stop) -> text { stop.@ }")
        .unwrap()
        .names;
    let shown: Vec<_> = members
        .iter()
        .map(|it| format!("{}: {}", it.name, it.ty))
        .collect();
    assert_eq!(shown, ["id: bus.StopId", "name: text"]);
}

#[test]
fn it_knows_what_may_happen_there() {
    let may = |code: &str| {
        let place = ask(code).unwrap_or_else(|| panic!("nothing: {code}"));
        (place.may_pause, place.may_change, place.why)
    };
    let no = |why: &str| (false, false, Some(why.to_string()));
    let view = "state n = 0\nview Row() { button(\"Go\") { HERE }  text(\"{n}\") }";
    assert_eq!(may(&view.replace("HERE", "n = @")), (true, true, None));
    assert_eq!(may("screen Home() { text(@) }"), no("this is drawn"));
    assert_eq!(
        may("let n: int = @"),
        no("this is worked out before anything runs")
    );
    assert_eq!(
        may("state n = 0\non change(n) { toast(@) }"),
        (true, false, Some("`on change` can't change state".into()))
    );
    // The function itself says nothing. Who calls it does.
    let label = "fn label() -> text { @ }\n";
    assert_eq!(may(label), (true, true, None));
    let (pause, change, why) = may(&format!("{label}screen Home() {{ text(label()) }}"));
    assert_eq!((pause, change), (false, false));
    assert_eq!(why.as_deref(), Some("`label` is called while drawing"));
}

#[test]
fn mistakes_elsewhere_do_not_matter() {
    for other in [
        "fn g() -> int { \"a\" }",
        "fn g() -> { }",
        "fn g( {",
        "let = 3",
        "use nothing",
        "view V() { nothing(1 }",
    ] {
        for code in [
            format!("fn f(n: int) -> int {{ @ }}\n{other}\n"),
            format!("{other}\nfn f(n: int) -> int {{ @ }}\n"),
        ] {
            let place = ask(&code).unwrap_or_else(|| panic!("nothing: {code}"));
            assert_eq!(place.wants.as_deref(), Some("int"), "{code}");
            assert!(place.names.iter().any(|it| it.name == "n"), "{code}");
        }
    }
}
