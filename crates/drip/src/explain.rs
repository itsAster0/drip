//! `drip explain`: what each code means, with a wrong example and the right one.

/// `=== code title`, why, and then the two examples, where `>>> name` starts another file, and `>>> hi texts`
/// the one of a translator.
const CODES: &str = include_str!("codes.txt");

/// What there is to say about a code, or which codes there are.
pub fn explain(code: &str) -> Result<String, String> {
    let entries = || CODES.split("=== ").skip(1);
    let wanted = code.to_uppercase();
    let Some(entry) = entries().find(|entry| entry.split(' ').next() == Some(&wanted)) else {
        let titles: String = entries()
            .filter_map(|entry| Some(format!("  {}\n", entry.lines().next()?)))
            .collect();
        return Err(format!("There is no code `{code}`. These exist:\n{titles}"));
    };
    let mut out = String::new();
    for (at, line) in entry.lines().enumerate() {
        if let Some(name) = line.strip_prefix(">>> ") {
            let file = match name.split_once(' ') {
                Some((name, "texts")) => format!("texts/{name}.txt"),
                Some((name, _)) => format!("plugins/{name}.drip"),
                None => format!("{name}.drip"),
            };
            out += &format!("\n  // {file}\n");
        } else if let Some(which) = line.strip_prefix("--- ") {
            out += if which == "wrong" {
                "\nWrong:\n"
            } else {
                "\nRight:\n"
            };
        } else if out.contains("\nWrong:") {
            out += &format!("  {line}\n");
        } else {
            out += line;
            out += if at == 0 { "\n\n" } else { "\n" };
        }
    }
    Ok(out)
}
