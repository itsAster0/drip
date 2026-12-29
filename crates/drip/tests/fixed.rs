//! What an app may want to have otherwise is a setting or an input in Drip, and no number in the Kotlin of a plugin.

use std::{fs, path::Path};

/// Those that still have some. Nothing new comes here.
const NOT_YET: &[&str] = &[
    "apps_android",
    "audio_android",
    "background_android",
    "battery_android",
    "camera",
    "clipboard_android",
    "counts_android",
    "downloads_android",
    "frames_android",
    "http_android",
    "links_android",
    "network_android",
    "notices_android",
    "pick_android",
    "place_android",
    "sensors_android",
    "share_android",
    "sockets_android",
    "sounds_android",
    "switches_android",
    "table_android",
    "unlock_android",
    "widgets_android",
];

/// The lines with a number that nobody can change. `// fixed: why` on the line or on the one above says why it has to be so, and
/// `// fixed values: why` at the top of a file that all of its numbers do, such as those of a code that a camera reads.
fn fixed(text: &str) -> Vec<(usize, String)> {
    if text.contains("// fixed values: ") {
        return vec![];
    }
    let mut found = vec![];
    let mut said = false;
    let mut remark = false;
    for (at, line) in text.lines().enumerate() {
        let explained = said || line.contains("// fixed: ");
        said = line.trim_start().starts_with("// fixed: ");
        remark |= line.trim_start().starts_with("/*");
        let code = without_texts(line);
        let code = code.split("//").next().unwrap();
        // What a server answers and which Android it is.
        let known = ["SDK_INT", "tatus", "responseCode"];
        let known = known.iter().any(|it| code.contains(it));
        // A round number changes a unit, but not here.
        let waits = ["elay", "sleep", "imeout", "await", "schedule"];
        let waits = waits.iter().any(|it| code.contains(it));
        let plain = |it: &f64| [0.0, 0.5, 1.0, 2.0].contains(it);
        let unit = |it: &f64| [1000.0, 1024.0, 1_000_000.0].contains(it);
        let is_fixed = |it: f64| !plain(&it) && (waits || !unit(&it));
        if !explained && !remark && !known && numbers(code).into_iter().any(is_fixed) {
            found.push((at + 1, line.trim().to_string()));
        }
        remark &= !line.contains("*/");
    }
    found
}

fn without_texts(line: &str) -> String {
    let mut out = String::new();
    let (mut inside, mut escaped) = (false, false);
    for it in line.chars() {
        match it {
            _ if escaped => escaped = false,
            '\\' if inside => escaped = true,
            '"' => inside = !inside,
            _ if !inside => out.push(it),
            _ => {}
        }
    }
    out
}

/// The numbers with ten digits. One with `0x` is a bit or a byte of some format.
fn numbers(code: &str) -> Vec<f64> {
    let word = |it: char| it.is_alphanumeric() || it == '_' || it == '.';
    let words = code.split(|it: char| !word(it));
    let number = |it: &str| {
        // In `0..10`, both ends count.
        let ends = it
            .split("..")
            .map(|it| it.trim_end_matches(['L', 'f', 'F']));
        let ends = ends.map(|it| it.replace('_', ""));
        ends.filter_map(|it| it.parse().ok()).collect::<Vec<f64>>()
    };
    words
        .filter(|it| it.starts_with(|it: char| it.is_ascii_digit()) || it.contains(".."))
        .flat_map(number)
        .collect()
}

#[test]
fn a_fixed_value_is_found() {
    let lines = |text| fixed(text).iter().map(|it| it.0).collect::<Vec<_>>();
    assert_eq!(lines("val a = 15_000\nval b = 1\nval c = items[0]"), [1]);
    assert_eq!(lines("if (a !in 1L..10L) b(\"at 30\", 0x7F) // 40"), [1]);
    assert_eq!(lines("val ms = seconds * 1000\nThread.sleep(1000)"), [2]);
    assert_eq!(
        lines("// fixed: a rule of the format\nval a = 125\nval b = 126"),
        [3]
    );
    assert_eq!(lines("val a = 125 // fixed: a rule of the format"), []);
    assert_eq!(
        lines("/** 20\n * 30 */\nif (Build.VERSION.SDK_INT >= 33) a()"),
        []
    );
    assert_eq!(lines("// fixed values: a table\nval a = 125"), []);
}

#[test]
fn plugins_have_no_fixed_values() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let mut wrong = vec![];
    let mut some = vec![];
    for plugin in fs::read_dir(folder).unwrap() {
        let plugin = plugin.unwrap();
        let name = plugin.file_name().into_string().unwrap();
        let Ok(files) = fs::read_dir(plugin.path().join("native")) else {
            continue;
        };
        let mut lines = vec![];
        for file in files.map(|it| it.unwrap().path()) {
            let at = file.file_name().unwrap().to_string_lossy().into_owned();
            // `tools/os` writes this one.
            if at == "Extended.kt" || !at.ends_with(".kt") {
                continue;
            }
            for (line, text) in fixed(&fs::read_to_string(&file).unwrap()) {
                lines.push(format!("{name}/native/{at}:{line}: {text}"));
            }
        }
        if !lines.is_empty() {
            some.push(name.clone());
        }
        if !NOT_YET.contains(&&*name) {
            wrong.extend(lines);
        }
    }
    let how = "Make each of these a setting or an input, or say why it's fixed";
    assert!(wrong.is_empty(), "{how}:\n{}", wrong.join("\n"));
    for name in NOT_YET {
        assert!(
            some.iter().any(|it| it == name),
            "{name} can leave the list"
        );
    }
}
