use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let language_path = manifest_dir.join("../drip-compiler/src/language.drip");
    println!("cargo::rerun-if-changed={}", language_path.display());

    let source = fs::read_to_string(&language_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", language_path.display()));
    let parsed = drip_code::caps::parse_language_caps(&source);

    let mut out = String::from(
        "/// Sorted `(capability_name, shape_digest)` table generated from `language.drip`.\n",
    );
    out.push_str("pub const ENGINE_CAPS: &[(&str, u64)] = &[\n");
    for (name, digest) in &parsed.digests {
        writeln!(out, "    ({name:?}, 0x{digest:016x}_u64),").expect("write to String");
    }
    out.push_str("];\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("capabilities.rs"), out).expect("write capabilities.rs");
}
