//! What a mistake says, word for word.

use drip_compiler::{format, read};

/// Source with one mistake, where and what the error is, and how to fix it.
const MISTAKES: [(&str, &str, &str); 113] = [
    (
        "fn (a: int) { }",
        "1:4 Expected the name of a function, but found `(`",
        "",
    ),
    (
        "let in = 1",
        "1:5 `in` is a word of the language, so it can't be a name",
        "pick another name",
    ),
    (
        "fn f() {\n  if a = b { c() }\n}",
        "2:8 `=` sets a value",
        "to compare, use `==`",
    ),
    (
        "fn f() {\n  text(\"hello)\n  go()\n}",
        "2:8 This text has no end on its line",
        "put a `\"` where it ends",
    ),
    (
        "fn f() {\n  if a {\n    b()\n}\n\nfn g() { }",
        "1:8 This `{` is never closed",
        "add a `}`",
    ),
    (
        "fn f() { }\n}\nfn g() { }",
        "2:1 This `}` closes nothing",
        "leave it out, or add what it should close",
    ),
    (
        "fn f() {\n  a();\n  b();\n}",
        "2:6 There is no `;`. The end of the line ends a statement",
        "leave out every one",
    ),
    (
        "fn f() {\n  let x = a else return\n}",
        "2:18 `return` after `else` needs braces",
        "write `else { return }`",
    ),
    (
        "fn f(x: int??) { }",
        "1:12 A `T?` can't hold another `T?`",
        "write one `?`",
    ),
    (
        "let x = 5min",
        "1:9 `5min` is neither a number nor a length of time",
        "a length of time ends in `ms`, `s`, `m`, `h` or `d`",
    ),
    (
        "let x = #FFF",
        "1:9 A colour is `#` and six digits from 0 to F",
        "write `#FFFFFF`",
    ),
    (
        "let x = 'a'",
        "1:9 Text goes between double quotes",
        "write `\"` in place of `'`",
    ),
    (
        "fn f() {\n  let x = a\n    && b\n}",
        "3:5 A line can't start with `&&`",
        "put it at the end of the line before",
    ),
    (
        "print(1)",
        "1:1 Only declarations can be at the top of a file",
        "put this in a function, a screen, an `on` or a `test`",
    ),
    (
        "var x = 1",
        "1:1 A `var` can only be in a function",
        "use `let` for a value that never changes, or `state` for one that does",
    ),
    ("fn f() {\n  i++\n}", "2:5 There is no `++`", "write `+= 1`"),
    (
        "fn f() {\n  match a {\n    .B show()\n    _ => 1\n  }\n}",
        "3:8 Expected `=>` after the case, but found `show`",
        "",
    ),
    (
        "fn f() {\n  a() b()\n}",
        "2:7 The statement ends before `b`",
        "put the next statement on its own line, or two spaces after this one",
    ),
    (
        "fn f() {\n  if a and b { }\n}",
        "2:8 There is no `and`",
        "write `&&`",
    ),
    (
        "fn f() {\n  if a === b { }\n}",
        "2:8 There is no `===`",
        "write `==`",
    ),
    (
        "/* hi */",
        "1:1 There are no `/* */` comments",
        "start each line with `//`",
    ),
    (
        "type A = text",
        "1:10 A type can't be a second name for another type",
        "write `type A = new text` for a text of its own kind, or `type A { name: text }` for a record",
    ),
    (
        "data Course { name: text }",
        "1:1 There is no `data`",
        "write `type`",
    ),
    (
        "type Course(name: text)",
        "1:12 The fields of a type go in `{ }`",
        "write `type Course { name: text }`",
    ),
    (
        "view Row(a: int) -> int { 1 }",
        "1:18 A `view` gives nothing back",
        "leave out the `->`, or write `fn` for something that gives a value",
    ),
    (
        "fn f() {\n  var counts = {}\n}",
        "2:16 `{ }` isn't a value",
        "write `var counts: [text: int] = [:]` for an empty map, with the types of what it will hold",
    ),
    (
        "fn f() {\n  var counts: [text: int] = {}\n}",
        "2:29 `{ }` isn't a value",
        "write `[:]` for an empty map, or `[]` for an empty list",
    ),
    (
        "fn f() {\n  var counts = { a: 1 }\n}",
        "2:16 A value can't start with `{`",
        "a map is written `[\"a\": 1]`, and a record has its name before the `{`",
    ),
    (
        "fn f() {\n  match a {\n    None => b()\n  }\n}",
        "3:5 A case starts with a dot or is `_`, but found `None`",
        "a value that can be `nil` has no cases. Write `if let x = .. { } else { }`",
    ),
    (
        "fn f() {\n  fn g() { }\n}",
        "2:3 A function can't be inside another one",
        "put it at the top of the file, or write `let f = x => ..`",
    ),
    (
        "fn f(a) { }",
        "1:7 `a` needs a type, but found `)`",
        "write `a: int`, or whatever it is",
    ),
    (
        "fn f() {\n  match a { Load.Failed(b) => 1 }\n}",
        "2:13 A case starts with a dot or is `_`, but found `Load`",
        "write `.Failed`",
    ),
    (
        "let x = a ? b : c",
        "1:11 There is no `a ? b : c`",
        "write `if a { b } else { c }`",
    ),
    (
        "let x = 99999999999999999999",
        "1:9 This number is too large for an `int`",
        "add `.0` to make it a `num`",
    ),
    (
        "fn f() {\n  state x = 1\n}",
        "2:3 `state` can't be inside a function or a block",
        "move it to the top of the file, the screen or the view. A row that keeps something is a `view` of its own. A function has `var`",
    ),
    (
        "fn getName() { }",
        "1:4 The name of a function is written in lower case",
        "write `get_name`",
    ),
    (
        "type point { x: int }",
        "1:6 The name of a type starts with a capital letter",
        "write `Point`",
    ),
    (
        "function f() { }",
        "1:1 There is no `function`",
        "write `fn`",
    ),
    (
        "class Foo { a: int }",
        "1:1 There is no `class`",
        "write `type`",
    ),
    (
        "fn f() {\n  if (a) b()\n}",
        "2:10 Expected a block, but found `b`",
        "write `{ }` around what it does",
    ),
    (
        "let x = a ? .Full : .Empty",
        "1:11 There is no `a ? b : c`",
        "write `if a { b } else { c }`",
    ),
    (
        "fn f() {\n  a?.b = 1\n}",
        "2:3 What comes after `?.` can't be set, because it may not be there",
        "write `if let x = a { x.b = .. }`",
    ),
    (
        "fn f() {\n  a.b?.c?.d[0].e += 1\n}",
        "2:3 What comes after `?.` can't be set, because it may not be there",
        "write `if let x = a.b?.c { x.d[0].e += .. }`",
    ),
    (
        "fn f() {\n  var { a, b } = c\n}",
        "2:3 Only `let` takes a record apart",
        "write `let { .. }`, and a `var` of its own for what changes",
    ),
    (
        "fn f() {\n  let { a: x, b } = c.d\n}",
        "2:9 `a` keeps its own name in a `let { }`",
        "write `let x = c.d.a` on a line of its own",
    ),
    (
        "fn f() {\n  let { a: a, b } = c()\n}",
        "2:9 `a` keeps its own name in a `let { }`",
        "write only `a`",
    ),
    (
        "fn f() {\n  let { a, b: { d, e } } = c()\n}",
        "2:12 `b` keeps its own name in a `let { }`",
        "write `let { .. } = it.b` on a line of its own",
    ),
    (
        "fn f() {\n  let { a, ..b } = c\n}",
        "2:12 `let { }` only names the fields it takes",
        "leave the `..` out",
    ),
    (
        "fn f() {\n  let { } = c\n}",
        "2:7 This takes no field out of the record",
        "name them, as in `let { id, name } = item`",
    ),
    (
        "fn f() {\n  let { a }: Item = c\n}",
        "2:12 The fields have their types already",
        "leave the type out",
    ),
    (
        "fn f() {\n  let { a }\n}",
        "2:12 Expected `=` and a record, but found the end of the line",
        "",
    ),
    (
        "fn f() {\n  let [a, b] = c\n}",
        "2:7 `let` takes only a record apart, as in `let { id, name } = item`",
        "write one `let` for each value",
    ),
    (
        "fn f() {\n  let (a, b) = c\n}",
        "2:7 `let` takes only a record apart, as in `let { id, name } = item`",
        "write one `let` for each value",
    ),
    (
        "fn f() {\n  if let { a } = c { }\n}",
        "2:10 `if let` gives one value a name, and takes no record apart",
        "write `if let x = .. { }`, and in it `let { id, name } = x`",
    ),
    (
        "let { a } = c",
        "1:1 Only a function or a view takes a record apart",
        "write one `let` for each name",
    ),
    (
        "let x = a?.[0]",
        "1:12 Expected a name after the dot, but found `[`",
        "",
    ),
    (
        "fn f() -> int { return x else fail }",
        "1:26 `else` can't be here",
        "it goes after an `if`, after the value of a `let` or an `=`, or after a call on its own line",
    ),
    (
        "let a, b = c()",
        "1:8 Only `let` with `together` takes several names",
        "write one `let` for each name",
    ),
    (
        "fn f() {\n  x = null\n}",
        "2:7 There is no `null`",
        "write `nil`",
    ),
    (
        "fn f() {\n  for (x in y) { }\n}",
        "2:7 A `for` has no brackets",
        "write `for item in items { }`",
    ),
    (
        "fn f(): int { }",
        "1:7 What a function gives comes after `->`",
        "write `->` in place of `:`",
    ),
    (
        "let x = Item { ..old, a = 1 }",
        "1:25 A field gets its value with `:`",
        "write `a: ..`",
    ),
    (
        "let x = foo(a b)",
        "1:15 Expected a `,` or the end of the list, but found `b`",
        "put a `,` between them",
    ),
    (
        "fn g() {\n  let f = (x: int?) => { }\n}",
        "2:11 A function without a name takes no types on its inputs",
        "write `let f: (int?) -> nil = x => { .. }`",
    ),
    (
        "fn g() {\n  let add = (a: int, b: int) -> int => a + b\n}",
        "2:13 A function without a name takes no types on its inputs",
        "write `let add: (int, int) -> int = (a, b) => ..`",
    ),
    (
        "fn f() {\n  1 = 2\n}",
        "2:3 Only a name, a field or a place in a list can be set",
        "to compare, use `==`",
    ),
    (
        "let t = \"{}\"",
        "1:11 There is no value between these braces",
        "write `\\{` for a brace",
    ),
    (
        "let t = \"\\d\"",
        "1:10 `\\d` means nothing in a text",
        "use `\\{`, `\\\"`, `\\\\`, `\\n`, `\\r`, `\\t` or `\\u{915}`, and `\\\\` for a `\\` itself",
    ),
    (
        "type A { b as \"c\": text }",
        "1:12 `as` comes after the type",
        "write `b: text as \"..\"`, or whatever type it has",
    ),
    (
        "type A { b: text = \"\" as \"c\" }",
        "1:23 `as` comes before the default",
        "write it right after the type, and the default after it",
    ),
    (
        "type A { b: text as \"{c}\" }",
        "1:21 This can't be a name outside",
        "write a text of one line without values in it, and `\\{` for a brace",
    ),
    (
        "fn a(b: text as \"c\") { }",
        "1:14 Only a field of a `type` and a case of an `enum` have another name outside",
        "leave out the `as` and its text",
    ),
    (
        "let t = \"a\\u0915b\"",
        "1:11 The number of a character goes between braces",
        "write its number with 1 to 6 digits from 0 to F, as in `\\u{915}`",
    ),
    (
        "let t = \"\\u{d800}\"",
        "1:10 No character has the number in `\\u{d800}`",
        "write its number with 1 to 6 digits from 0 to F, as in `\\u{915}`",
    ),
    (
        "state x: int?",
        "1:14 `x` needs a value to start with, but found the end of the file",
        "write `x = 0`, or whatever it starts with",
    ),
    (
        "saved(in: .disk) x = 0",
        "1:12 `disk` is no place for a `saved`",
        "write `saved(in: .cache)` for what the phone may clear, `saved(in: .device)` for what stays out of backups, or only `saved`",
    ),
    (
        "saved(.cache) x = 0",
        "1:7 Expected `in:`, but found `.`",
        "write `saved(in: .cache)` for what the phone may clear, `saved(in: .device)` for what stays out of backups, or only `saved`",
    ),
    (
        "saved(in: Synced) x = 0",
        "1:11 `Synced` is no place for a `saved`",
        "write `saved(in: .cache)` for what the phone may clear, `saved(in: .device)` for what stays out of backups, or only `saved`",
    ),
    (
        "saved(in: .files) source a: int = f()",
        "1:12 `files` is no place for a `saved`",
        "write `saved(in: .cache)` for what the phone may clear, `saved(in: .device)` for what stays out of backups, or only `saved`",
    ),
    (
        "saved source in .files",
        "1:18 `files` is no place for a `saved source`",
        "write `.device` for answers that stay on this phone, or `.cache` for answers the phone may clear",
    ),
    (
        "saved source in device",
        "1:17 `device` is no place for a `saved source`",
        "write `.device` for answers that stay on this phone, or `.cache` for answers the phone may clear",
    ),
    (
        "saved in .device",
        "1:7 A place for all answers is written `saved source in .device`",
        "write `saved source in .device` (only `saved source` answers use it, not plain `saved` values)",
    ),
    (
        "scope Account(key id: text) saved(in: .device) { }",
        "1:29 Write `saved source in .device` inside the scope, not on its header",
        "put `saved source in .device` inside `{ .. }` so it applies only to `saved source` answers, not plain `saved` values",
    ),
    (
        "pub saved source in .device",
        "1:1 `pub` means nothing here",
        "leave it out",
    ),
    (
        "saved source a: int",
        "1:20 Expected `=` and the function that fetches it, but found the end of the file",
        "",
    ),
    (
        "fn f() {\n  let x\n}",
        "2:8 `x` needs a value, but found the end of the line",
        "write `let x = 0`, or whatever it is",
    ),
    (
        "theme A { colors { a = 1 } }",
        "1:22 Expected `:` and a value, but found `=`",
        "write `a: 12`, or whatever it is",
    ),
    (
        "source x: int = f() keep for 1d fresh for 1h",
        "1:33 `fresh for` goes before `keep for`",
        "",
    ),
    (
        "let x = a < b < c",
        "1:15 Only two values can be compared at a time",
        "write `a < b && b < c`",
    ),
    (
        "let x = fail",
        "1:13 `fail` needs to say why",
        "write `fail(\"why\")`",
    ),
    (
        "job Sync { a() }",
        "1:10 Expected the inputs in `( )`, but found `{`",
        "a word from a plugin is written `job Sync() { }`",
    ),
    (
        "fn f() {\n  g(a, b\n  h()\n}",
        "2:4 This `(` is never closed",
        "add a `)`",
    ),
    (
        "scope A(key id: text) {\n  fn f() { }\n}",
        "2:3 Functions, screens and views aren't written inside a scope",
        "put it after the scope and write `in` and the scope's name before its `{`",
    ),
    ("pub use a", "1:1 `pub` means nothing here", "leave it out"),
    (
        "let x = [1, 2: 3]",
        "1:9 This is half a list and half a map",
        "write `key: value` for each one, or for none",
    ),
    (
        "fn f() {\n  return => 3\n}",
        "2:10 Expected a value, but found `=>`",
        "",
    ),
    ("let x = (a, b)", "1:9 Brackets hold one value", ""),
    ("let x = [1, 2", "1:9 This `[` is never closed", "add a `]`"),
    (
        "fn f() {\n  while a\n  b()\n}",
        "2:10 Expected a block, but found the end of the line",
        "write `{ }` around what it does",
    ),
    (
        "let x = ",
        "1:8 Expected a value, but found the end of the file",
        "",
    ),
    ("@", "1:1 `@` means nothing here", ""),
    (
        "fn f() -> T! LoginError { }",
        "1:14 No space goes between the `!` and the kind of error",
        "write `!LoginError`",
    ),
    (
        "enum A { b }",
        "1:10 The name of a case starts with a capital letter",
        "write `B`",
    ),
    (
        "effect A { get() { } }",
        "1:18 An effect only says what it looks like",
        "leave out the block, and write it in `answer Name { }`",
    ),
    (
        "fn f() { else { } }",
        "1:10 `else` can't be here",
        "it goes after an `if`, after the value of a `let` or an `=`, or after a call on its own line",
    ),
    (
        "let x = c => c = 1",
        "1:16 After `=>` comes one value, and a statement needs braces",
        "write `=> { .. }`",
    ),
    (
        "fn f() {\n  retry(3) { a() } b\n}",
        "2:20 The statement ends before `b`",
        "put the next statement on its own line, or two spaces after this one",
    ),
    (
        "let x = 1_000",
        "1:9 A number has only digits",
        "leave out the `_`",
    ),
    (
        "test \"a {b}\" { }",
        "1:6 The name of a test has no values in it",
        "write `\\{` for a brace",
    ),
    (
        "fn f() {\n  fail(a, b, c)\n}",
        "2:7 `fail` takes why it failed, or an error and a message",
        "write `fail(\"why\")` or `fail(err, \"why\")`",
    ),
    (
        "view A() { on open }",
        "1:20 Expected a block, but found `}`",
        "put it in `{ }`",
    ),
    (
        "let x = decode<[int]>(s)",
        "1:21 A call doesn't take type inputs in `< >`",
        "write the type on `let`, as in `let x: T = f(..)`",
    ),
    (
        "let _ = 1",
        "1:5 `_` isn't a name",
        "only `match`, `for` and small functions take `_`; pick a name here",
    ),
];

