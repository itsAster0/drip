//! Tests for building pure exported modules (`build_exports`).

use drip_compiler::typed::App;
use drip_compiler::{Source, build_exports, check_and_make};

#[expect(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

fn check(files: &[(&str, &str, bool)]) -> App {
    let srcs: Vec<Source<'_>> = files
        .iter()
        .map(|&(name, text, plugin)| Source { name, text, plugin })
        .collect();
    let shown: Vec<(&str, &str)> = srcs.iter().map(|it| (it.name, it.text)).collect();
    let checked = check_and_make(&srcs, &maker::run);
    let errs: String = checked.errors.iter().map(|e| e.show_in(&shown)).collect();
    checked
        .app
        .unwrap_or_else(|| panic!("check failed:\n{errs}"))
}

fn find(app: &App, path: &str) -> usize {
    (0..app.decls.len())
        .find(|&id| app.path(id) == path)
        .unwrap_or_else(|| panic!("no decl `{path}`"))
}

#[test]
fn builds_pure_exports_across_files_and_round_trips_bytes() {
    let marks = r#"
let bonus = 5

pub type Entry {
  name: text
  score: int
}

pub enum ParseErr {
  Empty "No marks to read"
  BadLine(line: int) "Could not read a line"
}

pub fn read_marks(raw: text) -> [Entry]!ParseErr {
  if raw == "" { fail(.Empty) }
  var out: [Entry] = []
  for line, i in raw.split("\n") {
    let parts = line.split(",")
    if parts.len != 2 { fail(.BadLine(i + 1)) }
    let score = parts[1].int() else { fail(.BadLine(i + 1)) }
    out.push(Entry { name: parts[0], score: score + bonus })
  }
  return out
}

pub worker fn total(items: [Entry]) -> int {
  var sum = 0
  for item in items { sum += item.score }
  return sum
}
"#;
    let main = "use marks\n\nscreen Home() { text(\"hi\") }\nfn main() { open(Home()) }\n";
    let app = check(&[("main", main, false), ("marks", marks, false)]);
    let wanted = [find(&app, "marks.read_marks"), find(&app, "marks.total")];
    let built = build_exports(&app, &wanted).unwrap_or_else(|e| panic!("{e:?}"));

    assert_eq!(built.module.exports.len(), 2);
    assert_eq!(built.module.exports[0].name, "marks.read_marks");
    assert!(built.module.exports[0].error.is_some());
    assert!(built.module.exports[0].result.is_some());
    assert_eq!(built.module.exports[1].name, "marks.total");
    assert!(built.module.exports[1].error.is_none());
    assert!(built.module.exports[1].result.is_some());

    // Round-trip bytes and verify checked module stays valid.
    let bytes = drip_code::encode(&built.module);
    let decoded = drip_code::decode(&bytes).unwrap();
    let checked = drip_code::check(decoded).unwrap();
    assert_eq!(checked.exports, built.module.exports);
}

#[test]
fn refuses_impure_non_pub_generic_scoped_and_non_transferable_exports() {
    // 1. Non-pub function
    let app = check(&[("m", "fn secret(x: int) -> int { x + 1 }\n", false)]);
    let err = build_exports(&app, &[find(&app, "m.secret")])
        .err()
        .expect("non-pub must fail");
    assert!(err[0].message.contains("pub"), "{:?}", err[0].message);

    // 2. Generic function
    let app = check(&[("m", "pub fn id<T>(x: T) -> T { x }\n", false)]);
    let err = build_exports(&app, &[find(&app, "m.id")])
        .err()
        .expect("generic must fail");
    assert!(
        err[0].message.contains("type parameter"),
        "{:?}",
        err[0].message
    );

    // 3. Function reading state
    let app = check(&[("m", "state n = 1\npub fn read_n() -> int { n }\n", false)]);
    let err = build_exports(&app, &[find(&app, "m.read_n")])
        .err()
        .expect("state read must fail");
    assert!(err[0].message.contains("state"), "{:?}", err[0].message);

    // 4. Function changing state
    let app = check(&[("m", "state n = 1\npub fn bump() { n = n + 1 }\n", false)]);
    let err = build_exports(&app, &[find(&app, "m.bump")])
        .err()
        .expect("state write must fail");
    assert!(err[0].message.contains("state"), "{:?}", err[0].message);

    // 5. Function using Clock effect
    let app = check(&[("m", "pub fn now() -> time { Clock.now() }\n", false)]);
    let err = build_exports(&app, &[find(&app, "m.now")])
        .err()
        .expect("effect must fail");
    assert!(
        err[0].message.contains("Clock")
            || err[0].message.contains("effect")
            || err[0].message.contains("pure"),
        "{:?}",
        err[0].message
    );

    // 6. Screen / view cannot be exported
    let app = check(&[("m", "pub screen Home() { text(\"hi\") }\n", false)]);
    let err = build_exports(&app, &[find(&app, "m.Home")])
        .err()
        .expect("screen must fail");
    assert!(!err.is_empty());

    // 7. Function taking a closure cannot be exported
    let app = check(&[(
        "m",
        "pub fn apply(f: (int) -> int, x: int) -> int { f(x) }\n",
        false,
    )]);
    let err = build_exports(&app, &[find(&app, "m.apply")])
        .err()
        .expect("fn input must fail");
    assert!(!err.is_empty());

    // 8. Function calling another worker fn is refused
    let app = check(&[(
        "m",
        "worker fn inner(x: int) -> int { x + 1 }\npub fn outer(x: int) -> int { inner(x) }\n",
        false,
    )]);
    let err = build_exports(&app, &[find(&app, "m.outer")])
        .err()
        .expect("nested worker call must fail");
    assert!(!err.is_empty());

    // 9. Function using state inside a record field default still compiles cleanly because export shapes skip defaults
    let app = check(&[(
        "m",
        "state fallback = 7\npub type Boxed { n: int = fallback }\npub fn get_n(b: Boxed) -> int { b.n }\n",
        false,
    )]);
    let built = build_exports(&app, &[find(&app, "m.get_n")]).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(built.module.states.is_empty());
}

#[test]
fn refuses_an_export_type_that_keeps_growing() {
    let src = "pub type Node<T> { next: Node<[T]>? }
pub fn read(n: Node<int>) -> int { 1 }
";
    let app = check(&[("m", src, false)]);
    let errors = build_exports(&app, &[find(&app, "m.read")]).err().unwrap();
    assert!(errors[0].message.contains("nested too deeply"));
}
