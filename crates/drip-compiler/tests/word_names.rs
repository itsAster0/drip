//! Table-driven check over every word of the language as an input, field, `let`, `var`, loop variable,
//! function, small-function input, and type parameter: either it can be declared AND read afterwards,
//! or its declaration itself is a mistake that says so.

use drip_compiler::{Source, check};

const WORDS: &[&str] = &[
    // The 16 reserved words.
    "let",
    "var",
    "fn",
    "return",
    "if",
    "else",
    "match",
    "for",
    "in",
    "while",
    "break",
    "continue",
    "true",
    "false",
    "nil",
    "fail",
    // Contextual keywords.
    "use",
    "as",
    "pub",
    "single",
    "word",
    "worker",
    "type",
    "value",
    "enum",
    "key",
    "rule",
    "private",
    "new",
    "state",
    "saved",
    "source",
    "fresh",
    "keep",
    "was",
    "scope",
    "on",
    "undo",
    "screen",
    "view",
    "look",
    "theme",
    "from",
    "behavior",
    "over",
    "effect",
    "answer",
    "with",
    "needs",
    "has",
    "targets",
    "settings",
    "env",
    "made",
    "by",
    "checked",
    "ignore",
    "test",
    "always",
    // Setting / limit / contextual sub-words.
    "to",
    "at",
    "most",
    "memory",
    "workers",
    "script",
    "display",
    "lower",
    "back",
    // Built-in types & special names.
    "int",
    "num",
    "bool",
    "text",
    "duration",
    "time",
    "date",
    "self",
    // Foreign-language trap words handled by the reader.
    "null",
    "undefined",
    "not",
    "and",
    "or",
    "function",
    "func",
    "fun",
    "def",
    "class",
    "struct",
    "record",
    "data",
    "interface",
    "import",
    "require",
    "include",
    "const",
    "val",
    "local",
    "component",
];

const RESERVED_OR_TRAPPED: &[&str] = &[
    "let",
    "var",
    "fn",
    "return",
    "if",
    "else",
    "match",
    "for",
    "in",
    "while",
    "break",
    "continue",
    "true",
    "false",
    "nil",
    "fail",
    "null",
    "undefined",
];

fn errors(code: &str) -> Vec<String> {
    let sources = [Source {
        name: "app",
        text: code,
        plugin: false,
    }];
    check(&sources)
        .errors
        .into_iter()
        .map(|e| format!("{}: {}", e.code, e.message))
        .collect()
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

#[test]
fn every_word_is_either_readable_or_refused_at_declaration() {
    let mut bad = Vec::new();
    for &w in WORDS {
        let cap = capitalize(w);
        let refused = RESERVED_OR_TRAPPED.contains(&w);
        let cases: &[(&str, String, String, bool)] = &[
            (
                "input",
                format!("fn f({w}: int) -> int {{ 1 }}\n"),
                format!("fn f({w}: int) -> int {{ {w} + 1 }}\n"),
                refused,
            ),
            (
                "field",
                format!("type R {{ {w}: int }}\n"),
                format!(
                    "type R {{ {w}: int }}\nfn f() -> int {{\n  let r = R {{ {w}: 1 }}\n  return r.{w} + 1\n}}\n"
                ),
                refused,
            ),
            (
                "let",
                format!("fn f() -> int {{\n  let {w} = 1\n  return 0\n}}\n"),
                format!("fn f() -> int {{\n  let {w} = 1\n  return {w} + 1\n}}\n"),
                refused,
            ),
            (
                "var",
                format!("fn f() -> int {{\n  var {w} = 1\n  return 0\n}}\n"),
                format!("fn f() -> int {{\n  var {w} = 1\n  {w} = 2\n  return {w}\n}}\n"),
                refused,
            ),
            (
                "loop",
                format!("fn f() -> int {{\n  for {w} in [1] {{ }}\n  return 0\n}}\n"),
                format!(
                    "fn f() -> int {{\n  var s = 0\n  for {w} in [1] {{ s += {w} }}\n  return s\n}}\n"
                ),
                refused,
            ),
            (
                "fn",
                format!("fn {w}() -> int {{ 1 }}\n"),
                format!(
                    "fn {w}() -> int {{ 1 }}\nfn main() -> int {{\n  {w}()\n  return {w}()\n}}\n"
                ),
                refused,
            ),
            (
                "small_input",
                format!("fn f() -> int {{\n  let g: (int) -> int = {w} => 1\n  return g(1)\n}}\n"),
                format!(
                    "fn f() -> int {{\n  let g: (int) -> int = {w} => {w} + 1\n  return g(1)\n}}\n"
                ),
                refused,
            ),
            (
                "type_param",
                format!("fn f<{cap}>(x: int) -> int {{ x }}\n"),
                format!("fn f<{cap}>(x: {cap}) -> {cap} {{ x }}\n"),
                false,
            ),
            (
                "type_param_lower",
                format!("fn f<{w}>(x: int) -> int {{ x }}\n"),
                format!("fn f<{w}>(x: {w}) -> {w} {{ x }}\n"),
                true,
            ),
        ];
        for (kind, decl_only, with_read, expect_refused) in cases {
            let decl_errs = errors(decl_only);
            let read_errs = errors(with_read);
            if decl_errs.is_empty() && !read_errs.is_empty() {
                bad.push(format!(
                    "{w} as {kind}: declared OK, but reading failed: {read_errs:?}"
                ));
            }
            if *expect_refused {
                if decl_errs.is_empty() {
                    bad.push(format!("{w} as {kind}: expected declaration mistake"));
                } else if *kind != "type_param_lower"
                    && !decl_errs.iter().any(|m| m.contains("can't be a name"))
                {
                    bad.push(format!(
                        "{w} as {kind}: mistake should say it can't be a name, got: {decl_errs:?}"
                    ));
                }
            } else if !read_errs.is_empty() {
                bad.push(format!(
                    "{w} as {kind}: expected allowed, got: {read_errs:?}"
                ));
            }
        }
    }
    // Also verify `type None { x: int }` can be constructed cleanly when followed by `{`.
    let none_record = "type None { x: int }\nfn f() -> int { (None { x: 1 }).x }\n";
    let errs = errors(none_record);
    if !errs.is_empty() {
        bad.push(format!("type None record failed: {errs:?}"));
    }
    assert!(bad.is_empty(), "word-name mismatches:\n{}", bad.join("\n"));
}
