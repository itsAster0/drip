//! Works out what the engine that goes into an app contains, so that `drip release` knows when it changed. Also puts into the program which
//! commit it was built from, the template of `drip new`, and every shipped plugin from `plugins/`, so everything works without the network.

use drip_engine::release::sha256;
use std::process::Command;

include!("engine.rs");

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    println!("cargo::rustc-env=DRIP_ENGINE={}", engine(&root));
    version(&root);
    template(&root);
    plugins(&root);
}

/// Nothing here fails without git: whoever has only the files gets a program that says so.
fn version(root: &Path) {
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        let out = command.arg("-C").arg(root).args(args).output().ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        out.status.success().then(|| text.trim().to_string())
    };
    // This file gets a line with each commit and each checkout.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo::rerun-if-changed={}", root.join(log).display());
    }
    // A copy without its history can lie in the repository of something else, whose commit says nothing about Drip.
    let is_own = git(&["rev-parse", "--show-prefix"]).is_some_and(|it| it.is_empty());
    let own = |args| git(args).filter(|_| is_own);
    let commit = own(&["rev-parse", "HEAD"]).unwrap_or_default();
    let date = own(&["log", "-1", "--format=%cs"]).unwrap_or_default();
    let number = env!("CARGO_PKG_VERSION");
    let version = match commit.is_empty() {
        true => format!("{number} (built without git, so its commit isn't known)"),
        false => format!("{number} ({commit}, {date})"),
    };
    println!("cargo::rustc-env=DRIP_COMMIT={commit}");
    println!("cargo::rustc-env=DRIP_DATE={date}");
    println!("cargo::rustc-env=DRIP_VERSION={version}");
}

/// Writes the template files of a new app (without plugins, which come from [`plugins`]).
fn template(root: &Path) {
    let own = root.join("crates/drip/template");
    let mut files = vec![];
    add_files(&own, Path::new(""), &mut files);
    write_table("template.rs", files);
}

/// Writes every shipped plugin file under `plugins/`, with paths relative to `plugins/`.
fn plugins(root: &Path) {
    let own = root.join("plugins");
    let mut files = vec![];
    add_files(&own, Path::new(""), &mut files);
    write_table("plugins.rs", files);
}

fn write_table(name: &str, mut files: Vec<(PathBuf, PathBuf)>) {
    files.sort();
    let files = files.iter().map(|(to, from)| {
        let rel = to
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        format!("    ({rel:?}, include_bytes!({from:?})),\n")
    });
    let text = format!("&[\n{}]\n", files.collect::<String>());
    let out = std::env::var("OUT_DIR").expect("cargo says where");
    std::fs::write(Path::new(&out).join(name), text).expect("it can be written");
}

/// What somebody who tries the template in its own folder leaves there.
const LEFT: [&str; 5] = [".DS_Store", ".drip", ".keys", "app.apk", "out"];

fn add_files(from: &Path, to: &Path, files: &mut Vec<(PathBuf, PathBuf)>) {
    println!("cargo::rerun-if-changed={}", from.display());
    if !from.is_dir() {
        let from = from.canonicalize().expect("it was just there");
        return files.push((to.into(), from));
    }
    for entry in std::fs::read_dir(from).expect("the folder can be read") {
        let name = entry.expect("it can be read").file_name();
        if !LEFT.iter().any(|it| name == *it) {
            add_files(&from.join(&name), &to.join(&name), files);
        }
    }
}
