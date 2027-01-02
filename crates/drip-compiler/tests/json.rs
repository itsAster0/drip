//! The plugin `json`: random values there and back, texts that are written another way, damaged ones, and what a mistake says.

use drip_code::border::Value;
use drip_compiler::{Built, Source, build_to_run, check_and_make, typed::DeclKind};
use drip_vm::Limits;
use live::{MadeUp, Outcome};
use std::fmt::Write;
use std::time::Instant;

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const JSON: &str = include_str!("../../../plugins/json.drip");
const TYPES: &str = include_str!("json.drip");

const LIMITS: Limits = Limits {
    steps: 1_000_000_000,
    depth: 10_000,
    copies: 1_000_000_000,
    bytes: 1 << 28,
    event: 1 << 20,
};

/// Builds an app with this file, and does something with it.
fn with<R>(text: &str, then: impl FnOnce(&Built) -> R) -> R {
    let app = Source {
        name: "app",
        text,
        plugin: false,
    };
    let json = Source {
        name: "json",
        text: JSON,
        plugin: true,
    };
    let checked = check_and_make(&[app, json], &maker::run);
    let mut files = vec![("app", text), ("json", JSON)];
    files.extend(checked.made.iter().map(|it| (&*it.name, &*it.text)));
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    assert!(checked.errors.is_empty(), "{shown}");
    let app = checked.app.unwrap();
    let main =
        |it: &drip_compiler::typed::Decl| it.name == "main" && matches!(it.kind, DeclKind::Fn(_));
    let main = app.decls.iter().position(main).unwrap();
    then(&build_to_run(&app, &[main]).unwrap_or_else(|errors| panic!("{errors:?}")))
}

fn gave(built: &Built) -> String {
    let start = &built.runs[0].start;
    let outcome = live::run(built.module.clone(), start, LIMITS, &mut MadeUp { left: 1 });
    match outcome {
        Outcome::Gave(values) => match values.as_slice() {
            [Value::Text(text)] => text.clone(),
            _ => panic!("no text"),
        },
        Outcome::Bug(failure) => {
            let places: Vec<_> = failure.places.iter().map(|it| (it.func, it.at)).collect();
            let lines = built.lines(&[("app", ""), ("json", JSON)]);
            panic!("{}", lines.show(failure.bug, &places))
        }
        _ => panic!("it didn't come to its end"),
    }
}

/// A text in Drip that is this one.
fn literal(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' | '{' => out.extend(['\\', c]),
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            c => out.push(c),
        }
    }
    out + "\""
}

/// What `back` in `json.drip` gives for each text: the value written again, or `!` and the mistake.
fn back(texts: &[String]) -> Vec<String> {
    let all: Vec<String> = texts.iter().map(|it| literal(it)).collect();
    let main = format!(
        "{TYPES}\nfn main() -> text {{ [\n{}\n].map(it => back(it)).join(\"\\n~\\n\") }}\n",
        all.join(",\n")
    );
    let gave = with(&main, gave);
    let gave: Vec<String> = gave.split("\n~\n").map(str::to_string).collect();
    assert_eq!(gave.len(), texts.len());
    gave
}

/// Two names in `json.drip` that look strange outside.
const NOTE: &str = "{a} \\\"note\\\" \\\\";
const FINE: &str = "\"it's \\\"fine\\\"\"";

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, count: usize) -> usize {
        ((self.next() >> 11) % count as u64) as usize
    }

    fn one<'t>(&mut self, all: &[&'t str]) -> &'t str {
        all[self.below(all.len())]
    }
}

/// Writes the same values twice: as `encode` does, and in another way that means the same.
struct Writer {
    random: Random,
    plain: String,
    other: String,
}

impl Writer {
    fn both(&mut self, text: &str) {
        self.plain += text;
        self.other += text;
    }

    fn space(&mut self) {
        while self.random.below(4) == 0 {
            self.other += self.random.one(&[" ", "\n", "\t", "  "]);
        }
    }

