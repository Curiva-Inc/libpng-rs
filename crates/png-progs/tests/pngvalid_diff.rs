//! `pngvalid` (Rust port) against the original `contrib/libtests/pngvalid.c` (built with gcc against the C oracle
//! libpng): same arguments, stdout / stderr / exit status compared byte for byte.
//!
//! Known, documented deviations (see `crates/png-progs/src/pngvalid/mod.rs`):
//! * the libpng memory pool is not modelled, so `--memory` prints zeros;
//! * the C `store_seed` random stream is also advanced by every libpng allocation, which cannot be reproduced, so the
//!   random background colours of the gamma background tests differ and only the verdict / exit status of those runs
//!   (and of the whole default run) are compared, not the printed maximum errors.
mod cprogs;
mod safe_run;

use cprogs::*;
use safe_run::run_bounded;
use std::path::PathBuf;
use std::time::Duration;

fn rust_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pngvalid"))
}

fn c_exe() -> PathBuf {
    c_prog("pngvalid", "contrib/libtests/pngvalid.c", "default")
}

/// Hard limit per child process (the longest ctest run takes a few minutes in release builds).
const LIMIT: Duration = Duration::from_secs(1800);

fn split(a: &str) -> Vec<String> {
    a.split_whitespace().map(|s| s.to_string()).collect()
}

/// stdout, stderr and exit status identical; returns the C run.
fn check(a: &str) -> Run {
    let cwd = scratch(&format!("pngvalid-{}", a.replace([' ', '/', '='], "_")));
    let argv = split(a);
    let c = run_bounded(&c_exe(), "pngvalid", &argv, &cwd, LIMIT);
    let r = run_bounded(&rust_exe(), "pngvalid", &argv, &cwd, LIMIT);
    let _ = std::fs::remove_dir_all(&cwd);
    if let Some(d) = diff(&c, &r) {
        panic!("pngvalid {a}: {d}");
    }
    c
}

/// Exit status and the PASS/FAIL line identical, stderr not compared (the `-l` log lines carry the error maxima) (for runs whose printed error maxima depend on the allocation-driven
/// random stream).
fn check_verdict(a: &str) {
    let cwd = scratch(&format!("pngvalid-v-{}", a.replace([' ', '/', '='], "_")));
    let argv = split(a);
    let c = run_bounded(&c_exe(), "pngvalid", &argv, &cwd, LIMIT);
    let r = run_bounded(&rust_exe(), "pngvalid", &argv, &cwd, LIMIT);
    let _ = std::fs::remove_dir_all(&cwd);
    assert_eq!(c.code, r.code, "pngvalid {a}: exit status");
    let last = |o: &[u8]| {
        String::from_utf8_lossy(o)
            .lines()
            .rev()
            .find(|l| l.starts_with("PASS") || l.starts_with("FAIL"))
            .map(|s| s.to_string())
    };
    assert_eq!(last(&c.stdout), last(&r.stdout), "pngvalid {a}: verdict");
    assert!(last(&c.stdout).is_some(), "pngvalid {a}: no verdict line");
}

macro_rules! same {
    ($($name:ident: $args:expr,)*) => {$(
        #[test]
        fn $name() {
            check($args);
        }
    )*};
}

macro_rules! verdict {
    ($($name:ident: $args:expr,)*) => {$(
        #[test]
        fn $name() {
            check_verdict($args);
        }
    )*};
}

// The CMake / autotools ctest argument sets.
same! {
    ctest_standard: "--standard",
    ctest_standard_progressive: "--standard --progressive-read",
    ctest_standard_progressive_interlace: "--standard --progressive-read --interlace",
    ctest_size_progressive: "--size --progressive-read",
    ctest_size: "--size",
    ctest_transform: "--transform",
    ctest_gamma_16_to_8: "--gamma-16-to-8",
    ctest_gamma_alpha_mode: "--gamma-alpha-mode",
    ctest_gamma_alpha_mode_expand16: "--gamma-alpha-mode --expand16",
    ctest_gamma_transform: "--gamma-transform",
    ctest_gamma_transform_expand16: "--gamma-transform --expand16",
    ctest_gamma_sbit: "--gamma-sbit",
    ctest_gamma_threshold: "--gamma-threshold",
    strict_standard: "--strict --standard",
    strict_transform: "--strict --transform",
}

verdict! {
    ctest_gamma_background: "--gamma-background",
    ctest_gamma_background_expand16: "--gamma-background --expand16",
    default_run: "",
    gamma_all: "--gamma",
    gamma_background_noexpand16_log: "--gamma-background --noexpand16 -l",
}

// Extra option sets.
same! {
    standard_interlace: "--standard --interlace",
    standard_verbose_nostrict: "--standard --nostrict -v",
    standard_quiet: "-q --standard",
    standard_inflate_window: "--option=max-inflate-window:on --standard",
    transform_interlace: "--transform --interlace",
    transform_exhaustive: "--transform --exhaustive",
    transform_verbose_nostrict: "--transform -v --nostrict",
    transform_use_update_info: "--transform --use-update-info",
    transform_notrns_log: "--transform --notRNS -l",
    transform_enable_background: "--transform --transform-enable=background",
    transform_disable: "--transform --transform-disable=rgb_to_gray --transform-disable=shift",
    transform_progressive: "--transform --progressive-read",
    transform_progressive_interlace_nolow: "--transform --progressive-read --interlace --nolow-depth-gray",
    gamma_threshold_progressive: "--gamma-threshold --progressive-read",
    gamma_transform_progressive_interlace: "--gamma-transform --progressive-read --interlace",
    gamma_transform_log_more_gammas: "--gamma-transform -l --more-gammas",
    gamma_sbit_sbitlow: "--gamma-sbit --sbitlow 4 --nostrict",
}

// Argument errors.
same! {
    err_bogus: "--bogus",
    err_max: "--max",
    err_maxfoo: "--maxfoo 1",
    err_bad_option: "--option=bad:on",
    err_sbitlow_missing: "--sbitlow",
}

/// `--touch FILE` creates the file after a passing run.
#[test]
fn touch() {
    let cwd = scratch("pngvalid-touch");
    let argv = split("--touch touched --standard");
    let c = run_bounded(&c_exe(), "pngvalid", &argv, &cwd, LIMIT);
    let c_touched = std::fs::metadata(cwd.join("touched")).map(|m| m.len()).ok();
    let _ = std::fs::remove_file(cwd.join("touched"));
    let r = run_bounded(&rust_exe(), "pngvalid", &argv, &cwd, LIMIT);
    let r_touched = std::fs::metadata(cwd.join("touched")).map(|m| m.len()).ok();
    let _ = std::fs::remove_dir_all(&cwd);
    if let Some(d) = diff(&c, &r) {
        panic!("pngvalid --touch: {d}");
    }
    assert_eq!(c_touched, r_touched);
    assert!(r_touched.is_some());
}

/// `--memory` prints the pool statistics, which the port does not model: only the verdict is compared.
#[test]
fn memory_verdict() {
    check_verdict("--memory --standard");
}
