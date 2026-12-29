//! The pages of `drip guide`: they are printed, short and formatted, and what they say about habits is right. The types and names in their
//! blocks are checked by `documents.rs` of the compiler.

use drip_compiler::{Error, Source, check, format};
use std::process::Command;

const TOPICS: [&str; 25] = [
    "habits",
    "types",
    "errors",
    "sources",
    "connections",
    "sockets",
    "uploads",
    "state",
    "workers",
    "slow",
    "screens",
    "looks",
    "plugins",
    "phone",
    "camera",
    "sound",
    "extend",
    "settings",
    "tests",
    "sim",
    "release",
    "switches",
    "channels",
    "counts",
    "web",
];

fn drip(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(args)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        out.status.code().unwrap(),
        text(out.stdout),
        text(out.stderr),
    )
}

fn page(name: &str) -> String {
    let path = format!("{}/../../docs/guide/{name}.md", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

/// The blocks of Drip in a page, each with the number of its first line. A block in another language has its name.
fn blocks(page: &str) -> Vec<(usize, String)> {
    let mut blocks = vec![];
    let mut open: Option<(usize, String)> = None;
    let mut other = false;
    for (at, line) in page.lines().enumerate() {
        if line.starts_with("```") {
            match open.take() {
                Some(_) if other => {}
                Some(block) => blocks.push(block),
                None => {
                    other = line != "```";
                    open = Some((at + 2, String::new()));
                }
            }
        } else if let Some((_, code)) = &mut open {
            code.push_str(line);
            code.push('\n');
        }
    }
    assert!(open.is_none(), "a block has no end");
    blocks
}

/// The code between backticks in a line of text.
fn inline(line: &str) -> Vec<&str> {
    let parts: Vec<&str> = line.split('`').collect();
    assert!(parts.len() % 2 == 1, "a backtick has no partner: {line}");
    parts.into_iter().skip(1).step_by(2).collect()
}

/// A line of code as it would be in a function.
fn in_function(code: &str) -> String {
    format!("fn example() {{\n  {code}\n}}\n")
}

/// Formats a line that can be at the top of a file or in a function.
fn format_line(code: &str) -> Result<String, Vec<Error>> {
    let top = format!("{code}\n");
    match format(&top) {
        Ok(formatted) => Ok(formatted),
        Err(_) => format(&in_function(code)),
    }
}

/// The pairs in the table under a heading of habits.md.
fn pairs(heading: &str) -> Vec<(String, String)> {
    let page = page("habits");
    let (_, rest) = page.split_once(&format!("## {heading}\n")).unwrap();
    let part = rest.split("\n## ").next().unwrap();
    let rows: Vec<_> = part
        .lines()
        .filter(|line| line.starts_with("| `"))
        .map(|line| {
            let cells: Vec<&str> = line.split(" | ").collect();
            let code = |cell: &str| {
                let all = inline(cell);
                assert_eq!(all.len(), 1, "one piece of code in a cell: {line}");
                all[0].to_string()
            };
            (code(cells[0]), code(cells[1]))
        })
        .collect();
    let least = if heading == QUIET { 4 } else { 15 };
    assert!(rows.len() >= least, "only {} pairs", rows.len());
    rows
}

#[test]
fn every_page_is_printed() {
    let (code, text, _) = drip(&["guide"]);
    assert_eq!(code, 0);
    let (start, list) = text.split_at(page("guide").len());
    assert_eq!(start, page("guide"));
    for topic in TOPICS {
        assert!(list.contains(&format!("drip guide {topic} ")), "{topic}");
        assert_eq!(drip(&["guide", topic]), (0, page(topic), String::new()));
    }
    let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/guide"));
    assert_eq!(files.unwrap().count(), TOPICS.len() + 1);
}

#[test]
fn an_unknown_topic_names_the_closest() {
    for (wrong, right) in [
        ("source", "sources"),
        ("Error", "errors"),
        ("lokos", "looks"),
        ("plugin", "plugins"),
    ] {
        let (code, out, text) = drip(&["guide", wrong]);
        assert_eq!((code, out.as_str()), (2, ""));
        let first = format!("There is no topic `{wrong}`. The closest is `drip guide {right}`\n");
        assert!(text.starts_with(&first), "{text}");
        assert!(text.contains("drip guide habits "), "{text}");
    }
    assert_eq!(drip(&["guide", "types", "errors"]).0, 2);
}

#[test]
fn a_word_shows_where_the_guide_has_it() {
    let (code, text, _) = drip(&["guide", "rename"]);
    assert_eq!(code, 0);
    assert!(
        text.starts_with("The guide has `rename` here:\n\ndrip guide "),
        "{text}"
    );
    assert!(
        text.contains("\ndrip guide state\n  - To rename one "),
        "{text}"
    );
    // A point that goes on in a second line is whole, and a list has an end.
    let (_, text, _) = drip(&["guide", "saved"]);
    assert!(text.lines().count() < 30, "{text}");
    let (code, _, text) = drip(&["guide", "xylophone"]);
    assert_eq!(code, 2);
    assert!(
        text.starts_with("There is no topic `xylophone`. "),
        "{text}"
    );
}

#[test]
fn pages_are_short() {
    // With the list of topics.
    let lines = drip(&["guide"]).1.lines().count();
    assert!(lines <= 200, "the guide has {lines} lines");
    assert!(page("habits").lines().count() <= 100);
    for topic in &TOPICS[1..] {
        let lines = page(topic).lines().count();
        assert!(lines <= 80, "{topic} has {lines} lines");
    }
}

#[test]
fn blocks_are_formatted_files() {
    for name in TOPICS.iter().chain(&["guide"]) {
        for (line, code) in blocks(&page(name)) {
            let file = format!("{name}.md, block at {line}");
            match format(&code) {
                Ok(formatted) => assert_eq!(formatted, code, "{file}"),
                Err(errors) => panic!("{}", errors[0].show(&file, &code)),
            }
        }
    }
}

/// Code between backticks is a line of code, a type or a case. Single words such as `else` are left out.
#[test]
fn code_inside_the_text_can_be_read() {
    let mut seen = 0;
    for name in TOPICS[1..].iter().chain(&["guide"]) {
        let page = page(name);
        // Every second part is a block.
        for line in page.split("```").step_by(2).flat_map(str::lines) {
            for code in inline(line) {
                let sign = code.starts_with('\\') || !code.contains(['(', '[', '{']);
                if sign {
                    continue;
                }
                seen += 1;
                let good = format_line(code).is_ok()
                    || format(&format!("fn example() -> {code} {{ }}")).is_ok()
                    || format(&in_function(&format!("match a {{ {code} => 1 }}"))).is_ok();
                assert!(good, "{name}.md: `{code}`");
            }
        }
    }
    assert!(seen >= 80, "only {seen} pieces");
}

const UNREADABLE: &str = "Wrong in how it's written";
const WRONG: &str = "Reads fine, but is wrong";
const QUIET: &str = "Builds, but does something else";

#[test]
fn right_habits_are_formatted() {
    for heading in [UNREADABLE, WRONG, QUIET] {
        for (_, right) in pairs(heading) {
            let formatted =
                format_line(&right).unwrap_or_else(|errors| panic!("{right}: {errors:?}"));
            let same = [format!("{right}\n"), in_function(&right)].contains(&formatted);
            assert!(same, "{right} becomes {formatted}");
        }
    }
}

#[test]
fn wrong_habits_are_wrong_as_the_page_says() {
    for (wrong, _) in pairs(UNREADABLE) {
        assert!(format_line(&wrong).is_err(), "{wrong} can be read");
    }
    for (wrong, _) in pairs(WRONG).into_iter().chain(pairs(QUIET)) {
        assert!(format_line(&wrong).is_ok(), "{wrong} can't be read");
    }
}

/// Stand-ins for the plugins of the examples, and for a file of the app that knows about buses.
const OTHERS: [(&str, &str, bool); 7] = [
    (
        "stops",
        "pub type Item { key id: int, name: text }\n\
         pub state item = Item { id: 1, name: \"\" }\n\
         pub fn rename(item: Item, name: text) { item.name = name }\n",
        false,
    ),
    (
        "http",
        include_str!("../../drip-compiler/tests/plugins/http.drip"),
        true,
    ),
    (
        "alerts",
        include_str!("../../drip-compiler/tests/plugins/alerts.drip"),
        true,
    ),
    (
        "push",
        include_str!("../../drip-compiler/tests/plugins/push.drip"),
        true,
    ),
    (
        "camera",
        include_str!("../../drip-compiler/tests/plugins/camera.drip"),
        true,
    ),
    (
        "background",
        include_str!("../../drip-compiler/tests/plugins/background.drip"),
        true,
    ),
    (
        "bus",
        include_str!("../../drip-compiler/tests/plugins/bus.drip"),
        false,
    ),
];

/// Everything that is wrong in a file with these plugins.
fn mistakes(file: &str, code: &str) -> String {
    let mut sources = vec![Source {
        name: file,
        text: code,
        plugin: false,
    }];
    for (name, text, plugin) in OTHERS {
        sources.push(Source { name, text, plugin });
    }
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let errors = check(&sources).errors;
    errors
        .iter()
        .map(|error| error.show_in(&files) + "\n")
        .collect()
}

/// A line of code in each place where it could stand, with the names that the page uses.
fn in_places(code: &str) -> [String; 3] {
    let before = "\
use stops
use bus
type Item { key id: int, name: text = \"\" }
state items: [Item] = []
state a = 1
state b = 1
state note: text? = nil
screen Home() { text(\"Home\") }
fn load() -> [Item]! { fail(\"Not yet\") }
fn sync() { wait(1s) }
";
    let inputs = "item: stops.Item, x: Item, name: text, n: int, i: int";
    [
        format!("{before}{code}\n"),
        format!("{before}view Example({inputs}) {{\n  {code}\n}}\n"),
        format!(
            "{before}fn example({inputs}) -> nil! {{\n  \
             bus.fetch_stops() else err {{\n    {code}\n    return\n  }}\n}}\n"
        ),
    ]
}

#[test]
fn check_finds_what_the_page_says() {
    let mut shown = String::new();
    let places = |code: &str| in_places(code).map(|code| mistakes("page", &code));
    for (wrong, right) in pairs(WRONG).into_iter().chain(pairs(QUIET)) {
        // The list that the last lines are about.
        let copy = |code: &str| match code.starts_with("copy") {
            true => format!("var copy = items\n{code}"),
            false => code.to_string(),
        };
        let right = places(&copy(&right));
        if right.iter().all(|says| !says.is_empty()) {
            shown += &format!("this is right:\n{}\n", right.concat());
        }
        let quiet = pairs(QUIET).iter().any(|(it, _)| *it == wrong);
        let says = places(&copy(&wrong));
        if quiet != says.iter().any(String::is_empty) {
            shown += &format!("{wrong} is in the wrong table:\n{}\n", says.concat());
        }
        // Not only refused because it can't be read there.
        if !quiet && says.iter().all(|says| says.contains(": E001: ")) {
            shown += &format!("{wrong} can't be read:\n{}\n", says.concat());
        }
    }
    assert!(shown.is_empty(), "{shown}");
}
