//! Build-time vendoring for the `vendored-tools` feature.
//!
//! When the feature is enabled, each of `ATTOC`, `ORESFMT` and `NODE`
//! that names an existing file is copied into `OUT_DIR` so the crate
//! can embed it with `include_bytes!` and extract it at runtime. When
//! a variable is unset or names a missing file, an empty placeholder
//! is written instead: the build still succeeds and the runtime falls
//! back to env/PATH resolution. No network access is performed; there
//! are no published release artifacts for these tools to fetch.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn vendor(name: &str, env_var: &str, out_dir: &Path) {
    let dest = out_dir.join(name);
    let embedded = match env::var_os(env_var) {
        Some(value) => {
            let source = PathBuf::from(value);
            source.is_file() && fs::copy(&source, &dest).is_ok()
        }
        None => false,
    };
    if !embedded {
        let _ = fs::write(&dest, b"");
    } else {
        println!(
            "cargo:rustc-env=ATTO_STUDIO_VENDORED_{}=1",
            name.to_ascii_uppercase()
        );
    }
    println!("cargo:rerun-if-env-changed={env_var}");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_VENDORED_TOOLS").is_none() {
        return;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    vendor("attoc", "ATTOC", &out_dir);
    vendor("oresfmt", "ORESFMT", &out_dir);
    vendor("node", "NODE", &out_dir);
}
