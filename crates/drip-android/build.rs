//! Puts the plugins in Rust of an app into the library: `DRIP_PLUGINS` is the file `rust/plugins.rs` of `drip native`. Without it there
//! are none.

use std::path::Path;
use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-env-changed=DRIP_PLUGINS");
    println!("cargo::rerun-if-changed=src/no_plugins.rs");
    let given = env::var("DRIP_PLUGINS").ok().filter(|it| !it.is_empty());
    let file = given.unwrap_or("src/no_plugins.rs".into());
    println!("cargo::rerun-if-changed={file}");
    let text = fs::read_to_string(&file).unwrap_or_else(|error| panic!("{file}: {error}"));
    let folder = env::var("OUT_DIR").expect("cargo says it");
    fs::write(Path::new(&folder).join("plugins.rs"), text).expect("the folder is there");
}
