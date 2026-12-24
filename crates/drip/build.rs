//! Works out what the engine that goes into an app contains, so that `drip release` knows when it changed.

use drip_engine::release::sha256;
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

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    for part in PARTS {
        println!("cargo::rerun-if-changed={}", root.join(part).display());
        add(&root, part.into(), &mut files);
    }
    files.sort();
    let mut all = String::new();
    for file in files {
        let bytes = std::fs::read(root.join(&file)).expect("it was just there");
        all += &format!("{} {}\n", file.display(), sha256(&bytes));
    }
    println!("cargo::rustc-env=DRIP_ENGINE={}", sha256(all.as_bytes()));
}

/// Tests aren't in the app.
fn add(root: &Path, path: PathBuf, files: &mut Vec<PathBuf>) {
    if path.file_stem().is_some_and(|name| name == "tests") {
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
