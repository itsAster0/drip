//! Puts the plugins in Rust of an app into the library: `DRIP_PLUGINS` is the file `rust/plugins.rs` of `drip native`. Without it there
//! are none.
//!
//! Next to them is the file `made`, which says what `drip` knew when it wrote them: a name for all native code of the app, and one for the
//! engine. The library keeps the first one, and isn't built when its own engine is another one.

#[path = "../drip-engine/src/release/sha256.rs"]
#[allow(dead_code)]
mod sha256;

use sha256::sha256;
use std::{env, fs};

include!("../drip/engine.rs");

fn main() {
    println!("cargo::rerun-if-env-changed=DRIP_PLUGINS");
    println!("cargo::rerun-if-changed=src/no_plugins.rs");
    let given = env::var("DRIP_PLUGINS").ok().filter(|it| !it.is_empty());
    let mut made = String::new();
    if let Some(file) = &given {
        let note = Path::new(file).with_file_name("../made");
        println!("cargo::rerun-if-changed={}", note.display());
        let text = read(&note);
        let (all, knew) = text.trim_end().split_once('\n').unwrap_or_default();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(
            knew == engine(&root),
            "the engine has changed since `drip` was built, which wrote {file}. Build `drip` again, and run `drip native` once more"
        );
        made = all.into();
    }
    println!("cargo::rustc-env=DRIP_MADE={made}");
    let file = given.unwrap_or("src/no_plugins.rs".into());
    println!("cargo::rerun-if-changed={file}");
    let text = read(Path::new(&file));
    let folder = env::var("OUT_DIR").expect("cargo says it");
    fs::write(Path::new(&folder).join("plugins.rs"), text).expect("the folder is there");
}

fn read(file: &Path) -> String {
    fs::read_to_string(file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}
