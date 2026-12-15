//! `tarith` (Rust port) against the original `contrib/libtests/tarith.c`.
//!
//! The upstream source includes `../../pngpriv.h` and `../../png.c` (the whole library), which fails to compile against
//! the installed headers, and relies on `png_64bit_product`, which libpng no longer has. The C reference is therefore
//! built from the unchanged `tarith.c` with only the two include lines redirected and the missing functions
//! (`png_64bit_product`, `png_save_uint_32`, `png_chunk_benign_error`) supplied.
mod cprogs;
mod safe_run;

use cprogs::*;
use safe_run::run_bounded;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// Hard limit per child process.
const LIMIT: Duration = Duration::from_secs(600);

fn rust_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tarith"))
}

fn c_exe() -> PathBuf {
    static ONCE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ONCE.lock().unwrap_or_else(|e| e.into_inner());
    let o = oracle_c("default");
    let lib = oracle_libpng();
    let outdir = root().join("target/progs-c/default");
    std::fs::create_dir_all(&outdir).unwrap();
    let out = outdir.join("tarith");
    if out.is_file() {
        return out;
    }
    let work = scratch("tarith-build");
    let png_c = std::fs::read_to_string(lib.join("png.c"))
        .unwrap()
        .replace("#include \"pngpriv.h\"", "");
    std::fs::write(work.join("png_nopriv.c"), png_c).unwrap();
    let mut t = std::fs::read_to_string(lib.join("contrib/libtests/tarith.c"))
        .unwrap()
        .replace("#include \"../../pngpriv.h\"", "#include \"pngpriv.h\"")
        .replace("#include \"../../png.c\"", "#include \"png_nopriv.c\"");
    t.push_str(
        "\nvoid png_chunk_benign_error(png_const_structrp pp, png_const_charp msg) { png_warning(pp, msg); }\n\
void png_save_uint_32(png_bytep buf, png_uint_32 i)\n\
{ buf[0] = (png_byte)(i >> 24); buf[1] = (png_byte)(i >> 16); buf[2] = (png_byte)(i >> 8); buf[3] = (png_byte)i; }\n\
void png_64bit_product(long v1, long v2, unsigned long *hi_product, unsigned long *lo_product)\n\
{ unsigned long long p = (unsigned long long)(unsigned long)v1 * (unsigned long)v2;\n\
  *hi_product = (unsigned long)(p >> 32); *lo_product = (unsigned long)(p & 0xffffffff); }\n",
    );
    std::fs::write(work.join("tarith.c"), t).unwrap();
    let st = Command::new("gcc")
        .args(["-O2", "-w", "-std=gnu11", "-ffp-contract=off"])
        .arg(format!("-I{}", lib.display()))
        .arg(format!("-I{}", o.include.display()))
        .arg(format!("-I{}", work.display()))
        .arg(work.join("tarith.c"))
        .arg("-o")
        .arg(&out)
        .arg("-lm")
        .status()
        .expect("run gcc");
    let _ = std::fs::remove_dir_all(&work);
    assert!(st.success(), "gcc failed for tarith");
    out
}

fn check(a: &str) {
    let cwd = scratch(&format!("tarith-{}", a.replace([' ', '/', '=', '-'], "_")));
    let argv: Vec<String> = a.split_whitespace().map(|s| s.to_string()).collect();
    let c = run_bounded(&c_exe(), "tarith", &argv, &cwd, LIMIT);
    let r = run_bounded(&rust_exe(), "tarith", &argv, &cwd, LIMIT);
    let _ = std::fs::remove_dir_all(&cwd);
    if let Some(d) = diff(&c, &r) {
        panic!("tarith {a}: {d}");
    }
}

macro_rules! same {
    ($($name:ident: $args:expr,)*) => {$(
        #[test]
        fn $name() {
            check($args);
        }
    )*};
}

same! {
    ascii_default: "-c 200000 ascii",
    ascii_all: "-c 20000 ascii -a",
    ascii_error_limits: "-c 50000 ascii -e 0.01 -E 5",
    ascii_verbose: "-v -c 50 ascii",
    ascii_bad_arg: "-c 10 ascii -q",
    muldiv: "-c 300000 muldiv",
    muldiv_verbose: "-v -c 300 muldiv",
    muldiv_bad_arg: "-c 10 muldiv x",
    gamma_full: "gamma",
    gamma_silent: "gamma -s",
    gamma_only: "gamma -g",
    gamma_bad_arg: "gamma -x",
    checkfp_limit1: "checkfp -l 1",
    checkfp_limit2: "checkfp -l 2",
    checkfp_bad_arg: "checkfp -l",
    usage_none: "",
    usage_unknown: "bogus",
    usage_zero_count: "-c 0 ascii",
}
