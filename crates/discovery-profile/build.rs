//! Re-embed `profiles/` and `knowledge/` when their content changes. `include_dir!` reads them at
//! compile time, and Cargo doesn't track the files it reads on its own.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=profiles");
    println!("cargo::rerun-if-changed=knowledge");
}
