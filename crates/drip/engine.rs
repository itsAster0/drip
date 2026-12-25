// What the engine that goes into an app contains. The build of `drip` and that of the library both have this file in them, so that each
// can say which engine it knows.

use std::path::{Path, PathBuf};

const PARTS: [&str; 8] = [
    "crates/drip-code/src",
    "crates/drip-vm/src",
    "crates/drip-engine/src",
    "crates/drip-android/src",
    "crates/drip-plugin/src",
    "android/engine",
    "android/plugin",
    "android/renderer",
];

/// The name of all that. It's the same for the same sources, wherever they are.
fn engine(root: &Path) -> String {
    let mut files = vec![];
    for part in PARTS {
        println!("cargo::rerun-if-changed={}", root.join(part).display());
        add(root, part.into(), &mut files);
    }
    files.sort();
    let mut all = String::new();
    for file in files {
        let bytes = std::fs::read(root.join(&file)).expect("it was just there");
        all += &format!("{} {}\n", file.display(), sha256(&bytes));
    }
    sha256(all.as_bytes()).to_string()
}

/// Neither tests are in the app nor what only `drip` uses: the window of a test, and what `drip look` asks. So a change there sends no app back
/// to the store.
const NOT_THERE: [&str; 3] = ["tests", "window", "look"];

fn add(root: &Path, path: PathBuf, files: &mut Vec<PathBuf>) {
    let name = path.file_stem().and_then(|it| it.to_str());
    if name.is_some_and(|name| NOT_THERE.contains(&name)) {
        return;
    }
    let full = root.join(&path);
    if !full.is_dir() {
        return files.push(path);
    }
    for entry in std::fs::read_dir(&full).expect("the parts of the engine are there") {
        let name = entry.expect("it can be read").file_name();
        add(root, path.join(name), files);
    }
}
