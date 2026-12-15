//! `pnggetset` (Rust port) against the original `contrib/libtests/pnggetset.c` (built with gcc against the C oracle
//! libpng): stdout, stderr and exit status compared byte for byte.
mod cprogs;

use cprogs::*;
use std::path::PathBuf;

#[test]
fn matches_c() {
    let cwd = scratch("pnggetset");
    let c_exe = c_prog("pnggetset", "contrib/libtests/pnggetset.c", "default");
    let r_exe = PathBuf::from(env!("CARGO_BIN_EXE_pnggetset"));
    let argv: Vec<String> = Vec::new();
    let c = run(&c_exe, "pnggetset", &argv, &cwd, &[]);
    let r = run(&r_exe, "pnggetset", &argv, &cwd, &[]);
    if let Some(d) = diff(&c, &r) {
        panic!("pnggetset: {d}");
    }
    assert_eq!(c.code, 0, "the C pnggetset passes");
    let out = String::from_utf8_lossy(&c.stdout);
    assert!(out.contains("PASS") && !out.contains("FAIL"), "{out}");
    // extra arguments are ignored by both (main(void))
    let argv = args(&["--whatever", "x"]);
    let c = run(&c_exe, "pnggetset", &argv, &cwd, &[]);
    let r = run(&r_exe, "pnggetset", &argv, &cwd, &[]);
    if let Some(d) = diff(&c, &r) {
        panic!("pnggetset with arguments: {d}");
    }
}