    /// A sign with space around it.
    fn sign(&mut self, sign: &str) {
        self.space();
        self.both(sign);
        self.space();
    }

    fn text(&mut self) {
        let count = self.random.below(7);
        self.both("\"");
        for _ in 0..count {
            let all = [
                ("a", "\\u0061"),
                ("Ab c", "Ab c"),
                ("é", "\\u00e9"),
                ("ÿ", "\\u00FF"),
                ("जय", "जय"),
                ("क", "\\u0915"),
                ("🙂", "\\ud83d\\ude42"),
                ("\u{10ffff}", "\\uDBFF\\uDFFF"),
                ("\u{10000}a", "\\ud800\\udc00a"),
                ("\\u0000", "\\u0000"),
                // Halves of a pair, which are never next to one that fits.
                ("\u{fffd}.", "\\ud83d."),
                ("\u{fffd}", "\\ude42"),
                ("\u{fffd}\\n", "\\ud83d\\n"),
                ("\u{fffd}\\\\ude42", "\\ud83d\\\\ude42"),
                ("\u{fffd}🙂", "\\ud83d\\ud83d\\ude42"),
                ("\u{fffd}é", "\\ud83d\\u00e9"),
                ("/", "\\/"),
                ("\\\"", "\\u0022"),
                ("\\\\", "\\\\"),
                ("\\\\", "\\u005c"),
                ("\\n", "\\u000A"),
                ("\\r", "\\r"),
                ("\\t", "\\t"),
                ("\\u0008", "\\b"),
                ("\\u000c", "\\f"),
                ("\\u001f", "\\u001f"),
                ("{,:}[]", "{,:}[]"),
                ("u0041", "u0041"),
            ];
            let (plain, other) = all[self.random.below(all.len())];
            self.plain += plain;
            let as_plain = self.random.below(2) == 0;
            self.other += if as_plain { plain } else { other };
        }
        self.both("\"");
    }

