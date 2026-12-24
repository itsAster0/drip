//! Works out what the engine that goes into an app contains, so that `drip release` knows when it changed.

use drip_engine::release::sha256;

include!("engine.rs");

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    println!("cargo::rustc-env=DRIP_ENGINE={}", engine(&root));
}
