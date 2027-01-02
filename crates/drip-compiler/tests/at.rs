//! What `drip at` says about a place, which is marked with `@`.

use drip_compiler::{Place, Source, at, choices};

// Nothing here has time or effects, so only a part of it is used.
#[allow(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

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
        source("pane", include_str!("plugins/pane.drip"), true),
    ];
    at(&sources, 0, place, &maker::run)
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
    // The function around it takes a stop too.
    assert_eq!(shown, ["id: bus.StopId", "name: text", "f(..): text"]);
}

#[test]
fn it_offers_names_that_a_plugin_added() {
    let before = "use pane.of(Outing) as outing\ntype Outing { place: text }\n";
    let wants_draft = format!("{before}fn f() -> outing.Draft {{ @ }}\n");
    assert_eq!(wants(&wants_draft).as_deref(), Some("outing.Draft"));
    assert!(fits(&wants_draft).contains(&"outing.start(..): outing.Draft".into()));
    let input = format!("{before}fn f(o: Outing) {{ outing.start(@) }}\n");
    assert_eq!(wants(&input).as_deref(), Some("Outing"));
    let ty = fits(&format!("{before}fn f(o: @) {{ }}\n"));
    assert!(
        ty.contains(&"outing.Draft: { place: text }".into()),
        "{ty:?}"
    );
}