#[test]
fn each_mistake_has_one_message() {
    for (source, message, fix) in MISTAKES {
        let errors = read(source).errors;
        assert_eq!(errors.len(), 1, "{source}: {errors:?}");
        let (line, column) = errors[0].place(source);
        assert_eq!(
            format!("{line}:{column} {}", errors[0].message),
            message,
            "{source}"
        );
        assert_eq!(errors[0].fix.as_deref().unwrap_or(""), fix, "{source}");
        assert!(format(source).is_err());
    }
}

#[test]
fn an_error_can_get_another_message() {
    let source =
        "fn f() -> nil! {\n  g() else err { fail(err, \"Couldn't load your marks\") }\n}\n";
    assert_eq!(format(source).unwrap(), source);
}

#[test]
fn a_reserved_word_cannot_name_an_input() {
    let bad = "fn date(t: time, in: Zone) -> date { t.date(in: UTC) }\n";
    let errors = read(bad).errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors[0].message,
        "`in` is a word of the language, so it can't be a name"
    );
    // Calling a built-in with a named `in:` argument stays valid.
    let call = "fn date(t: time, zone: Zone) -> date { t.date(in: zone) }\n";
    assert_eq!(format(call).unwrap(), call);
}

#[test]
fn an_error_shows_its_line() {
    let source = "fn f() {\n\tlet größe = 5min\n}\n";
    let shown: String = read(source)
        .errors
        .iter()
        .map(|error| error.show("app.drip", source))
        .collect();
    let name = "\
app.drip:2:6: A name has only the letters a to z, digits and `_`
  2 |  let größe = 5min
    |      ^^^^^
";
    assert_eq!(shown, name);
}

