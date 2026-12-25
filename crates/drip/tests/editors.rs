//! What editors need besides `drip lsp`: the two grammars know every word of the language.

use std::path::Path;

fn read(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// The words in backticks.
fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

#[test]
fn the_grammars_know_every_word() {
    let spec = read("docs/spec.md");
    let part = spec.split("\n## Words\n").nth(1).unwrap();
    let (part, _) = part
        .split_once("A word is in the language only when")
        .unwrap();
    let is_word = |it: &&str| it.chars().all(|c| c.is_ascii_lowercase());
    let (reserved, table) = part.split_once(" more mean something").unwrap();
    let (reserved, more) = reserved.rsplit_once('\n').unwrap();
    let count = |it: &str| -> usize { it.split(' ').next().unwrap().parse().unwrap() };
    let rows = table.lines().filter(|it| it.starts_with("| ")).skip(1);
    let words: Vec<&str> = quoted(reserved)
        .chain(rows.flat_map(quoted))
        .filter(is_word)
        .collect();
    assert_eq!(
        words.len(),
        count(reserved.trim_start()) + count(more),
        "{words:?}"
    );
    for file in [
        "editors/vscode/syntaxes/drip.tmLanguage.json",
        "editors/tree-sitter-drip/grammar.js",
    ] {
        // Without the comments, where any word can be. In the other one `\\b` stands before a word.
        let text = read(file).replace("\\\\b", " ");
        let text: String = text
            .lines()
            .map(|it| it.split("// ").next().unwrap_or(it).to_string() + "\n")
            .collect();
        let known: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric()).collect();
        for word in &words {
            assert!(known.contains(word), "{file} doesn't know `{word}`");
        }
    }
}
