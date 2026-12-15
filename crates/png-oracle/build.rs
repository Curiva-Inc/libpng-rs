//! Builds the ORIGINAL C libpng 1.6.59 + zlib 1.3.1 (pinned in `oracle/`, see `cargo xtask fetch-oracle`) plus the
//! scripted test driver (`csrc/drv.c`) in four variants:
//!
//! | variant | pnglibconf.h                         | arch SIMD |
//! |---------|--------------------------------------|-----------|
//! | `d`     | default prebuilt                     | off       |
//! | `f`     | full-feature (every `#undef` is on)  | off       |
//! | `ds`    | default prebuilt                     | on        |
//! | `fs`    | full-feature                         | on        |
//!
//! Every symbol of the C code is renamed with a macro header (`#define png_foo orc<variant>_png_foo`, zlib:
//! `oz_`), found with `nm` from a probe build, so the variants and the Rust port (or `png-capi`) never clash.
//! Generated into `OUT_DIR`: `ops.rs` (the op-code constants of `csrc/ops.def`) and `ffi.rs` (extern declarations).
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PNG_SOURCES: &[&str] = &[
    "png.c",
    "pngerror.c",
    "pngget.c",
    "pngmem.c",
    "pngpread.c",
    "pngread.c",
    "pngrio.c",
    "pngrtran.c",
    "pngrutil.c",
    "pngset.c",
    "pngtrans.c",
    "pngwio.c",
    "pngwrite.c",
    "pngwtran.c",
    "pngwutil.c",
];
const ZLIB_SOURCES: &[&str] = &[
    "adler32.c",
    "compress.c",
    "crc32.c",
    "deflate.c",
    "gzclose.c",
    "gzlib.c",
    "gzread.c",
    "gzwrite.c",
    "infback.c",
    "inffast.c",
    "inflate.c",
    "inftrees.c",
    "trees.c",
    "uncompr.c",
    "zutil.c",
];

/// (variant tag, full config, simd)
const VARIANTS: &[(&str, bool, bool)] = &[
    ("d", false, false),
    ("f", true, false),
    ("ds", false, true),
    ("fs", true, true),
];

fn oracle_dir(manifest: &Path) -> PathBuf {
    println!("cargo:rerun-if-env-changed=LIBPNG_RS_ORACLE");
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let here = manifest.join("../../oracle");
    if here.join("libpng/png.h").is_file() {
        return here;
    }
    // A git worktree: the main checkout holds the (git-ignored) oracle.
    if let Ok(o) = Command::new("git")
        .arg("-C")
        .arg(manifest)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
    {
        if o.status.success() {
            let common = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            if let Some(main) = common.parent() {
                let d = main.join("oracle");
                if d.join("libpng/png.h").is_file() {
                    return d;
                }
            }
        }
    }
    if let Some(h) = std::env::var_os("HOME") {
        let d = PathBuf::from(h).join("curiva/libpng-rs/oracle");
        if d.join("libpng/png.h").is_file() {
            return d;
        }
    }
    panic!("png-oracle: the pinned C originals are missing: run `cargo xtask fetch-oracle` (or set LIBPNG_RS_ORACLE)");
}

