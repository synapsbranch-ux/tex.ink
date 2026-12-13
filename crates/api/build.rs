//! Rebuilds when the embedded starter templates change.
fn main() {
    println!("cargo:rerun-if-changed=../../templates");
}