#[test]
fn it_offers_the_functions_that_a_dot_reaches() {
    let code = "use bus\nfn label(stop: bus.Stop) -> text { stop.name }\nfn count(n: int) -> int { n }\n\
        fn largest<T>(all: [T]) -> T? { all.get(0) }\nfn f(stop: bus.Stop, all: [bus.Stop]) -> text { HERE }";
    let after = |value: &str| -> Vec<String> {
        let names = ask(&code.replace("HERE", value)).unwrap().names;
        let show = |it: &drip_compiler::Fit| format!("{}: {} {}", it.name, it.ty, it.kind);
        names.iter().map(show).collect()
    };
    assert_eq!(
        after("stop.@"),
        [
            "id: bus.StopId field",
            "name: text field",
            "f(..): text function",
            "label(..): text function"
        ]
    );
    // What is behind a `?.` is no `T?`.
    assert_eq!(after("all.get(0)?.@"), after("stop.@"));
    assert_eq!(after("all.get(0)?.na@"), after("stop.@"));
    assert_eq!(after("all.get(0)?.name.@"), after("stop.name.@"));
    // The fields that a `let { }` can still take, and nothing else.
    for (code, want) in [
        ("let { @ } = stop", vec!["id: bus.StopId", "name: text"]),
        ("let { id, @ } = stop", vec!["name: text"]),
        ("let { id, na@ } = stop", vec!["name: text"]),
        ("let { @ } = all[0]", vec!["id: bus.StopId", "name: text"]),
        ("let { @ } = one", vec!["held: text"]),
    ] {
        let code = format!(
            "use bus\ntype Box<T> {{ held: T }}\nfn f(stop: bus.Stop, all: [bus.Stop], one: Box<text>) {{\n  {code}\n}}\n"
        );
        assert_eq!(fits(&code), want, "{code}");
        let name = |it: &&str| format!("{}*", it.split(':').next().unwrap());
        let names: Vec<String> = want.iter().map(name).collect();
        assert_eq!(offered(&code), names, "{code}");
    }
    let all = after("all.@");
    assert!(
        all.contains(&"largest(..): bus.Stop? function".into()),
        "{all:?}"
    );
    assert!(
        all.contains(&"sort(..): [bus.Stop] function".into()),
        "{all:?}"
    );
    assert!(!all.iter().any(|it| it.starts_with("label")), "{all:?}");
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

/// What fits, as `name: type`.
fn fits(code: &str) -> Vec<String> {
    let place = ask(code).unwrap_or_else(|| panic!("nothing: {code}"));
    let names = place.names.iter();
    names.map(|it| format!("{}: {}", it.name, it.ty)).collect()
}

#[test]
fn it_offers_types() {
    let before = "use bus\ntype Id = new int\ntype Item { key id: Id, name: text }\nenum Load { Wait, Done(n: int) }\n";
    for code in [
        "fn f(n: @) { }",
        "fn f() -> @ { }",
        "fn f() -> [@]! { [] }",
        "state found: @ = nil",
        "type Box { inside: @ }",
        "fn f() {\n  var found: [@] = []\n}",
        "fn f(n: I@tem) { }",
    ] {
        let code = format!("{before}{code}\n");
        assert_eq!(wants(&code).as_deref(), Some("a type"), "{code}");
        let fits = fits(&code);
        for want in [
            "int: whole numbers",
            "Id: new int",
            "Item: { id: Id, name: text }",
            "Load: .Wait .Done",
            "bus.Stop: { id: bus.StopId, name: text }",
            "Image: held by the engine",
        ] {
            assert!(fits.iter().any(|fit| fit == want), "{code}: {fits:?}");
        }
    }
    let generic = fits("fn f<T: Key>(x: T) -> @ { x }");
    assert!(generic.contains(&"T: Key".to_string()), "{generic:?}");
}

#[test]
fn it_offers_looks() {
    let looks = "look text.soon { ink: .bad }\nlook card.tight { pad: 4 }\n";
    for code in [
        "view V() { text(\"a\", .@) }",
        "view V() { text(\"a\", .so@on) }",
        "view V(late: bool) { text(\"a\", if late { .@ } else { .good }) }",
    ] {
        let code = format!("{looks}{code}\n");
        assert_eq!(wants(&code).as_deref(), Some("a look of `text`"), "{code}");
        let fits = fits(&code);
        let has = |name: &str| fits.contains(&format!("{name}: a look of `text`"));
        assert!(has(".soon") && has(".title") && !has(".tight"), "{fits:?}");
    }
}

#[test]
fn it_offers_what_a_look_sets() {
    for code in [
        "look card { @ }",
        "look card { pad: 4  @ }",
        "look card { pa@d: 4 }",
        "look card { pressed { @ } }",
    ] {
        let place = wants(code);
        assert_eq!(
            place.as_deref(),
            Some("something that a look sets"),
            "{code}"
        );
        let fits = fits(code);
        for want in ["fill: Brush", "pad: Space", "pressed: { .. }"] {
            assert!(fits.iter().any(|fit| fit == want), "{code}: {fits:?}");
        }
    }
}

#[test]
fn it_offers_the_values_of_a_theme() {
    let theme = "theme Base { colors { soon: #C0322B }  space { tiny: 2 } }\n";
    for (code, want_ty, item_ty, value, other) in [
        ("look card { fill: .@ }", "Brush", "Color", ".soon", ".tiny"),
        ("look card { fill: @ }", "Brush", "Color", ".soon", ".tiny"),
        (
            "view V() { card(pad: .@) { text(\"a\") } }",
            "Space",
            "Space",
            ".tiny",
            ".soon",
        ),
    ] {
        let code = format!("{theme}{code}\n");
        assert_eq!(wants(&code).as_deref(), Some(want_ty), "{code}");
        let fits = fits(&code);
        assert!(
            fits.contains(&format!("{value}: {item_ty}")),
            "{code}: {fits:?}"
        );
        assert!(
            !fits.contains(&format!("{other}: {item_ty}")),
            "{code}: {fits:?}"
        );
    }
    let group = "theme Base { @ }";
    assert_eq!(wants(group).as_deref(), Some("a group of a theme"));
    assert!(fits(group).contains(&"space: { name: Space }".to_string()));
    let name = format!("{theme}theme Dark from Base {{ colors {{ @ }} }}\n");
    assert_eq!(wants(&name).as_deref(), Some("a name in `colors`"));
    assert!(fits(&name).contains(&"soon: Rgb".to_string()));
}

/// As everywhere else, the value of a source with a list is there from the start.
#[test]
fn the_value_of_a_list_is_never_missing() {
    let value = |ty: &str| {
        let code = format!(
            "fn load() -> {ty}! {{ fail(\"\") }}\nsource all: {ty} = load()\nfn f() -> {ty}? {{ all.@ }}"
        );
        let names = ask(&code).unwrap().names;
        names.into_iter().find(|it| it.name == "value").unwrap().ty
    };
    assert_eq!(
        ["[int]", "[text: int]", "int"].map(value),
        ["[int]", "[text: int]", "int?"]
    );
}

/// What an editor offers at `@`, with a `*` for what fits.
fn offered(code: &str) -> Vec<String> {
    let place = code.find('@').unwrap();
    let app = code.replacen('@', "", 1);
    let source = |name, text, plugin| Source { name, text, plugin };
    let sources = [
        source("app", app.as_str(), false),
        source("bus", include_str!("plugins/bus.drip"), false),
    ];
    let all = choices(&sources, 0, place, &maker::run).into_iter();
    all.map(|it| format!("{}{}", it.name, if it.fits { "*" } else { "" }))
        .collect()
}

#[test]
fn an_editor_gets_what_fits_first_and_then_the_rest() {
    let code = "use bus\nlet size = 3\nlet name = \"a\"\nfn many() -> int { 1 }\nfn f(n: int) -> int { @ }";
    let all = offered(code);
    let at = |name: &str| {
        all.iter()
            .position(|it| it == name)
            .unwrap_or_else(|| panic!("no {name} in {all:?}"))
    };
    for (first, then) in [
        ("n*", "name"),
        ("size*", "name"),
        ("many(..)*", "name"),
        ("name", "wait(..)"),
        ("wait(..)", "return"),
    ] {
        assert!(at(first) < at(then), "{first} {then}");
    }
    let has = |code: &str, name: &str| {
        let all = offered(code);
        assert!(
            all.iter().any(|it| it == name),
            "{code}\nno {name} in {all:?}"
        );
    };
    // A name that is only half there.
    has("let size = 3\nfn f() -> int { si@ }", "size*");
    has("use bus\nfn f(it: bus.Stop) -> text { it.na@ }", "name*");
    has("use bus\nfn f() { bus.@ }", "Stop");
    has("use bus\nfn f(it: bus.@) { }", "Stop*");
    has("enum Day { Mon, Tue }\nfn f() -> Day { .@ }", ".Tue*");
    has("fn f(it: @) { }", "int*");
    has("@", "screen");
    has("let a = 1\n@\n", "fn");
    has("type A {\n  a: int\n  @\n}", "rule");
    has("pub type A {\n  a: int\n  ru@\n}", "rule");
    has("pub value type A {\n  a: int\n  ru@\n}", "rule");
    has("type A { a: int, b: int\n  rule a > @, \"No\" }", "b");
    has("type A { a: int, b: int\n  rule a > @, \"No\" }", "a*");
    has("type A {\n  a: int\n  b: int\n  rule @\n}", "b");
    has("fn f() { @ }", "let");
    assert!(!offered("fn f() { @ }").contains(&"rule".to_string()));
}

#[test]
fn an_editor_gets_nothing_where_no_name_can_stand() {
    for code in [
        "// a note @",
        "let a = \"some @text\"",
        "let @",
        "fn f() { let a@ = 1 }",
        "type @",
        "pub fn @",
        "let a = 12@",
    ] {
        assert_eq!(offered(code), [""; 0], "{code}");
    }
}

#[test]
fn calendar_names_after_a_dot() {
    for (value, names) in [
        ("day", &["weekday", "plus", "days_until"][..]),
        ("day.weekday()", &["show"][..]),
        ("Language", &["first_weekday"][..]),
        ("Weekday", &["Monday", "Sunday"][..]),
    ] {
        let here = ask(&format!("fn f(day: date) {{ {value}.@ }}")).unwrap();
        for name in names {
            assert!(
                here.names.iter().any(|it| it.name.starts_with(name)),
                "{value}.{name}"
            );
        }
    }
}

#[test]
fn it_offers_panel_views_after_over() {
    let code = "view Paper(open: bool, close: () -> nil, body: view) { dialog(open, close) { body() } }\nview Other(title: text) { text(title) }\nscreen Sure() -> bool over @ { text(\"Hi\") }\n";
    assert_eq!(wants(code).as_deref(), Some("a panel view"));
    let names = fits(code);
    for want in ["dialog: view", "sheet: view", "menu: view", "Paper: view"] {
        assert!(names.iter().any(|it| it == want), "{want} not in {names:?}");
    }
    assert!(
        !names.iter().any(|it| it == "Other: view"),
        "non-panel view offered: {names:?}"
    );
}

#[test]
fn it_offers_spring_for_transition() {
    assert!(fits("look card { @ }").contains(&"transition: Transition".into()));
    for code in [
        "look card { transition: @ }",
        "view V() { box(transition: @) { } }",
        "view V(fast: bool) { box(transition: if fast { 150ms } else { @ }) { } }",
    ] {
        assert_eq!(wants(code).as_deref(), Some("Transition"), "{code}");
        assert!(
            offered(code).contains(&"spring(..)*".into()),
            "{code}: {:?}",
            offered(code)
        );
    }
}

#[test]
fn it_offers_shared_at_box_calls() {
    let here = ask("view V() { box(sh@ared: \"a\") { text(\"x\") } }").unwrap();
    assert!(
        here.names.iter().any(|it| it.name == "shared"),
        "{:?}",
        here.names.iter().map(|it| &it.name).collect::<Vec<_>>()
    );
    let partial = offered("view V() { box(sh@) { text(\"x\") } }");
    assert!(partial.iter().any(|it| it == "shared*"), "{partial:?}");
    let empty = offered("view V() { box(@) { text(\"x\") } }");
    assert!(empty.iter().any(|it| it == "shared*"), "{empty:?}");
    assert!(empty.iter().any(|it| it == "above_flights*"), "{empty:?}");
    let on_text = ask("view V() { text(\"x\", sh@ared: \"a\") }").unwrap();
    assert!(!on_text.names.iter().any(|it| it.name == "shared"));
    assert!(!on_text.names.iter().any(|it| it.name == "above_flights"));
    let on_text_partial = offered("view V() { text(\"x\", sh@) }");
    assert!(
        !on_text_partial
            .iter()
            .any(|it| it == "shared" || it == "shared*"),
        "{on_text_partial:?}"
    );
    let past =
        ask("screen S() { let where = scrolled()\n  on where.pa@st(120) { up => } }").unwrap();
    assert!(
        past.names.iter().any(|it| it.name == "past(..)"),
        "{:?}",
        past.names.iter().map(|it| &it.name).collect::<Vec<_>>()
    );
    let past_dot = offered("screen S() { let where = scrolled()\n  on where.@ { up => } }");
    assert!(past_dot.iter().any(|it| it == "past(..)*"), "{past_dot:?}");
}

#[test]
fn it_offers_mark_and_scroll_show() {
    let on_box = offered("view V() { box(ma@) { text(\"x\") } }");
    assert!(on_box.iter().any(|it| it == "mark*"), "{on_box:?}");
    let on_text = ask("view V() { text(\"x\", ma@rk: \"a\") }").unwrap();
    assert!(
        on_text.names.iter().any(|it| it.name == "mark"),
        "{:?}",
        on_text.names.iter().map(|it| &it.name).collect::<Vec<_>>()
    );
    let on_above = ask("view V() { above(() => {}, ma@rk: \"a\") { text(\"x\") } }").unwrap();
    assert!(!on_above.names.iter().any(|it| it.name == "mark"));
    let show_dot = offered("screen S() { let where = scrolled()\n  button(\"Go\") { where.@ } }");
    assert!(show_dot.iter().any(|it| it == "show(..)*"), "{show_dot:?}");
    let at_cases = offered(
        "screen S() { let where = scrolled()\n  button(\"Go\") { where.show(\"a\", at: .@) } }",
    );
    for case in [".Start*", ".Center*", ".End*"] {
        assert!(
            at_cases.iter().any(|it| it == case),
            "{case} in {at_cases:?}"
        );
    }
}

#[test]
fn it_offers_display_use_and_sizes() {
    let use_dot = offered("fn main() { Display.@ }");
    assert!(use_dot.iter().any(|it| it == "use(..)*"), "{use_dot:?}");
    let sizes = offered("fn main() { Display.use(.@) }");
    for case in [".Phone*", ".Compact*", ".Medium*", ".Large*"] {
        assert!(sizes.iter().any(|it| it == case), "{case} in {sizes:?}");
    }
}

#[test]
fn it_offers_saved_places() {
    for code in [
        "saved(in: @) source a: int = f()",
        "saved(in: .@) source a: int = f()",
        "saved source in @",
        "saved source in .@",
        "scope Account(key id: text) {\n  saved source in .@\n}",
    ] {
        let got = offered(code);
        assert_eq!(got, vec![".device*", ".cache*"], "{code}");
    }
}
