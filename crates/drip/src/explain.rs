//! `drip explain`: what each code means, with a wrong example and the right one.

/// `=== code title`, why, and then the two examples, where `>>> name` starts another file, and `>>> hi texts`
/// the one of a translator.
const CODES: &str = include_str!("codes.txt");

fn entries() -> impl Iterator<Item = &'static str> {
    CODES.split("=== ").skip(1)
}

/// Each code with its title, such as `E046 Outside a loop`.
pub fn titles() -> impl Iterator<Item = &'static str> {
    entries().filter_map(|it| it.lines().next())
}

/// What there is to say about a code, or which codes there are.
pub fn explain(code: &str) -> Result<String, String> {
    if let Some((plugin, number)) = code.split_once('/') {
        let what = if number == "0" {
            format!(
                "The plugin `{plugin}` looks at how its things are used, but the function that does it has a bug or never ends. Your code can be
right. Tell the author of the plugin."
            )
        } else {
            format!(
                "The plugin `{plugin}` warns about how one of its own things is used, and its message says why. The app builds all the same.
`drip docs {plugin}` shows what the plugin has, and `drip fix` makes the change when the plugin knows it."
            )
        };
        return Ok(format!(
            "{code} A warning of the plugin `{plugin}`\n\n{what}\n\nThis turns it off for the whole app, in `app.drip`:\n\n  ignore {code}\n"
        ));
    }
    let wanted = code.to_uppercase();
    let Some(entry) = entries().find(|entry| entry.split(' ').next() == Some(&wanted)) else {
        let titles: String = titles().map(|it| format!("  {it}\n")).collect();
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
