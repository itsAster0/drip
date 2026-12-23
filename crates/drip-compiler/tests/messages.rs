use drip_compiler::read;
#[test]
fn show_all() {
    for source in [
"fn (a: int) { }","let in = 1","fn f() {\n  if a = b { c() }\n}","fn f() {\n  text(\"hello)\n  go()\n}","fn f() {\n  if a {\n    b()\n}\n\nfn g() { }",
"fn f() { }\n}\nfn g() { }","fn f() {\n  a();\n  b();\n}","fn f() {\n  let x = a else return\n}","fn f(x: int??) { }","let x = 5min","let x = #FFF",
"let x = 'a'","fn f() {\n  let x = a\n    && b\n}","print(1)","var x = 1","fn f() {\n  i++\n}","fn f() {\n  match a {\n    .B show()\n    _ => 1\n  }\n}",
"fn f() {\n  a() b()\n}","fn f() {\n  if a and b { }\n}","fn f() {\n  if a === b { }\n}","/* hi */","type A = text","fn f() {\n  fn g() { }\n}","fn f(a) { }",
"fn f() {\n  match a { Load.Failed(b) => 1 }\n}","let x = a ? b : c","let x = 99999999999999999999","fn f() {\n  state x = 1\n}","fn getName() { }","type point { x: int }",
"function f() { }","class Foo { a: int }","fn f() {\n  if (a) b()\n}","let x = a?.b","fn f() -> int { return x else fail }","let a, b = c()","fn f() {\n  x = null\n}",
"fn f() {\n  for (x in y) { }\n}","fn f(): int { }","let x = Item { ..old, a = 1 }","let x = foo(a b)","fn f() {\n  1 = 2\n}","let t = \"{}\"","let t = \"\\d\"","state x: int?","saved source a: int","fn f() {\n  let x\n}",
"theme A { colors { a = 1 } }","source x: int = f() keep for 1d fresh for 1h","let x = a < b < c","let x = fail","job Sync { a() }","fn f() {\n  g(a, b\n  h()\n}","scope A(key id: text) {\n  fn f() { }\n}","pub use a","let x = [1, 2: 3]","fn f() {\n  return => 3\n}","let x = (a, b)","let x = [1, 2","fn f() {\n  while a\n  b()\n}","let x = ","@","fn f() -> T! LoginError { }","enum A { b }","effect A { get() { } }","fn f() { else { } }","let x = c => c = 1", "fn f() {\n  retry(3) { a() } b\n}","let x = 1_000","test \"a {b}\" { }","view A() { on open }"
    ] {
        for e in read(source).errors { let (l, c) = e.place(source); println!("        ({source:?}, {:?}, {:?}),", format!("{l}:{c} {}", e.message), e.fix.unwrap_or_default()); }
    }
}
