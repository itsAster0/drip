//! The short forms become what the longer ones make: the same module, word for word. And how each one is written.

use drip_code::encode;
use drip_compiler::{Source, build, check, format, typed::DeclKind};

/// The module with all functions of `text` that need no type.
fn module(text: &str) -> Vec<u8> {
    let source = Source {
        name: "app",
        text,
        plugin: false,
    };
    let checked = check(&[source]);
    let shown = checked.errors.iter().map(|it| it.show_in(&[("app", text)]));
    let shown: String = shown.collect();
    let app = checked.app.unwrap_or_else(|| panic!("{shown}in:\n{text}"));
    let own = |id: &usize| {
        let decl = &app.decls[*id];
        decl.file == 0 && matches!(&decl.kind, DeclKind::Fn(it) if it.generics.is_empty())
    };
    let wanted: Vec<usize> = (0..app.decls.len()).filter(own).collect();
    let built = build(&app, &wanted).unwrap_or_else(|errors| panic!("{errors:?}"));
    for run in &built.runs {
        assert!(run.func.is_ok(), "{:?}", run.func);
    }
    encode(&built.module)
}

fn are_the_same(before: &str, pairs: &[(&str, &str)]) {
    for (short, long) in pairs {
        let [a, b] = [short, long].map(|it| module(&format!("{before}{it}\n")));
        assert!(a == b, "{short}\nis another module than\n{long}");
    }
}

#[test]
fn an_input_that_is_named_like_its_value_says_it_once() {
    are_the_same(
        "type Item { id: int, name: text }\nenum Load { Done(count: int) }\n\
         fn area(w: int, h: int = 1) -> int { w * h }\n",
        &[
            (
                "fn f(w: int, h: int) -> int { area(h:, w:) }",
                "fn f(w: int, h: int) -> int { area(h: h, w: w) }",
            ),
            (
                "fn f(h: int) -> int { 2.area(h:) }",
                "fn f(h: int) -> int { 2.area(h: h) }",
            ),
            (
                "fn f(count: int) -> Load { .Done(count:) }",
                "fn f(count: int) -> Load { .Done(count: count) }",
            ),
            (
                "fn f(h: int) -> int {\n  return area(\n    h:\n    w: 2\n  )\n}",
                "fn f(h: int) -> int { area(h: h, w: 2) }",
            ),
        ],
    );
}

#[test]
fn the_formatter_writes_the_short_input() {
    for (written, want) in [
        ("f(name: name)", "f(name:)"),
        ("f(name: name, 1, id: id)", "f(name:, 1, id:)"),
        ("f(name :  name,)", "f(name:)"),
        ("Item { id: id, name: \"a\" }", "Item { id, name: \"a\" }"),
        ("Item { ..old, id: id }", "Item { ..old, id }"),
        ("f(Item { id: id }, g(id: id))", "f(Item { id }, g(id:))"),
        ("f(name:)", "f(name:)"),
        // Only when the name is all of the value.
        ("f(name: name.len)", "f(name: name.len)"),
        ("f(name: name + 1)", "f(name: name + 1)"),
        ("f(name: name(1))", "f(name: name(1))"),
        ("f(name: name => 1)", "f(name: name => 1)"),
        ("f(name: (name))", "f(name: (name))"),
        ("f(name: it.name)", "f(name: it.name)"),
        ("[name: name]", "[name: name]"),
    ] {
        let line = |code: &str| format!("fn a() {{\n  let x = {code}\n}}\n");
        assert_eq!(format(&line(written)).unwrap(), line(want));
        assert_eq!(format(&line(want)).unwrap(), line(want));
    }
    for (written, want) in [
        // The value goes on in the next line.
        (
            "let x = f(\n  name: name\n    .trim()\n)\n",
            "let x = f(\n  name: name.trim()\n)\n",
        ),
        (
            "let x = f(\n  name: name\n  id: id // why\n)\n",
            "let x = f(\n  name:\n  id: // why\n)\n",
        ),
        // The comment is about the value, so both stay.
        (
            "let x = Item {\n  id: // why\n    id\n}\n",
            "let x = Item {\n  id: // why\n    id\n}\n",
        ),
    ] {
        assert_eq!(format(written).unwrap(), want);
        assert_eq!(format(want).unwrap(), want);
    }
}
