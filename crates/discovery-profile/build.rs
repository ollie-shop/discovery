//! Re-embed `profiles/` and `knowledge/` (via `include_dir!`) whenever their content changes.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../profiles");
    println!("cargo:rerun-if-changed=../../knowledge");
}