    fn int(&mut self) {
        let number = match self.random.below(8) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => 0,
            3 => self.random.next() as i64,
            _ => self.random.below(2001) as i64 - 1000,
        };
        self.both(&number.to_string());
    }

    fn num(&mut self) {
        let number = match self.random.below(6) {
            0 => self.random.below(100) as f64 / 4.0,
            1 => -(self.random.below(100_000) as f64) / 100.0,
            2 => 0.1 + 0.2,
            3 => loop {
                let it = f64::from_bits(self.random.next());
                if it.is_finite() {
                    break it;
                }
            },
            4 => self.random.next() as f64 / 1e9,
            _ => self.random.next() as f64 / u64::MAX as f64,
        };
        self.plain += &number.to_string();
        self.other += &match self.random.below(3) {
            0 => format!("{number:e}"),
            1 => format!("{number:e}").replace('e', "E+").replace("+-", "-"),
            _ => number.to_string(),
        };
    }

    /// Goes through the parts of a list or a record.
    fn parts(&mut self, count: usize, mut part: impl FnMut(&mut Self, usize)) {
        for at in 0..count {
            if at > 0 {
                self.sign(",");
            }
            part(self, at);
        }
    }

    fn field(&mut self, name: &str) {
        self.both(&format!("\"{name}\""));
        self.sign(":");
    }

    /// Something that no type has a field for
    fn unknown(&mut self) {
        let all = [
            "\"new\": \"\\u0915 \\\" \\\\\", ",
            "\"new\": [1, {\"a\": [], \"b\": {}}, null], ",
            "\"new\": -1.5e-3, ",
            "\"new\": true, ",
            "\"new\": false , ",
        ];
        if self.random.below(4) == 0 {
            self.other += self.random.one(&all);
        }
    }

    fn standing(&mut self) {
        match self.random.below(3) {
            0 => self.both(FINE),
            1 => {
                self.sign("{");
                self.field("at_risk");
                self.sign("[");
                self.int();
                self.sign(",");
                self.text();
                self.sign("]");
                self.sign("}");
            }
            _ => {
                self.sign("{");
                self.field("In");
                self.sign("[");
                self.mark(9);
                self.sign("]");
                self.sign("}");
            }
        }
    }

    fn mark(&mut self, deep: usize) {
        self.sign("{");
        self.unknown();
        self.field("id");
        self.text();
        self.sign(",");
        self.field("grade");
        self.num();
        self.sign(",");
        // Without it the default counts.
        if self.random.below(3) == 0 {
            self.plain += "\"count\":3,";
        } else {
            self.field("count");
            self.int();
            self.sign(",");
        }
        if self.random.below(3) == 0 {
            self.plain += &format!("\"{NOTE}\":\"none\",");
        } else {
            self.field(NOTE);
            match self.random.below(2) {
                0 => self.both("null"),
                _ => self.text(),
            }
            self.sign(",");
        }
        if self.random.below(3) == 0 {
            self.plain += "\"other\":null,";
        } else {
            self.field("other");
            self.text();
            self.sign(",");
        }
        self.unknown();
        self.field("days");
        self.sign("{");
        let days = ["monday", "Sunday"];
        let count = self.random.below(3);
        self.parts(count, |it, at| {
            it.field(days[at]);
            it.sign("[");
            let count = it.random.below(4);
            it.parts(count, |it, _| it.both("true"));
            it.sign("]");
        });
        self.sign("}");
        self.sign(",");
        self.field("rooms");
        self.sign("{");
        let count = self.random.below(3);
        self.parts(count, |it, at| {
            it.field(&(at * 7).to_string());
            it.text();
        });
        self.sign("}");
        self.sign(",");
        self.field("weekLength");
        self.int_within();
        self.sign(",");
        self.field("standing");
        if deep > 3 {
            self.both(FINE);
        } else {
            self.standing();
        }
        self.sign(",");
        self.field("inside");
        self.sign("[");
        let count = if deep > 2 { 0 } else { self.random.below(3) };
        self.parts(count, |it, _| it.mark(deep + 1));
        self.sign("]");
        self.sign("}");
    }

    /// A `duration` goes through a `num`, which holds each whole number up to here.
    fn int_within(&mut self) {
        let number = self.random.next() as i64 >> 11;
        self.both(&number.to_string());
    }
}

/// The text of `encode` for some marks, and another one that means the same.
fn made(seed: u64) -> (String, String) {
    let random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut writer = Writer {
        random,
        plain: String::new(),
        other: String::new(),
    };
    writer.sign("[");
    let count = writer.random.below(3);
    writer.parts(count, |it, _| it.mark(0));
    writer.sign("]");
    (writer.plain, writer.other)
}

#[test]
fn values_come_back_the_same() {
    let (plain, other): (Vec<String>, Vec<String>) = (1..=300).map(made).unzip();
    for texts in [&plain, &other] {
        for ((gave, want), text) in back(texts).iter().zip(&plain).zip(texts) {
            assert_eq!(gave, want, "from\n{text}");
        }
    }
}

/// The names that a type has, and the numbers of the rooms.
fn is_known(name: &[u8]) -> bool {
    let all = "id grade count other days rooms weekLength standing inside monday Sunday at_risk In";
    let mut all = all.split(' ').chain([NOTE]);
    all.any(|it| it.as_bytes() == name) || name.iter().all(u8::is_ascii_digit)
}

