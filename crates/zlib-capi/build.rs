// Builds the one non-Rust file of this crate: the C-variadic gzprintf/gzvprintf shim (Rust cannot define a C
// variadic function on stable). It only formats with vsnprintf; all state handling stays in Rust.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc/gzprintf.c");
    cc::Build::new()
        .file("csrc/gzprintf.c")
        .warnings(true)
        .compile("zlibcapi_gzprintf");
}