/// `pnglibconf.h` of a configuration (same rule as `crates/xtask/src/oracle_c.rs`).
fn pnglibconf(prebuilt: &str, full: bool, skip_neon_check: bool) -> String {
    if !full {
        return prebuilt.to_string();
    }
    let mut out = String::new();
    for line in prebuilt.lines() {
        if let Some(name) = line
            .strip_prefix("/*#undef ")
            .and_then(|r| r.strip_suffix("*/"))
        {
            if skip_neon_check && name == "PNG_ARM_NEON_CHECK_SUPPORTED" {
                out.push_str(line);
            } else {
                out.push_str("#define ");
                out.push_str(name);
            }
            out.push('\n');
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn write_if_changed(p: &Path, text: &str) {
    if fs::read_to_string(p).ok().as_deref() != Some(text) {
        fs::write(p, text).unwrap();
    }
}

/// Architecture-specific extra libpng sources and defines.
fn arch(simd: bool) -> (Vec<&'static str>, Vec<&'static str>) {
    let a = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match (a.as_str(), simd) {
        ("aarch64", true) => (
            vec![
                "arm/arm_init.c",
                "arm/filter_neon_intrinsics.c",
                "arm/palette_neon_intrinsics.c",
            ],
            vec!["-DPNG_ARM_NEON_OPT=2"],
        ),
        ("aarch64", false) => (vec![], vec!["-DPNG_ARM_NEON_OPT=0"]),
        ("x86_64", true) => (
            vec!["intel/intel_init.c", "intel/filter_sse2_intrinsics.c"],
            vec!["-DPNG_INTEL_SSE_OPT=1"],
        ),
        ("x86_64", false) => (vec![], vec!["-DPNG_INTEL_SSE_OPT=0"]),
        _ => (vec![], vec![]),
    }
}

/// Global symbols defined by the objects (from `nm`).
fn defined_symbols(objs: &[PathBuf]) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for chunk in objs.chunks(20) {
        let out = Command::new("nm")
            .args(["-g", "--defined-only", "--format=posix"])
            .args(chunk)
            .output()
            .expect("png-oracle: `nm` (binutils) is required to rename the C symbols");
        assert!(out.status.success(), "nm failed");
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut it = line.split_whitespace();
            if let (Some(name), Some(_ty)) = (it.next(), it.next()) {
                if !name.ends_with(':') {
                    set.insert(name.to_string());
                }
            }
        }
    }
    set
}

fn prefix_header(names: &BTreeSet<String>, prefix: &str) -> String {
    let mut h = String::from("/* generated by png-oracle/build.rs */\n");
    for n in names {
        h.push_str(&format!("#define {n} {prefix}{n}\n"));
    }
    h
}

/// Some libpng sources `#undef` public macros before defining the function (png_get_uint_32 ...), which also removes
/// our renaming macro: rename every still-unprefixed defined symbol of `names` with `objcopy`, then archive.
fn fix_and_archive(
    objs: &[PathBuf],
    names: &BTreeSet<String>,
    prefix: &str,
    out: &Path,
    lib: &str,
) {
    for o in objs {
        let defined = defined_symbols(std::slice::from_ref(o));
        let leaked: Vec<&String> = defined.iter().filter(|n| names.contains(*n)).collect();
        if leaked.is_empty() {
            continue;
        }
        let mut c = Command::new("objcopy");
        for n in &leaked {
            c.arg("--redefine-sym").arg(format!("{n}={prefix}{n}"));
        }
        c.arg(o);
        assert!(
            c.status()
                .expect("objcopy (binutils) is required")
                .success(),
            "objcopy failed"
        );
    }
    let a = out.join(format!("lib{lib}.a"));
    let _ = fs::remove_file(&a);
    let mut c = Command::new("ar");
    c.arg("crs").arg(&a).args(objs);
    assert!(c.status().expect("ar").success(), "ar failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static={lib}");
}

fn base_build(flags: &[&str]) -> cc::Build {
    let mut b = cc::Build::new();
    b.warnings(false).opt_level(2).flag("-w").pic(true);
    for f in flags {
        b.flag(f);
    }
    b
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let oracle = oracle_dir(&manifest);
    let lp = oracle.join("libpng");
    let zl = oracle.join("zlib");
    let csrc = manifest.join("csrc");
    let prebuilt = fs::read_to_string(lp.join("scripts/pnglibconf.h.prebuilt"))
        .expect("pnglibconf.h.prebuilt");
    let aarch64 = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default() == "aarch64";

    // ---- ops.rs from ops.def
    let ops = fs::read_to_string(csrc.join("ops.def")).unwrap();
    let mut ops_rs = String::from("// generated from csrc/ops.def\n");
    let mut n = 0;
    for l in ops.lines() {
        if let Some(name) = l
            .trim()
            .strip_prefix("OP(")
            .and_then(|r| r.strip_suffix(')'))
        {
            ops_rs.push_str(&format!("pub const OP_{name}: i32 = {n};\n"));
            n += 1;
        }
    }
    ops_rs.push_str(&format!("pub const OP_COUNT: i32 = {n};\n"));
    write_if_changed(&out.join("ops.rs"), &ops_rs);

    // ---- headers of the four configurations
    let mut inc_dirs = Vec::new();
    for (tag, full, simd) in VARIANTS {
        let d = out.join(format!("inc-{tag}"));
        fs::create_dir_all(&d).unwrap();
        write_if_changed(
            &d.join("pnglibconf.h"),
            &pnglibconf(&prebuilt, *full, *simd && aarch64),
        );
        inc_dirs.push(d);
    }

    // ---- probe build (no renaming) of zlib and the widest libpng configuration: its symbol tables
    let probe = out.join("probe");
    fs::create_dir_all(&probe).unwrap();
    let zdefs = ["-DZ_HAVE_UNISTD_H", "-D_LARGEFILE64_SOURCE=1"];
    let (extra_src, extra_def) = arch(true);
    let zobjs = {
        let mut b = base_build(&zdefs);
        b.opt_level(0).out_dir(&probe).include(&zl);
        for s in ZLIB_SOURCES {
            b.file(zl.join(s));
        }
        b.compile_intermediates()
    };
    let pobjs = {
        let mut b = base_build(&extra_def);
        b.opt_level(0)
            .out_dir(&probe)
            .include(&inc_dirs[3])
            .include(&lp)
            .flag("-ffp-contract=off");
        for s in PNG_SOURCES.iter().chain(extra_src.iter()) {
            b.file(lp.join(s));
        }
        b.compile_intermediates()
    };
    let zsyms = defined_symbols(&zobjs);
    let psyms: BTreeSet<String> = defined_symbols(&pobjs)
        .into_iter()
        .filter(|s| s.starts_with("png_"))
        .collect();
    assert!(zsyms.contains("deflate") && psyms.contains("png_create_read_struct"));

    // ---- the real builds
    let zhdr = out.join("oz_prefix.h");
    write_if_changed(&zhdr, &prefix_header(&zsyms, "oz_"));
    let mut ffi = String::from("// generated by build.rs\n");
    for (idx, (tag, full, simd)) in VARIANTS.iter().enumerate() {
        let phdr = out.join(format!("orc{tag}_prefix.h"));
        write_if_changed(&phdr, &prefix_header(&psyms, &format!("orc{tag}_")));
        let (extra_src, extra_def) = arch(*simd);
        let mut b = base_build(&extra_def);
        b.flag("-std=gnu11")
            .flag("-ffp-contract=off")
            .include(&inc_dirs[idx])
            .include(&lp)
            .include(&zl)
            .include(&csrc)
            .flag(&format!("-include{}", zhdr.display()))
            .flag(&format!("-include{}", phdr.display()))
            .define("DRV_V", Some(*tag))
            .define("DRV_FULL", Some(if *full { "1" } else { "0" }));
        for s in PNG_SOURCES.iter().chain(extra_src.iter()) {
            b.file(lp.join(s));
        }
        b.file(csrc.join("drv.c"));
        let od = out.join(format!("obj-{tag}"));
        fs::create_dir_all(&od).unwrap();
        b.out_dir(&od);
        let objs = b.compile_intermediates();
        // only the png_* symbols can leak (the driver's own are drv_*)
        fix_and_archive(
            &objs,
            &psyms,
            &format!("orc{tag}_"),
            &out,
            &format!("pngorc_{tag}"),
        );
        ffi.push_str(&format!(
            "pub(crate) mod v_{tag} {{\n    use super::*;\n    extern \"C\" {{\n\
             \x20       pub fn drv_{tag}_read(c: *const CReadCase, len: *mut usize) -> *mut u8;\n\
             \x20       pub fn drv_{tag}_write(c: *const CWriteCase, tlen: *mut usize, bytes: *mut *mut u8, blen: *mut usize) -> *mut u8;\n\
             \x20       pub fn drv_{tag}_sread(c: *const CSimpleRead, len: *mut usize) -> *mut u8;\n\
             \x20       pub fn drv_{tag}_swrite(c: *const CSimpleWrite, tlen: *mut usize, bytes: *mut *mut u8, blen: *mut usize) -> *mut u8;\n    }}\n}}\n"
        ));
    }
    write_if_changed(&out.join("ffi.rs"), &ffi);

    // ---- zlib (single copy, symbols `oz_*`) + the flat shim of src/zlib.rs; LAST so it resolves the libpng refs
    let mut z = base_build(&zdefs);
    z.include(&zl).flag(&format!("-include{}", zhdr.display()));
    for s in ZLIB_SOURCES {
        z.file(zl.join(s));
    }
    z.file(csrc.join("orc_zlib.c"));
    let od = out.join("obj-z");
    fs::create_dir_all(&od).unwrap();
    z.out_dir(&od);
    let objs = z.compile_intermediates();
    fix_and_archive(&objs, &zsyms, "oz_", &out, "pngorc_z");
    println!("cargo:rustc-link-lib=m");
}
