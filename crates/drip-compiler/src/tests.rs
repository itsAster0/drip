//! Random changes to the code in the documents, and random source.

use crate::format::{WIDTH, write};
use crate::read::read;
use crate::words::{Kind, split};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }
}

/// The examples and every block in the spec that has no mistake.
fn samples() -> Vec<String> {
    let spec = include_str!("../../../docs/spec.md");
    let mut samples: Vec<String> = spec
        .split("```")
        .skip(1)
        .step_by(2)
        .map(String::from)
        .collect();
    samples.push(include_str!("../../../docs/examples/attendance.drip").into());
    samples.push(include_str!("../../../docs/examples/signin.drip").into());
    samples.push(include_str!("tests.drip").into());
    let count = samples.len();
    samples.retain(|source| read(source, true).1.is_empty());
    assert_eq!(samples.len(), count - 1);
    samples
}

fn formatted(source: &str) -> String {
    let (_, errors, layout) = read(source, true);
    let shown: String = errors.iter().map(|error| error.show("a", source)).collect();
    assert_eq!(shown, "", "in:\n{source}");
    write(source, layout)
}

/// The tree without its places.
fn tree(source: &str) -> String {
    let all = format!("{:?}", read(source, true).0);
    let mut out = String::new();
    let mut parts = all.split("span: ");
    out += parts.next().unwrap_or("");
    for part in parts {
        out += part.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    }
    out
}

fn comments(source: &str) -> Vec<String> {
    split(source)
        .comments
        .iter()
        .map(|c| source[c.start..c.end].to_string())
        .collect()
}

fn check(source: &str) -> String {
    let once = formatted(source);
    let twice = formatted(&once);
    assert_eq!(
        once, twice,
        "a second time changes it. The source:\n{source}"
    );
    assert_eq!(
        tree(source),
        tree(&once),
        "another tree for:\n{source}\nand:\n{once}"
    );
    assert_eq!(comments(source), comments(&once), "comments of:\n{source}");
    assert!(!once.contains("\n\n\n") && !once.starts_with('\n') && !once.ends_with("\n\n"));
    assert!(
        once.lines().all(|line| line.trim_end() == line),
        "spaces at the end of a line:\n{once}"
    );
    once
}

/// Longer names, other spaces, more line breaks and more comments, all where they change nothing.
fn changed(source: &str, random: &mut Random) -> String {
    let split = split(source);
    let (mut out, mut last, mut text) = (String::new(), 0, 0);
    let longer = random.below(4);
    for (at, word) in split.words.iter().enumerate() {
        let gap = &source[last..word.start];
        let before = if at > 0 {
            split.words[at - 1].kind
        } else {
            Kind::End
        };
        let goes_on = matches!(
            before,
            Kind::Comma
                | Kind::ParenOpen
                | Kind::BracketOpen
                | Kind::BraceOpen
                | Kind::And
                | Kind::Or
                | Kind::Plus
                | Kind::Star
                | Kind::OrElse
                | Kind::Equal
                | Kind::Set
                | Kind::FatArrow
                | Kind::Arrow
        );
        if text == 0 && goes_on && random.one_in(12) {
            out += if random.one_in(3) { "  // why\n" } else { "\n" };
            out += if random.one_in(3) {
                "\n\n // more\n"
            } else {
                ""
            };
        }
        out += gap;
        if text == 0 && word.line && random.one_in(12) {
            out += "\n\n\n/// about it\n";
        }
        if text == 0 && gap == " " && random.one_in(8) && at > 0 {
            out += " ";
        }
        out += &source[word.start..word.end];
        match word.kind {
            Kind::Quote => text += 1,
            Kind::QuoteEnd => text -= 1,
            Kind::Name if longer > 0 && random.one_in(6 / longer) => {
                let name = &source[word.start..word.end];
                let fixed = [
                    "use", "pub", "single", "type", "enum", "key", "private", "new", "state",
                    "saved", "source", "fresh", "keep", "scope", "on", "undo", "screen", "view",
                    "look", "theme", "behavior", "effect", "needs", "has", "word", "test",
                    "together", "answer", "with", "from", "_",
                ];
                if !fixed.contains(&name) {
                    out += &"_longer".repeat(random.below(3));
                }
            }
            _ => {}
        }
        last = word.end;
    }
    out + &source[last..]
}

#[test]
fn formatting_changes_only_the_looks() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let samples = samples();
    let mut read_well = 0;
    let rounds = 300;
    for round in 0..rounds {
        for source in &samples {
            let source = if round == 0 {
                source.clone()
            } else {
                changed(source, &mut random)
            };
            // A comment or a longer name can break a rule, such as the look-ahead for two spaces.
            if !read(&source, true).1.is_empty() {
                continue;
            }
            read_well += 1;
            for line in check(&source).lines() {
                let code = line.split("//").next().unwrap_or("").trim_end();
                assert!(
                    code.chars().count() <= WIDTH || code.contains('"'),
                    "too wide:\n{line}\nfrom:\n{source}"
                );
            }
        }
    }
    let all = rounds * samples.len();
    assert!(
        read_well * 10 > all * 9,
        "only {read_well} of {all} could be read"
    );
}