#[test]
fn it_goes_on_after_a_mistake() {
    let source = r#"use 5
type Course { id text, name: text }
fn first(a) {
  let = 3
  if x = 1 {
    pin(a b)
    go("Hello)
  }
  for i of items {
    state seen = 1
  }
  match x { A => 1, .B => 2, C => 3 }
}
look card { fill .card  pad: 12 }
enum Step { Done, .Next }
view Row( { text("never read") }

screen Home() {
  text("{a b}")
  button("Go") { go() else return }
}
fn fine() { 1 }
fn last() { a ! }
"#;
    let errors = read(source).errors;
    let lines: Vec<usize> = errors.iter().map(|error| error.place(source).0).collect();
    assert_eq!(
        lines,
        [1, 2, 3, 4, 5, 6, 7, 9, 10, 12, 14, 15, 16, 19, 20, 23]
    );
}

#[test]
fn backslash_inside_text_braces_suggests_escaping_brace() {
    let source = "let s = \"{\\\"a\\\":1}\"\n";
    let errors = read(source).errors;
    assert!(!errors.is_empty(), "{errors:?}");
    assert_eq!(
        errors[0].message,
        "`\\` means nothing inside `{ }` of a text"
    );
    assert_eq!(
        errors[0].fix.as_deref(),
        Some("write `\\{` for a literal `{` in a text")
    );
}
