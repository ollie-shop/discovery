//! Choose where `include_dir!` reads `profiles/` and `knowledge/` from, and re-embed them when
//! their content changes.
//!
//! In the repository, `profiles` and `knowledge` in this crate are symlinks to the top-level
//! directories, and `cargo package` follows them, so the published crate carries real copies.
//! A checkout without symlinks (Git on Windows with `core.symlinks=false`) gets small text files
//! instead; then the top-level directories are embedded directly (`builtin_from_workspace`).

use std::path::Path;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(builtin_from_workspace)");
    println!("cargo::rerun-if-changed=build.rs");

    let in_crate = Path::new("profiles").is_dir() && Path::new("knowledge").is_dir();
    if !in_crate {
        println!("cargo::rustc-cfg=builtin_from_workspace");
    }
    // Watch the real directories: in the repository that's the top level, even when the
    // symlinks resolve, so edits there always trigger a rebuild.
    let workspace = Path::new("../../profiles").is_dir() && Path::new("../../knowledge").is_dir();
    let root = if workspace { "../../" } else { "" };
    println!("cargo::rerun-if-changed={root}profiles");
    println!("cargo::rerun-if-changed={root}knowledge");
}