#[test]
fn damaged_source_is_only_refused() {
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let samples = samples();
    let pieces = [
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "\"",
        "\n",
        " ",
        "  ",
        "=>",
        "else",
        "if ",
        "fn ",
        "//",
        "'",
        ";",
        ".",
        "..",
        "!",
        "?",
        ",",
        ":",
        "=",
        "match ",
        "\\",
        "é",
        "💡",
        "\u{0}",
        "\r",
        "\t",
        "9",
        "view A() {",
        "state ",
        "for ",
        "<",
        ">",
        "-",
        "/*",
        "#",
    ];
    for _ in 0..150 {
        for source in &samples {
            let mut chars: Vec<char> = source.chars().collect();
            for _ in 0..=random.below(6) {
                let at = random.below(chars.len());
                let to = (at + random.below(12)).min(chars.len());
                match random.below(3) {
                    0 => drop(chars.drain(at..to)),
                    1 => drop(chars.splice(at..at, pieces[random.below(pieces.len())].chars())),
                    _ => {
                        let copy: Vec<char> = chars[at..to].to_vec();
                        let place = random.below(chars.len());
                        drop(chars.splice(place..place, copy));
                    }
                }
                if chars.is_empty() {
                    chars.push(' ');
                }
            }
            read_anything(&chars.into_iter().collect::<String>());
        }
    }
    for _ in 0..20_000 {
        let source: String = (0..random.below(40))
            .map(|_| pieces[random.below(pieces.len())])
            .collect();
        read_anything(&source);
    }
}

/// Reads source that is most likely wrong. When it isn't, it can be formatted like any other.
fn read_anything(source: &str) {
    let (_, errors, _) = read(source, true);
    let mut last = 0;
    for error in &errors {
        assert!(error.show("a", source).contains(&error.message));
        let (line, _) = error.place(source);
        assert!(line > last, "two errors on line {line} of:\n{source}");
        last = line;
    }
    let (_, file_errors, layout) = read(source, false);
    if file_errors.is_empty() {
        write(source, layout);
    }
    if errors.is_empty() {
        check(source);
    }
}

#[test]
fn deep_source_does_not_use_up_the_stack() {
    // Without improvements by the compiler a level takes the most room. A release needs less than half of this.
    let small = std::thread::Builder::new().stack_size(2 * 1024 * 1024);
    let run = small.spawn(|| {
        let many = 100_000;
        for (open, middle, close) in [
            ("(", "1", ")"),
            ("[", "1", "]"),
            ("f(", "1", ")"),
            ("f {", "x", "}"),
            ("if a {", "x", "}"),
            ("if ", "x", " { }"),
            ("match a { .B => ", "x", "}"),
            ("a => ", "x", ""),
            ("-", "1", ""),
            ("!", "a", ""),
            ("a + ", "1", ""),
            ("a ?? b || c && ", "1", ""),
            ("a.", "b", ""),
            ("\"{", "1", "}\""),
            ("Item { a: ", "1", " }"),
            ("while a { ", "x", " }"),
        ] {
            for many in [20, 31, 63, 64, many] {
                for close in [close, ""] {
                    let source = format!(
                        "fn f() {{\n  let x = {}{middle}{}\n}}\n",
                        open.repeat(many),
                        close.repeat(many)
                    );
                    read_anything(&source);
                }
            }
        }
        for (open, middle, close) in [
            ("[", "int", "]"),
            ("(", "int", ")"),
            ("private ", "int", ""),
            ("() -> ", "int", ""),
        ] {
            for many in [20, 63, many] {
                read_anything(&format!(
                    "fn f(x: {}{middle}{}) {{ }}\n",
                    open.repeat(many),
                    close.repeat(many)
                ));
            }
        }
        read_anything(&format!(
            "look a {}{}",
            "{ b ".repeat(many),
            "}".repeat(many)
        ));
        read_anything(&format!("fn f() {{ {} }}", "{".repeat(many)));
        read_anything(&"scope A() {".repeat(many));
        read_anything(&"}".repeat(many));
        // Many things beside each other aren't deep.
        let long = format!(
            "fn f() {{\n{}}}\n",
            "  if a { b } else if c { d }\n".repeat(many / 10)
        );
        assert!(read(&long, false).1.is_empty());
        let chain = format!(
            "fn f() {{\n  if a {{ b }}{}\n}}\n",
            " else if a { b }".repeat(many / 10)
        );
        assert!(read(&chain, false).1.is_empty());
    });
    run.unwrap().join().unwrap();
}
