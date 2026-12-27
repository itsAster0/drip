//! Works out what the engine that goes into an app contains, so that `drip release` knows when it changed. Also puts into the program which
//! commit it was built from, and the template of `drip new`, so that an app begins without the network.

use drip_engine::release::sha256;
use std::process::Command;

include!("engine.rs");

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    println!("cargo::rustc-env=DRIP_ENGINE={}", engine(&root));
    version(&root);
    template(&root);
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

/// The plugins that a new app gets, from where they are kept anyway.
const PLUGINS: [&str; 5] = [
    "plugins/json.drip",
    "samples/phone/plugins/http.drip",
    "samples/phone/plugins/http_android",
    "samples/phone/plugins/lines.drip",
    "samples/phone/plugins/pictures.drip",
];

/// Writes a list of all files of a new app, each with its place there and its bytes.
fn template(root: &Path) {
    let own = root.join("crates/drip/template");
    let mut files = vec![];
    add_files(&own, Path::new(""), &mut files);
    for plugin in PLUGINS {
        let from = root.join(plugin);
        let to = Path::new("plugins").join(from.file_name().expect("each has a name"));
        add_files(&from, &to, &mut files);
    }
    files.sort();
    let files = files.iter().map(|(to, from)| {
        // Quoted as Rust reads it.
        format!(
            "    ({:?}, include_bytes!({:?})),\n",
            to.display().to_string(),
            from
        )
    });
    let text = format!("&[\n{}]\n", files.collect::<String>());
    let out = std::env::var("OUT_DIR").expect("cargo says where");
    std::fs::write(Path::new(&out).join("template.rs"), text).expect("it can be written");
}

/// What somebody who tries the template in its own folder leaves there.
const LEFT: [&str; 5] = [".DS_Store", ".drip", ".keys", "app.apk", "out"];

fn add_files(from: &Path, to: &Path, files: &mut Vec<(PathBuf, PathBuf)>) {
    println!("cargo::rerun-if-changed={}", from.display());
    if !from.is_dir() {
        let from = from.canonicalize().expect("it was just there");
        return files.push((to.into(), from));
    }
    for entry in std::fs::read_dir(from).expect("the template can be read") {
        let name = entry.expect("it can be read").file_name();
        if !LEFT.iter().any(|it| name == *it) {
            add_files(&from.join(&name), &to.join(&name), files);
        }
    }
}
