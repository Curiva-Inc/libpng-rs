fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc/png_rs_shim.c");
    cc::Build::new()
        .file("csrc/png_rs_shim.c")
        .warnings(true)
        .flag_if_supported("-fPIC")
        .compile("png_rs_shim");
}