/// The rest after one value, when what is before it is right. What stands after a `\\` counts
/// only where a type has a place for it.
fn value(text: &[u8], known: bool) -> Option<&[u8]> {
    let text = text.trim_ascii_start();
    let (&first, rest) = text.split_first()?;
    match first {
        b'"' => string(rest, known),
        b'[' | b'{' => {
            let end = if first == b'[' { b']' } else { b'}' };
            let mut rest = rest.trim_ascii_start();
            if rest.first() == Some(&end) {
                return Some(&rest[1..]);
            }
            loop {
                let mut known = known;
                if first == b'{' {
                    let name = rest.trim_ascii_start().strip_prefix(b"\"")?;
                    rest = string(name, true)?;
                    known &= is_known(&name[..name.len() - rest.len() - 1]);
                    rest = rest.trim_ascii_start().strip_prefix(b":")?;
                }
                rest = value(rest, known)?.trim_ascii_start();
                match rest.split_first()? {
                    (b',', more) => rest = more,
                    (it, more) if *it == end => return Some(more),
                    _ => return None,
                }
            }
        }
        b't' => text.strip_prefix(b"true"),
        b'f' => text.strip_prefix(b"false"),
        b'n' => text.strip_prefix(b"null"),
        _ => {
            let digits = |text: &[u8]| text.iter().take_while(|it| it.is_ascii_digit()).count();
            let mut rest = text.strip_prefix(b"-").unwrap_or(text);
            let count = digits(rest);
            if count == 0 || count > 1 && rest[0] == b'0' {
                return None;
            }
            rest = &rest[count..];
            if let Some(more) = rest.strip_prefix(b".") {
                let count = Some(digits(more)).filter(|&it| it > 0)?;
                rest = &more[count..];
            }
            if let Some(more) = rest.strip_prefix(b"e").or(rest.strip_prefix(b"E")) {
                let signed = more.strip_prefix(b"-").or(more.strip_prefix(b"+"));
                let more = signed.unwrap_or(more);
                let count = Some(digits(more)).filter(|&it| it > 0)?;
                rest = &more[count..];
            }
            Some(rest)
        }
    }
}

fn string(mut text: &[u8], known: bool) -> Option<&[u8]> {
    loop {
        match text {
            [b'"', rest @ ..] => return Some(rest),
            [b'\\', _, rest @ ..] if !known => text = rest,
            [b'\\', b'u', a, b, c, d, rest @ ..] => {
                if ![a, b, c, d].iter().all(|it| it.is_ascii_hexdigit()) {
                    return None;
                }
                text = rest;
            }
            [
                b'\\',
                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't',
                rest @ ..,
            ] => {
                text = rest;
            }
            [b'\\', ..] | [] => return None,
            [_, rest @ ..] => text = rest,
        }
    }
}

/// A damaged text never stops the app. It's refused when it's no JSON any more, and otherwise what it gives can be read again.
#[test]
fn damaged_texts_are_refused() {
    let mut random = Random(0x1234_5678_9abc_def1);
    let mut texts = vec![];
    for seed in 1..=1500 {
        let (plain, other) = made(1000 + seed % 40);
        let mut text: Vec<char> = if seed % 2 == 0 { plain } else { other }.chars().collect();
        for _ in 0..1 + random.below(3) {
            // One that is empty already stays so.
            let at = random.below(text.len().max(1));
            match random.below(4) {
                _ if text.is_empty() => {}
                0 => drop(text.remove(at)),
                1 => {
                    let signs = "\"\\{}[]:,0-.eutn ";
                    let sign = signs.chars().nth(random.below(signs.len())).unwrap();
                    text.insert(at, sign);
                }
                2 => {
                    let other = random.below(text.len());
                    text.swap(at, other);
                }
                _ if random.below(4) == 0 => text.truncate(at + 1),
                _ => text.insert(at, text[at]),
            }
        }
        texts.push(text.into_iter().collect::<String>());
    }
    let (mut again, mut refused) = (vec![], 0);
    for (gave, text) in back(&texts).into_iter().zip(&texts) {
        let good = value(text.as_bytes(), true).is_some_and(|rest| rest.trim_ascii().is_empty());
        if let Some(why) = gave.strip_prefix('!') {
            refused += 1;
            assert!(!why.starts_with([' ', '.']) && why.len() > 5, "{why}");
        } else {
            assert!(good, "this is no JSON, but gave {gave}\n{text}");
            again.push(gave);
        }
    }
    // Both happen often enough to say something.
    assert!(refused > 500 && again.len() > 100, "{refused}");
    assert_eq!(back(&again), again);
}

