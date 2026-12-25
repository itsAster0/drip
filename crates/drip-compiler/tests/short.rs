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

#[test]
fn what_may_not_be_there_is_an_if_let() {
    are_the_same(
        "type Room { name: text, floor: int?, seats: [int] = [], sure: bool = true }\n\
         type Mentor { name: text, room: Room?, age: int = 40 }\n\
         type Student { name: text, mentor: Mentor? }\n\
         state greeted: [text] = []\n\
         fn label(it: Mentor, end: text = \".\") -> text { \"{it.name}{end}\" }\n\
         fn greet(it: Mentor, how: text) { greeted.push(\"{how} {it.name}\") }\n\
         fn seat(it: Room, n: int) -> int? { it.seats.get(n) }\n\
         fn number(n: int) -> int { greeted.push(\"n\")  return n }\n",
        &[
            (
                "fn f(it: Student) -> text? { it.mentor?.name }",
                "fn f(it: Student) -> text? { if let x = it.mentor { x.name } else { nil } }",
            ),
            (
                "fn f(it: Student) -> text { it.mentor?.name ?? \"None\" }",
                "fn f(it: Student) -> text { (if let x = it.mentor { x.name } else { nil }) ?? \"None\" }",
            ),
            // The rest is left out too.
            (
                "fn f(it: Student) -> int? { it.mentor?.name.upper().len }",
                "fn f(it: Student) -> int? { if let x = it.mentor { x.name.upper().len } else { nil } }",
            ),
            // A `T?` stays one.
            (
                "fn f(it: Mentor) -> int? { it.room?.floor }",
                "fn f(it: Mentor) -> int? { if let x = it.room { x.floor } else { nil } }",
            ),
            (
                "fn f(it: Student) -> int? { it.mentor?.room?.floor }",
                "fn f(it: Student) -> int? {\n  return if let x = it.mentor { if let y = x.room { y.floor } else { nil } } else { nil }\n}",
            ),
            // Its inputs are only worked out when it's called.
            (
                "fn f(it: Room?) -> int? { it?.seat(number(1)) }",
                "fn f(it: Room?) -> int? { if let x = it { x.seat(number(1)) } else { nil } }",
            ),
            (
                "fn f(it: Mentor?, end: text?) -> text? { it?.label(end?.trim() ?? \"!\") }",
                "fn f(it: Mentor?, end: text?) -> text? {\n  return if let x = it { x.label((if let y = end { y.trim() } else { nil }) ?? \"!\") } else { nil }\n}",
            ),
            (
                "fn f(it: Room?) -> int? { it?.seats[0] }",
                "fn f(it: Room?) -> int? { if let x = it { x.seats[0] } else { nil } }",
            ),
            (
                "fn f(it: Student) { it.mentor?.greet(\"Hi\") }",
                "fn f(it: Student) { if let x = it.mentor { x.greet(\"Hi\") } }",
            ),
            (
                "fn f(it: Room?) { it?.seats.push(1) }",
                "fn f(it: Room?) { if let x = it { x.seats.push(1) } }",
            ),
            (
                "fn f(it: Room?) -> int { let floor = it?.floor else { return 0 }  return floor }",
                "fn f(it: Room?) -> int {\n  let floor = if let x = it { x.floor } else { nil } else { return 0 }\n  return floor\n}",
            ),
        ],
    );
}

#[test]
fn a_record_that_is_taken_apart_is_a_let_for_each_field() {
    are_the_same(
        "type Room { name: text, seats: int }\n\
         type Course { attended: int, total: int = 9, room: Room? = nil }\n\
         state courses: [Course] = []\n\
         state made = 0\n\
         fn make() -> Course { made += 1  return Course { attended: 1 } }\n\
         fn load() -> Course! { if made > 2 { fail(\"No\") }  return make() }\n",
        &[
            (
                "fn f(it: Course) -> int { let { total, attended } = it  return total - attended }",
                "fn f(it: Course) -> int { let total = it.total  let attended = it.attended  return total - attended }",
            ),
            // One name alone is fine, so a name can go away again.
            (
                "fn f(it: Course) -> int { let { total } = it  return total }",
                "fn f(it: Course) -> int { let total = it.total  return total }",
            ),
            // The right side is worked out once.
            (
                "fn f() -> int { let { attended, total } = make()  return total - attended }",
                "fn f() -> int { let x = make()  let attended = x.attended  let total = x.total  return total - attended }",
            ),
            (
                "fn f() -> int { let { attended, total } = courses[0]  return total - attended }",
                "fn f() -> int { let x = courses[0]  let attended = x.attended  let total = x.total  return total - attended }",
            ),
            (
                "fn f() -> int! { let { total } = load() else fail  return total }",
                "fn f() -> int! { let x = load() else fail  let total = x.total  return total }",
            ),
            (
                "fn f() -> text { let { name } = courses.get(0)?.room else { return \"\" }  return name }",
                "fn f() -> text { let x = courses.get(0)?.room else { return \"\" }  let name = x.name  return name }",
            ),
            (
                "fn f(it: Room?) -> int { let { seats } = it else { return 0 }  return seats }",
                "fn f(it: Room?) -> int { let x = it else { return 0 }  let seats = x.seats  return seats }",
            ),
            (
                "fn f(it: Room?) -> int { if it == nil { return 0 }  let { seats } = it  return seats }",
                "fn f(it: Room?) -> int { if it == nil { return 0 }  let seats = it.seats  return seats }",
            ),
        ],
    );
}

#[test]
fn the_formatter_writes_what_is_taken_apart_like_a_record() {
    for (written, want) in [
        ("let {a,b} = c", "let { a, b } = c"),
        ("let { a, b, } = c", "let { a, b } = c"),
        ("let {\n  a\n  b\n} = c", "let {\n    a\n    b\n  } = c"),
    ] {
        let line = |code: &str| format!("fn f() {{\n  {code}\n}}\n");
        assert_eq!(format(&line(written)).unwrap(), line(want));
    }
}

#[test]
fn the_formatter_keeps_the_question_at_its_dot() {
    for (written, want) in [
        ("a ?. b", "a?.b"),
        ("a?.b?.c(1)?.d", "a?.b?.c(1)?.d"),
        ("(a?.b).c", "(a?.b).c"),
    ] {
        let line = |code: &str| format!("fn f() {{\n  let x = {code}\n}}\n");
        assert_eq!(format(&line(written)).unwrap(), line(want));
    }
    let broken = "let x = all.first()\n  ?.trim()\n  .upper()\n";
    assert_eq!(format(broken).unwrap(), broken);
    // In a `match` such a line can't be the next case, but one that starts with a dot is. So neither goes on.
    let arms = "fn f() {\n  match a {\n    .B => c\n      ?.d\n    _ => e\n  }\n}\n";
    assert!(format(arms).is_err());
}