/// Each line of `json.txt` has a text, ` => ` and what comes out.
#[test]
fn a_mistake_says_where_it_is() {
    let cases = include_str!("json.txt").lines().skip(1);
    let cases: Vec<(&str, &str)> = cases.map(|it| it.split_once(" => ").unwrap()).collect();
    let mark = "{\"id\":\"a\",\"grade\":1,\"days\":{},\"rooms\":{},\"weekLength\":0,\"standing\":FINE,\"inside\":[]}";
    let mark = mark.replace("FINE", FINE);
    let texts: Vec<String> = cases.iter().map(|it| it.0.replace("MARK", &mark)).collect();
    let gave = back(&texts);
    let mut wrong = String::new();
    for ((text, want), gave) in cases.iter().zip(&gave) {
        let gave = gave.trim_start_matches('!');
        if gave != *want {
            writeln!(wrong, "{text} => {gave}").unwrap();
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

#[test]
fn times_and_dates() {
    let text = r#"use json
type Exam { at: time, day: date, end: time? }
fn back(from: text) -> text {
  let it: Exam = json.decode(from) else err { return err.message }
  return json.encode(it)
}
fn exam(at: text, day: text) -> text { back("\{\"at\":{at},\"day\":{day}}") }
fn main() -> text {
  let day = "\"2026-12-24\""
  return [
    exam("\"2026-12-24T18:45:00Z\"", day),
    exam("\"2026-12-25 00:15:00.25+05:30\"", "\"2026\\u002d12-24\""),
    exam("1766600000000", day),
    exam("-1", day),
    exam("1.5", day),
    exam("true", day),
    exam("\"soon\"", day),
    exam("\"2026-12-24T18:45:00\"", day),
    exam("0", "\"2026-02-30\""),
    exam("0", "20260230"),
    exam("0", "\"2026-12-24T00:00:00Z\"")
  ].join("\n")
}
"#;
    let want = r#"{"at":"2026-12-24T18:45:00Z","day":"2026-12-24","end":null}
{"at":"2026-12-24T18:45:00.250Z","day":"2026-12-24","end":null}
{"at":"2025-12-24T18:13:20Z","day":"2026-12-24","end":null}
{"at":"1969-12-31T23:59:59.999Z","day":"2026-12-24","end":null}
at isn't a time such as `2026-12-24T18:45:00Z`
at isn't a time such as `2026-12-24T18:45:00Z`
at isn't a time such as `2026-12-24T18:45:00Z`
at needs a `Z` or an offset such as `+05:30` at its end
day isn't a date such as `2026-12-24`
day isn't a date such as `2026-12-24`
day isn't a date such as `2026-12-24`"#;
    assert_eq!(with(text, gave), want);
}

/// What is wrong in a private value isn't quoted.
#[test]
fn a_mistake_keeps_private_values_private() {
    let text = r#"use json
enum Kind { One }
type Login { user: text, password: private text, kinds: private [text: Kind] }
fn read(from: text) -> text {
  let it: Login = json.decode(from) else err { return err.message }
  return it.user
}
fn main() -> text {
  return [
    read("\{\"user\":\"a\",\"password\":\"b\",\"kinds\":\{\"c\":\"One\"}}"),
    read("\{\"user\":\"a\",\"password\":\"b\\q\",\"kinds\":\{}}"),
    read("\{\"user\":\"a\",\"password\":\"b\",\"kinds\":\{\"secret\":\"hidden\"}}"),
  ].join(", ")
}
"#;
    let want = "a, password can't be read, kinds can't be read";
    assert_eq!(with(text, gave), want);
}

/// `cargo test --release -p drip-compiler --test json -- --ignored --nocapture`
#[test]
#[ignore = "it measures"]
fn speed() {
    let app = include_str!("json_speed.drip");
    let time = |what: &str| {
        let text = format!("{app}\nfn main() -> text {{ {what} }}\n");
        with(&text, |built| {
            let mut times: Vec<f64> = (0..41)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(gave(built));
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            (times[20], gave(built))
        })
    };
    let (made, _) = time("told(made())");
    let (written, text) = time("json.encode(made())");
    println!("{} bytes", text.len());
    println!("encode      {:6.2} ms", written - made);
    let (_, want) = time("told(made())");
    for how in ["read", "by_hand", "by_character"] {
        let (all, gave) = time(&format!("told({how}(json.encode(made())))"));
        assert_eq!(gave, want, "{how}");
        println!("{how:12}{:6.2} ms", all - written);
    }
}

/// One that is read is the same as one that was made here.
#[test]
fn a_value_type_is_read_and_written() {
    let text = r#"
use json
value type Point { x: num, y: num = 0 }
value type Way { points: [Point], by_name: [text: Point] as "names" }
fn main() -> text {
  let from = "\{\"points\":[\{\"x\":1.5,\"y\":2},\{\"x\":3}],\"names\":\{\"a\":\{\"x\":1,\"y\":1}}}"
  let way: Way = json.decode(from) else err { return err.message }
  let same = Way { points: [Point { x: 1.5, y: 2 }, Point { x: 3 }], by_name: ["a": Point { x: 1, y: 1 }] }
  return "{way == same} {way == Way { ..same, points: [] }} {json.encode(way.points)}"
}
"#;
    assert_eq!(
        with(text, gave),
        r#"true false [{"x":1.5,"y":2},{"x":3,"y":0}]"#
    );
}

/// A rule is looked at like a missing field, and a default counts only where the text has nothing.
#[test]
fn a_record_that_breaks_a_rule_is_a_mistake() {
    let text = r#"
use json
let most = 4
type Trip {
  leave: int as "from"
  back: int = later()
  people: int = most
  note: text? = "none"
  why: text? = nil
  rule back > leave, "Come back after you leave"
  rule people <= most, "Too many"
}
type All { trips: [Trip] }
type Bare { n: int = 0, rule n != 1, "Not 1" }
fn later() -> int { most + 3 }
fn trips(from: text) -> text {
  let all: All = json.decode(from) else err { return "!{err.message}" }
  return json.encode(all)
}
fn bare(from: text) -> text {
  let all: [Bare] = json.decode(from) else err { return "!{err.message}" }
  return json.encode(all)
}
fn main() -> text {
  [
    trips("\{\"trips\":[\{\"from\":2},\{\"from\":2,\"back\":3,\"people\":1,\"note\":null,\"why\":\"x\"}]}")
    trips("\{\"trips\":[\{\"from\":2},\{\"from\":7}]}")
    trips("\{\"trips\":[\{\"from\":2,\"people\":5}]}")
    bare("[\{},\{\"n\":2}]")
    bare("[\{},\{\"n\":1}]")
  ].join("\n")
}
"#;
    let want = [
        r#"{"trips":[{"from":2,"back":7,"people":4,"note":"none","why":null},{"from":2,"back":3,"people":1,"note":null,"why":"x"}]}"#,
        "!trips[1] breaks a rule: Come back after you leave",
        "!trips[0] breaks a rule: Too many",
        r#"[{"n":0},{"n":2}]"#,
        "![1] breaks a rule: Not 1",
    ];
    assert_eq!(with(text, gave), want.join("\n"));
}

#[test]
fn deeply_nested_recursive_json_fails_cleanly_under_default_limits() {
    let text = r#"
use json
type Node { next: Node? }
fn read(from: text) -> text {
  let it: Node = json.decode(from) else err { return "!{err.message}" }
  return if it.next == nil { "ok" } else { "more" }
}
fn main() -> text {
  var deep = "\{\"next\":null}"
  for _ in 0..499 { deep = "\{\"next\":{deep}}" }
  return read(deep)
}
"#;
    let out = with(text, |built| {
        let start = &built.runs[0].start;
        match live::run(
            built.module.clone(),
            start,
            Limits {
                depth: 1_000,
                ..LIMITS
            },
            &mut MadeUp { left: 1 },
        ) {
            Outcome::Gave(values) => match values.as_slice() {
                [Value::Text(text)] => text.clone(),
                other => panic!("unexpected values: {other:?}"),
            },
            Outcome::Bug(failure) => panic!("hit VM bug instead of JSON error: {:?}", failure.bug),
            _ => panic!("it didn't come to its end"),
        }
    });
    assert!(out.contains("too deep"), "{out}");
}

#[test]
fn whole_number_floats_decode_as_ints() {
    let text = r#"
use json
type Boxed { n: int, d: duration = 0ms, at: time? = nil }
fn read(from: text) -> text {
  let it: Boxed = json.decode(from) else err { return "!{err.message}" }
  return json.encode(it)
}
fn of(n: text) -> text { read("\{\"n\":{n}}") }
fn main() -> text {
  [
    of("1.0")
    of("-42.00")
    of("0.0")
    of("-0.0")
    of("-0.00e+500")
    of("0e-500")
    of("1e2")
    of("1E3")
    of("1.5e1")
    of("1.25e2")
    of("1200e-2")
    of("1.000000000000000000000")
    of("0.0000000000000000000001e22")
    of("9223372036854775807.0")
    of("-9223372036854775808.0")
    of("9.223372036854775807e18")
    of("-9.223372036854775808e18")
    of("92233720368547758070e-1")
    of("-92233720368547758080e-1")
    of("1e18")
    read("\{\"n\":0,\"d\":1500.0,\"at\":1766600000000.0}")
    read("\{\"n\":0,\"d\":2e3,\"at\":1e12}")
    // Fractional values, overflow, and invalid syntax are rejected.
    of("1.5")
    of("0.1")
    of("1200e-3")
    of("1.000000000000000000001")
    of("9223372036854775807.5")
    of("1e-1000000")
    of("9223372036854775808.0")
    of("9.223372036854775808e18")
    of("-9.223372036854775809e18")
    of("1e19")
    of("1e999999999999")
    of("92233720368547758080e-1")
    of("1.")
    of(".0")
    of("01.0")
    of("1e")
    read("\{\"n\":0,\"d\":1.5}")
  ].join("\n")
}
"#;
    let want = [
        r#"{"n":1,"d":0,"at":null}"#,
        r#"{"n":-42,"d":0,"at":null}"#,
        r#"{"n":0,"d":0,"at":null}"#,
        r#"{"n":0,"d":0,"at":null}"#,
        r#"{"n":0,"d":0,"at":null}"#,
        r#"{"n":0,"d":0,"at":null}"#,
        r#"{"n":100,"d":0,"at":null}"#,
        r#"{"n":1000,"d":0,"at":null}"#,
        r#"{"n":15,"d":0,"at":null}"#,
        r#"{"n":125,"d":0,"at":null}"#,
        r#"{"n":12,"d":0,"at":null}"#,
        r#"{"n":1,"d":0,"at":null}"#,
        r#"{"n":1,"d":0,"at":null}"#,
        r#"{"n":9223372036854775807,"d":0,"at":null}"#,
        r#"{"n":-9223372036854775808,"d":0,"at":null}"#,
        r#"{"n":9223372036854775807,"d":0,"at":null}"#,
        r#"{"n":-9223372036854775808,"d":0,"at":null}"#,
        r#"{"n":9223372036854775807,"d":0,"at":null}"#,
        r#"{"n":-9223372036854775808,"d":0,"at":null}"#,
        r#"{"n":1000000000000000000,"d":0,"at":null}"#,
        r#"{"n":0,"d":1500,"at":"2025-12-24T18:13:20Z"}"#,
        r#"{"n":0,"d":2000,"at":"2001-09-09T01:46:40Z"}"#,
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n is too large",
        "!n is too large",
        "!n is too large",
        "!n is too large",
        "!n is too large",
        "!n is too large",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!n isn't a whole number",
        "!d isn't a whole number",
    ];
    assert_eq!(with(text, gave), want.join("\n"));
}
