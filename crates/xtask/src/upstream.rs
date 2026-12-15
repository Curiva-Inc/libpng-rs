//! `upstream-tests` and `ctest-list`: libpng's own C test programs (`pngtest.c`, `contrib/libtests/*.c`), compiled
//! UNCHANGED with gcc against the original headers and linked to either the original C libpng+zlib (`--impl c`, the
//! baseline) or the Rust port through `png-capi` + `zlib-capi` (`--impl rust`), driven by the CMake `ctest` list of
//! `oracle/libpng/CMakeLists.txt` (reproduced in [`cmake_tests`], verified against a real `cmake` configure by
//! `ctest-list --check-cmake`) plus the extra `tests/` scripts of the autotools build that differ from it
//! ([`autotools_tests`]).

use crate::oracle_c::{self, Cfg};
use crate::util::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------------------------------
// The test list
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suite {
    /// The `ctest` list of CMakeLists.txt (37 tests).
    Cmake,
    /// `tests/` scripts of the autotools build that are not the same command line as a CMake test.
    Autotools,
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// `<prog> <args...>` in a scratch working directory; passes iff exit status 0.
    Prog,
    /// `tests/pngtest-all`: many `pngtest` invocations plus the `badpal` warning-text checks.
    PngtestAll,
}

#[derive(Clone, Debug)]
pub struct Test {
    pub name: String,
    pub suite: Suite,
    pub kind: Kind,
    pub prog: &'static str,
    pub options: Vec<String>,
    pub files: Vec<PathBuf>,
}

impl Test {
    fn args(&self) -> Vec<String> {
        let mut a = self.options.clone();
        a.extend(self.files.iter().map(|f| f.display().to_string()));
        a
    }
}

/// (program, source relative to the libpng checkout)
const PROGRAMS: &[(&str, &str)] = &[
    ("pngtest", "pngtest.c"),
    ("pnggetset", "contrib/libtests/pnggetset.c"),
    ("pngvalid", "contrib/libtests/pngvalid.c"),
    ("pngstest", "contrib/libtests/pngstest.c"),
    ("pngunknown", "contrib/libtests/pngunknown.c"),
    ("pngimage", "contrib/libtests/pngimage.c"),
];

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// True if `name` contains `marker` followed by `-` or `.` (CMake regexes `-linear[-.]`, `-sRGB[-.]`).
fn has_marker(name: &str, marker: &str) -> bool {
    let b = name.as_bytes();
    name.match_indices(marker)
        .any(|(i, _)| matches!(b.get(i + marker.len()), Some(b'-') | Some(b'.')))
}

/// CMake regex `-1.8[-.]` (the `.` matches any character).
fn has_g18_marker(name: &str) -> bool {
    let b = name.as_bytes();
    (0..b.len()).any(|i| {
        b.get(i) == Some(&b'-')
            && b.get(i + 1) == Some(&b'1')
            && b.get(i + 3) == Some(&b'8')
            && matches!(b.get(i + 4), Some(b'-') | Some(b'.'))
    })
}

/// The files of `contrib/testpngs/*.png` a `pngstest-<gamma>-<alpha>` test gets (CMakeLists.txt, foreach loops).
fn pngstest_files(test_pngs: &[PathBuf], gamma: &str, alpha: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in test_pngs {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let is_alpha = name.contains("-alpha-");
        let mut valid = is_alpha == (alpha == "alpha");
        let file_gamma = if has_marker(&name, "-linear") {
            "linear"
        } else if has_marker(&name, "-sRGB") {
            "sRGB"
        } else if has_g18_marker(&name) {
            "1.8"
        } else {
            "none"
        };
        if file_gamma != gamma {
            valid = false;
        }
        if valid {
            out.push(p.clone());
        }
    }
    out.sort_by(|a, b| {
        a.as_os_str()
            .as_encoded_bytes()
            .cmp(b.as_os_str().as_encoded_bytes())
    });
    out
}

/// The 37 tests of `ctest -N` for `PNG_TESTS=ON PNG_SHARED=ON`, in CMake order, with CMake's exact options and files.
pub fn cmake_tests(src: &Path) -> Result<Vec<Test>> {
    let pngsuite = glob_ext(&src.join("contrib/pngsuite"), "png")?;
    let test_pngs = glob_ext(&src.join("contrib/testpngs"), "png")?;
    let png3 = glob_ext(&src.join("contrib/testpngs/png-3"), "png")?;
    let pngtest_png = src.join("pngtest.png");
    let tp = |n: &str| src.join("contrib/testpngs").join(n);
    let mut v: Vec<Test> = Vec::new();
    let mut add = |name: &str, prog: &'static str, options: Vec<String>, files: Vec<PathBuf>| {
        v.push(Test {
            name: name.to_string(),
            suite: Suite::Cmake,
            kind: Kind::Prog,
            prog,
            options,
            files,
        });
    };
    add("pngtest", "pngtest", vec![], vec![pngtest_png.clone()]);
    add("pngtest-png-3", "pngtest", vec![], png3);
    add("pnggetset", "pnggetset", vec![], vec![]);
    for (name, opts) in PNGVALID {
        add(name, "pngvalid", s(opts), vec![]);
    }
    for gamma in ["1.8", "linear", "none", "sRGB"] {
        for alpha in ["none", "alpha"] {
            let files = pngstest_files(&test_pngs, gamma, alpha);
            add(
                &format!("pngstest-{gamma}-{alpha}"),
                "pngstest",
                vec![
                    "--tmpfile".into(),
                    format!("{gamma}-{alpha}-"),
                    "--log".into(),
                ],
                files,
            );
        }
    }
    add(
        "pngstest-large-stride",
        "pngstest",
        s(&[
            "--stride-extra",
            "33000",
            "--tmpfile",
            "large-stride-",
            "--log",
        ]),
        vec![tp("rgb-alpha-16-linear.png")],
    );
    let neg_files: Vec<PathBuf> = NEG_STRIDE_FILES.iter().map(|n| tp(n)).collect();
    add(
        "pngstest-negative-stride",
        "pngstest",
        s(&[
            "--negative-stride",
            "--tmpfile",
            "negative-stride-",
            "--log",
        ]),
        neg_files.clone(),
    );
    add(
        "pngstest-negative-stride-extra",
        "pngstest",
        s(&[
            "--negative-stride",
            "--stride-extra",
            "7",
            "--tmpfile",
            "negative-stride-extra-",
            "--log",
        ]),
        neg_files,
    );
    for (name, opts) in PNGUNKNOWN {
        add(name, "pngunknown", s(opts), vec![pngtest_png.clone()]);
    }
    add(
        "pngimage-quick",
        "pngimage",
        s(&["--list-combos", "--log"]),
        pngsuite.clone(),
    );
    add(
        "pngimage-full",
        "pngimage",
        s(&["--exhaustive", "--list-combos", "--log"]),
        pngsuite,
    );
    Ok(v)
}

const NEG_STRIDE_FILES: &[&str] = &[
    "gray-1.png",
    "gray-16-linear.png",
    "rgb-8-linear.png",
    "rgb-16-linear.png",
    "palette-8-tRNS.png",
    "gray-alpha-8-linear.png",
    "gray-alpha-16-linear.png",
    "rgb-alpha-8-1.8.png",
    "rgb-alpha-8-sRGB.png",
    "rgb-alpha-16-linear.png",
];

const PNGVALID: &[(&str, &[&str])] = &[
    ("pngvalid-gamma-16-to-8", &["--gamma-16-to-8"]),
    ("pngvalid-gamma-alpha-mode", &["--gamma-alpha-mode"]),
    ("pngvalid-gamma-background", &["--gamma-background"]),
    (
        "pngvalid-gamma-expand16-alpha-mode",
        &["--gamma-alpha-mode", "--expand16"],
    ),
    (
        "pngvalid-gamma-expand16-background",
        &["--gamma-background", "--expand16"],
    ),
    (
        "pngvalid-gamma-expand16-transform",
        &["--gamma-transform", "--expand16"],
    ),
    ("pngvalid-gamma-sbit", &["--gamma-sbit"]),
    ("pngvalid-gamma-threshold", &["--gamma-threshold"]),
    ("pngvalid-gamma-transform", &["--gamma-transform"]),
    (
        "pngvalid-progressive-interlace-standard",
        &["--standard", "--progressive-read", "--interlace"],
    ),
    (
        "pngvalid-progressive-size",
        &["--size", "--progressive-read"],
    ),
    (
        "pngvalid-progressive-standard",
        &["--standard", "--progressive-read"],
    ),
    ("pngvalid-standard", &["--standard"]),
    ("pngvalid-transform", &["--transform"]),
];

const PNGUNKNOWN: &[(&str, &[&str])] = &[
    ("pngunknown-discard", &["--strict", "default=discard"]),
    (
        "pngunknown-IDAT",
        &["--strict", "default=discard", "IDAT=save"],
    ),
    ("pngunknown-if-safe", &["--strict", "default=if-safe"]),
    (
        "pngunknown-sAPI",
        &[
            "--strict",
            "bKGD=save",
            "cHRM=save",
            "gAMA=save",
            "all=discard",
            "iCCP=save",
            "sBIT=save",
            "sRGB=save",
        ],
    ),
    ("pngunknown-save", &["--strict", "default=save"]),
    ("pngunknown-sTER", &["--strict", "sTER=if-safe"]),
    ("pngunknown-vpAg", &["--strict", "vpAg=if-safe"]),
];

/// The autotools `tests/` scripts whose command line is not the same as a CMake test: `pngtest-all`, every
/// `pngvalid-*` with `--strict`, and `pngunknown-sAPI` with `eXIf=save`.
pub fn autotools_tests(src: &Path) -> Result<Vec<Test>> {
    let mut v = vec![Test {
        name: "at-pngtest-all".into(),
        suite: Suite::Autotools,
        kind: Kind::PngtestAll,
        prog: "pngtest",
        options: vec![],
        files: vec![],
    }];
    for (name, opts) in PNGVALID {
        let mut options = vec!["--strict".to_string()];
        options.extend(s(opts));
        v.push(Test {
            name: format!("at-{name}"),
            suite: Suite::Autotools,
            kind: Kind::Prog,
            prog: "pngvalid",
            options,
            files: vec![],
        });
    }
    v.push(Test {
        name: "at-pngunknown-sAPI".into(),
        suite: Suite::Autotools,
        kind: Kind::Prog,
        prog: "pngunknown",
        options: s(&[
            "--strict",
            "bKGD=save",
            "cHRM=save",
            "gAMA=save",
            "all=discard",
            "iCCP=save",
            "sBIT=save",
            "sRGB=save",
            "eXIf=save",
        ]),
        files: vec![src.join("pngtest.png")],
    });
    Ok(v)
}

/// The sub-invocations of `tests/pngtest-all`: (pngtest arguments, `badpal` strings that must appear on stdout).
fn pngtest_all_steps(src: &Path) -> Result<Vec<(Vec<String>, Vec<&'static str>)>> {
    let tp = src.join("contrib/testpngs");
    let d = |p: &Path| p.display().to_string();
    let mut steps: Vec<(Vec<String>, Vec<&'static str>)> = Vec::new();
    steps.push((vec!["--strict".into(), d(&src.join("pngtest.png"))], vec![]));
    let mut a = vec!["--strict".to_string()];
    a.extend(glob_ext(&tp.join("png-3"), "png")?.iter().map(|p| d(p)));
    steps.push((a, vec![]));
    let cr = tp.join("crashers");
    steps.push((vec!["--relaxed".into(), d(&cr.join("badcrc.png"))], vec![]));
    for n in ["badadler.png", "bad_iCCP.png", "empty_ancillary_chunks.png"] {
        steps.push((vec!["--xfail".into(), d(&cr.join(n))], vec![]));
    }
    // shell globs: huge_*_chunk.png, then huge_*safe_to_copy.png, sorted bytewise
    let crashers = glob_ext(&cr, "png")?;
    let named = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    for p in crashers.iter().filter(|p| {
        let n = named(p);
        n.starts_with("huge_") && n.ends_with("_chunk.png")
    }) {
        steps.push((vec!["--xfail".into(), d(p)], vec![]));
    }
    for p in crashers.iter().filter(|p| {
        let n = named(p);
        n.starts_with("huge_") && n.ends_with("safe_to_copy.png")
    }) {
        steps.push((vec!["--xfail".into(), d(p)], vec![]));
    }
    steps.push((vec!["--xfail".into(), d(&cr.join("huge_IDAT.png"))], vec![]));
    for p in glob_ext(&tp.join("badpal"), "png")? {
        steps.push((
            vec![d(&p)],
            vec![
                "IDAT: Read palette index exceeding num_palette",
                "Wrote palette index exceeding num_palette",
            ],
        ));
    }
    Ok(steps)
}

fn select_tests(src: &Path, suite: &str, filters: &[String]) -> Result<Vec<Test>> {
    let mut v = Vec::new();
    if matches!(suite, "cmake" | "all") {
        v.extend(cmake_tests(src)?);
    }
    if matches!(suite, "autotools" | "all") {
        v.extend(autotools_tests(src)?);
    }
    if !matches!(suite, "cmake" | "autotools" | "all") {
        return Err(format!(
            "--suite must be cmake, autotools or all (got {suite})"
        ));
    }
    if !filters.is_empty() {
        v.retain(|t| filters.iter().any(|f| t.name.contains(f.as_str())));
        if v.is_empty() {
            return Err(format!("no test matches {filters:?}"));
        }
    }
    Ok(v)
}

fn display_test(t: &Test, src: &Path) -> String {
    let shorten = |s: String| s.replace(&src.display().to_string(), "${SRC}");
    match t.kind {
        Kind::PngtestAll => {
            "tests/pngtest-all (pngtest on pngtest.png, png-3/*, crashers, badpal)".to_string()
        }
        Kind::Prog => shorten(format!("{} {}", t.prog, t.args().join(" "))),
    }
}

/// `ctest-list [--suite cmake|autotools|all] [--check-cmake]`
pub fn list_cmd(args: &[String]) -> Result<()> {
    let mut suite = "all".to_string();
    let mut check = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--suite" => suite = it.next().ok_or("--suite needs a value")?.clone(),
            "--check-cmake" => check = true,
            o => return Err(format!("ctest-list: unknown argument {o}")),
        }
    }
    let src = oracle_libpng()?;
    let tests = select_tests(&src, &suite, &[])?;
    for (i, t) in tests.iter().enumerate() {
        println!(
            "{:>3}  {:<8} {:<40} {}",
            i + 1,
            if t.suite == Suite::Cmake {
                "cmake"
            } else {
                "autotools"
            },
            t.name,
            display_test(t, &src)
        );
    }
    println!("{} tests", tests.len());
    if check {
        check_cmake(&src)?;
    }
    Ok(())
}

/// Configures the real CMake project and compares its `ctest -N` names and per-test `TEST_OPTIONS` / `TEST_FILES`
/// with [`cmake_tests`].
fn check_cmake(src: &Path) -> Result<()> {
    let tmp = root().join("target/xtask-tmp/cmake-check");
    if tmp.exists() {
        fs::remove_dir_all(&tmp).ctx("clean cmake-check")?;
    }
    fs::create_dir_all(&tmp).ctx("mkdir cmake-check")?;
    let (ok, text) = capture_both(
        Command::new("cmake")
            .arg("-S")
            .arg(src)
            .arg("-B")
            .arg(&tmp)
            .args([
                "-DPNG_TESTS=ON",
                "-DPNG_SHARED=ON",
                "-DPNG_STATIC=OFF",
                "-DPNG_TOOLS=OFF",
            ]),
    )?;
    if !ok {
        return Err(format!("cmake configure failed:\n{text}"));
    }
    let listing = capture(Command::new("ctest").arg("--test-dir").arg(&tmp).arg("-N"))?;
    let names: Vec<String> = listing
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            l.strip_prefix("Test")
                .and_then(|r| r.split_once(':'))
                .map(|(_, n)| n.trim().to_string())
        })
        .filter(|n| !n.is_empty())
        .collect();
    let mine = cmake_tests(src)?;
    let my_names: Vec<&str> = mine.iter().map(|t| t.name.as_str()).collect();
    let mut bad = 0;
    if names.iter().map(String::as_str).collect::<Vec<_>>() != my_names {
        println!("MISMATCH test names/order:\n  cmake: {names:?}\n  ours:  {my_names:?}");
        bad += 1;
    }
    let mut matched = 0;
    for t in &mine {
        let f = tmp.join("tests").join(format!("{}.cmake", t.name));
        let Ok(text) = fs::read_to_string(&f) else {
            println!("MISMATCH {}: no generated {}", t.name, f.display());
            bad += 1;
            continue;
        };
        let get = |key: &str| -> Vec<String> {
            let pat = format!("set({key} \"");
            text.lines()
                .find_map(|l| l.strip_prefix(pat.as_str()))
                .and_then(|r| r.strip_suffix("\")"))
                .map(|r| {
                    if r.is_empty() {
                        vec![]
                    } else {
                        r.split(';').map(String::from).collect()
                    }
                })
                .unwrap_or_default()
        };
        let (o, fl) = (get("TEST_OPTIONS"), get("TEST_FILES"));
        let mine_files: Vec<String> = t.files.iter().map(|p| p.display().to_string()).collect();
        if o != t.options || fl != mine_files {
            println!("MISMATCH {}:\n  cmake opts {o:?}\n  ours  opts {:?}\n  cmake files {}\n  ours  files {}", t.name, t.options, fl.len(), mine_files.len());
            if fl != mine_files {
                for (a, b) in fl.iter().zip(&mine_files) {
                    if a != b {
                        println!("   first differing file: cmake {a} / ours {b}");
                        break;
                    }
                }
            }
            bad += 1;
        } else {
            matched += 1;
        }
    }
    println!(
        "check-cmake: {matched}/{} tests identical to the CMake-generated command lines ({} in ctest -N)",
        mine.len(),
        names.len()
    );
    let _ = fs::remove_dir_all(&tmp);
    if bad == 0 {
        Ok(())
    } else {
        Err(String::new())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Building the test programs
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Impl {
    C,
    Rust,
}

impl Impl {
    fn name(self) -> &'static str {
        match self {
            Impl::C => "c",
            Impl::Rust => "rust",
        }
    }
}

struct Built {
    bin: PathBuf,
    run_root: PathBuf,
}

fn gcc(args: &[String]) -> Result<()> {
    let (ok, text) = capture_both(Command::new("gcc").args(args))?;
    if ok {
        Ok(())
    } else {
        Err(format!("gcc {} failed:\n{text}", args.join(" ")))
    }
}

/// The static libraries and include directory of the Rust port (`png-capi` + `zlib-capi`), or a clear reason why not.
fn rust_libs(cfg: Cfg, include_out: &Path) -> Result<Vec<PathBuf>> {
    let r = root();
    let capi_toml = r.join("crates/png-capi/Cargo.toml");
    let toml = fs::read_to_string(&capi_toml)
        .map_err(|e| format!("png-capi not available ({}: {e})", capi_toml.display()))?;
    let conf_dir =
        r.join("crates/png-capi/include")
            .join(if cfg.full { "full" } else { "default" });
    let conf = conf_dir.join("pnglibconf.h");
    if !conf.is_file() {
        return Err(format!(
            "png-capi is not ready: {} is missing (port/capi has not shipped its headers yet)",
            conf.display()
        ));
    }
    let mut feature: Vec<String> = Vec::new();
    if cfg.full {
        if toml.contains("full-config") {
            feature = s(&["--features", "png-capi/full-config"]);
        } else {
            return Err("png-capi has no `full-config` feature yet; cannot run --full-config against the Rust port".into());
        }
    }
    let lp = oracle_libpng()?;
    let zl = oracle_zlib()?;
    fs::create_dir_all(include_out).ctx("mkdir rust include dir")?;
    for (from, name) in [
        (lp.join("png.h"), "png.h"),
        (lp.join("pngconf.h"), "pngconf.h"),
        (conf.clone(), "pnglibconf.h"),
        (zl.join("zlib.h"), "zlib.h"),
        (zl.join("zconf.h"), "zconf.h"),
    ] {
        fs::copy(&from, include_out.join(name)).ctx(format!("copy {}", from.display()))?;
    }
    let tdir = if cfg.full {
        r.join("target/capi-full")
    } else {
        r.join("target")
    };
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(&r)
        .env("PATH", path_with_cargo())
        .args([
            "build",
            "--release",
            "-p",
            "png-capi",
            "-p",
            "zlib-capi",
            "--target-dir",
        ])
        .arg(&tdir)
        .args(&feature);
    let (ok, text) = capture_both(&mut cargo)?;
    if !ok {
        let tail: Vec<&str> = text.lines().rev().take(25).collect();
        return Err(format!(
            "png-capi / zlib-capi do not build yet (the Rust impl cannot run):\n{}",
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    let libs = [
        tdir.join("release/libpng_capi.a"),
        tdir.join("release/libzlib_capi.a"),
    ];
    for l in &libs {
        if !l.is_file() {
            return Err(format!(
                "expected static library {} was not produced",
                l.display()
            ));
        }
    }
    Ok(libs.to_vec())
}

fn build_programs(imp: Impl, cfg: Cfg, jobs: usize, force: bool) -> Result<Built> {
    let lp = oracle_libpng()?;
    let run_root =
        root()
            .join("target/upstream-tests")
            .join(format!("{}-{}", imp.name(), cfg.name()));
    let bin = run_root.join("bin");
    fs::create_dir_all(&bin).ctx("mkdir bin")?;
    let (include, libs): (PathBuf, Vec<PathBuf>) = match imp {
        Impl::C => {
            let o = oracle_c::build(cfg, jobs)?;
            (o.include, vec![o.libpng, o.libz])
        }
        Impl::Rust => {
            let inc = run_root.join("include");
            let libs = rust_libs(cfg, &inc)?;
            (inc, libs)
        }
    };
    let mut deps: Vec<PathBuf> = libs.clone();
    deps.push(include.join("pnglibconf.h"));
    let jobs_v: Vec<(&str, &str)> = PROGRAMS.to_vec();
    let results = par_map(jobs_v, jobs, |(prog, srcrel)| -> Result<()> {
        let out = bin.join(prog);
        let src = lp.join(srcrel);
        let mut inputs: Vec<&Path> = deps.iter().map(|p| p.as_path()).collect();
        inputs.push(&src);
        if !force && !stale(&out, &inputs) {
            return Ok(());
        }
        let mut a: Vec<String> = s(&["-O2", "-w", "-std=gnu11", "-ffp-contract=off"]);
        a.push(format!("-I{}", include.display()));
        a.push(src.display().to_string());
        a.push("-o".into());
        a.push(out.display().to_string());
        a.push("-Wl,--start-group".into());
        a.extend(libs.iter().map(|l| l.display().to_string()));
        a.push("-Wl,--end-group".into());
        a.extend(s(&["-lm", "-lpthread", "-ldl"]));
        match gcc(&a) {
            Ok(()) => Ok(()),
            Err(e) if e.contains("multiple definition") => {
                eprintln!("note: {prog}: duplicate symbols between the two Rust staticlibs, retrying with --allow-multiple-definition");
                a.push("-Wl,--allow-multiple-definition".into());
                gcc(&a)
            }
            Err(e) => Err(e),
        }
    });
    for r in results {
        r?;
    }
    Ok(Built { bin, run_root })
}

// ---------------------------------------------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Outcome {
    name: String,
    pass: bool,
    status: String,
    secs: f64,
}

struct Exec {
    code: Option<i32>,
    timed_out: bool,
}

fn run_prog(
    bin: &Path,
    args: &[String],
    cwd: &Path,
    out: &Path,
    err: &Path,
    timeout: Duration,
    append: bool,
) -> Result<Exec> {
    let open = |p: &Path| {
        fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(p)
            .ctx(format!("open {}", p.display()))
    };
    let mut child = Command::new(bin)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(open(out)?))
        .stderr(Stdio::from(open(err)?))
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    let start = Instant::now();
    loop {
        match child.try_wait().ctx("wait")? {
            Some(st) => {
                return Ok(Exec {
                    code: st.code(),
                    timed_out: false,
                })
            }
            None if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(Exec {
                    code: None,
                    timed_out: true,
                });
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn safe_name(n: &str) -> String {
    n.replace([':', '/'], "_")
}

fn out_paths(run_root: &Path, name: &str) -> (PathBuf, PathBuf) {
    let d = run_root.join("out");
    (
        d.join(format!("{}.stdout", safe_name(name))),
        d.join(format!("{}.stderr", safe_name(name))),
    )
}

fn describe(e: &Exec) -> String {
    if e.timed_out {
        "timeout".to_string()
    } else {
        match e.code {
            Some(c) => format!("exit {c}"),
            None => "killed by signal".to_string(),
        }
    }
}

fn run_test(t: &Test, b: &Built, src: &Path, timeout: Duration) -> Result<Outcome> {
    let work = b.run_root.join("work").join(safe_name(&t.name));
    if work.exists() {
        fs::remove_dir_all(&work).ctx("clean work dir")?;
    }
    fs::create_dir_all(&work).ctx("mkdir work dir")?;
    fs::create_dir_all(b.run_root.join("out")).ctx("mkdir out")?;
    let (so, se) = out_paths(&b.run_root, &t.name);
    let started = Instant::now();
    let (pass, status) = match t.kind {
        Kind::Prog => {
            let e = run_prog(
                &b.bin.join(t.prog),
                &t.args(),
                &work,
                &so,
                &se,
                timeout,
                false,
            )?;
            (e.code == Some(0), describe(&e))
        }
        Kind::PngtestAll => {
            let bin = b.bin.join("pngtest");
            let mut failed = Vec::new();
            fs::write(&so, "").ctx("init stdout")?;
            fs::write(&se, "").ctx("init stderr")?;
            for (i, (args, expect)) in pngtest_all_steps(src)?.into_iter().enumerate() {
                let (tso, tse) = (
                    work.join(format!("step{i}.stdout")),
                    work.join(format!("step{i}.stderr")),
                );
                let e = run_prog(&bin, &args, &work, &tso, &tse, timeout, false)?;
                let stdout = fs::read_to_string(&tso).unwrap_or_default();
                let stderr = fs::read_to_string(&tse).unwrap_or_default();
                let append = |p: &Path, text: &str| -> Result<()> {
                    use std::io::Write;
                    let mut f = fs::OpenOptions::new().append(true).open(p).ctx("append")?;
                    f.write_all(text.as_bytes()).ctx("append")
                };
                let hdr = format!(
                    "=============== pngtest {} ====================\n",
                    args.join(" ")
                );
                append(&so, &(hdr.clone() + &stdout))?;
                append(&se, &(hdr + &stderr))?;
                let last = args.last().cloned().unwrap_or_default();
                if expect.is_empty() {
                    // TEST(): any status other than 0 fails (77 is a skip, which also counts as a failure here)
                    if e.code != Some(0) {
                        failed.push(format!("{} -> {}", last, describe(&e)));
                    }
                } else {
                    let skipped = stdout.contains("TEST SKIPPED") || e.code == Some(77);
                    for needle in expect {
                        if !skipped && !stdout.lines().any(|l| l.contains(needle)) {
                            failed.push(format!("{last}: missing report \"{needle}\""));
                        }
                    }
                    if e.timed_out {
                        failed.push(format!("{last}: timeout"));
                    }
                }
            }
            if !failed.is_empty() {
                let msg = failed.join("\n") + "\n";
                use std::io::Write;
                let mut f = fs::OpenOptions::new()
                    .append(true)
                    .open(&se)
                    .ctx("append")?;
                f.write_all(msg.as_bytes()).ctx("append")?;
            }
            (
                failed.is_empty(),
                if failed.is_empty() {
                    "exit 0".into()
                } else {
                    format!("{} step(s) failed", failed.len())
                },
            )
        }
    };
    Ok(Outcome {
        name: t.name.clone(),
        pass,
        status,
        secs: started.elapsed().as_secs_f64(),
    })
}

fn tail_lines(run_root: &Path, name: &str, n: usize) -> String {
    let (so, se) = out_paths(run_root, name);
    let mut text = String::new();
    for p in [so, se] {
        text.push_str(&fs::read_to_string(&p).map(|s| s).unwrap_or_default());
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| format!("      | {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_all(
    tests: &[Test],
    b: &Built,
    src: &Path,
    jobs: usize,
    timeout: Duration,
    label: &str,
    verbose: bool,
) -> Result<Vec<Outcome>> {
    let print_lock = Mutex::new(());
    let res = par_map(tests.to_vec(), jobs, |t| {
        let r = run_test(&t, b, src, timeout);
        let _g = print_lock.lock().expect("print lock");
        match &r {
            Ok(o) => {
                println!(
                    "{} {:<44} {:>7.1}s  {}",
                    if o.pass { "PASS" } else { "FAIL" },
                    format!("[{label}] {}", o.name),
                    o.secs,
                    o.status
                );
                if !o.pass || verbose {
                    println!("{}", tail_lines(&b.run_root, &o.name, 12));
                }
            }
            Err(e) => println!("ERROR [{label}] {}: {e}", t.name),
        }
        r
    });
    res.into_iter().collect()
}

fn read_results(run_root: &Path) -> BTreeMap<String, bool> {
    let mut m = BTreeMap::new();
    if let Ok(t) = fs::read_to_string(run_root.join("results.tsv")) {
        for l in t.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() >= 2 {
                m.insert(f[0].to_string(), f[1] == "PASS");
            }
        }
    }
    m
}

fn write_results(run_root: &Path, outcomes: &[Outcome]) -> Result<()> {
    let mut m: BTreeMap<String, (bool, String, f64)> = BTreeMap::new();
    if let Ok(t) = fs::read_to_string(run_root.join("results.tsv")) {
        for l in t.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() >= 4 {
                m.insert(
                    f[0].to_string(),
                    (
                        f[1] == "PASS",
                        f[2].to_string(),
                        f[3].parse().unwrap_or(0.0),
                    ),
                );
            }
        }
    }
    for o in outcomes {
        m.insert(o.name.clone(), (o.pass, o.status.clone(), o.secs));
    }
    let text: String = m
        .iter()
        .map(|(k, (p, st, sec))| {
            format!(
                "{k}\t{}\t{st}\t{sec:.1}\n",
                if *p { "PASS" } else { "FAIL" }
            )
        })
        .collect();
    fs::write(run_root.join("results.tsv"), text).ctx("write results.tsv")
}

// ---------------------------------------------------------------------------------------------------------------
// Output comparison
// ---------------------------------------------------------------------------------------------------------------

/// Replaces everything that legitimately differs between two runs (paths, timings) by placeholders.
fn normalise(text: &str, run_root: &Path, name: &str, src: &Path) -> String {
    let work = run_root
        .join("work")
        .join(safe_name(name))
        .display()
        .to_string();
    let bin = run_root.join("bin").display().to_string();
    let mut t = text.replace(&work, "<WORK>");
    t = t
        .replace(&bin, "<BIN>")
        .replace(&src.display().to_string(), "<SRC>");
    t.lines().map(normalise_line).collect::<Vec<_>>().join("\n")
}

fn normalise_line(l: &str) -> String {
    // pngtest: " CPU time used = 0.012 seconds (...)" / pngvalid and pngimage timing, if any
    if let Some(i) = l.find("CPU time used = ") {
        return format!("{}CPU time used = <T>", &l[..i]);
    }
    l.to_string()
}

fn first_diffs(a: &str, b: &str, max: usize) -> Vec<String> {
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let mut v = Vec::new();
    for i in 0..la.len().max(lb.len()) {
        let (x, y) = (la.get(i).copied(), lb.get(i).copied());
        if x != y {
            v.push(format!(
                "      line {}: C    {:?}",
                i + 1,
                x.unwrap_or("<missing>")
            ));
            v.push(format!(
                "      line {}: Rust {:?}",
                i + 1,
                y.unwrap_or("<missing>")
            ));
            if v.len() >= max * 2 {
                break;
            }
        }
    }
    v
}

// ---------------------------------------------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------------------------------------------

const HELP: &str = "usage: cargo xtask upstream-tests [options] [filter...]

  --impl rust|c      library the C test programs link (default rust; c = the original C baseline)
  --full-config      use the full-feature pnglibconf.h (include/full) instead of the default prebuilt one
  --simd             C baseline: the build with architecture SIMD code (scalar otherwise)
  --compare          run both implementations and diff stdout/stderr test by test (paths/timings normalised)
  --suite S          cmake (the 37 ctest tests), autotools (the extra tests/ scripts), all (default)
  --jobs N           parallel tests / compile jobs (default $XTASK_JOBS or 4)
  --timeout SECS     per-test (per-step for pngtest-all) timeout, default 1500
  --rebuild-baseline run the C baseline again even if cached results exist
  --force            relink the test programs
  --verbose          print each test's output tail even when it passes
  filter...          run only tests whose name contains one of the strings";

pub fn run_cmd(args: &[String]) -> Result<()> {
    let mut imp = Impl::Rust;
    let mut full = false;
    let mut simd = false;
    let mut compare = false;
    let mut suite = "all".to_string();
    let mut jobs = default_jobs();
    let mut timeout = 1500u64;
    let mut rebase = false;
    let mut force = false;
    let mut verbose = false;
    let mut filters: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |what: &str| -> Result<String> {
            it.next().cloned().ok_or(format!("{what} needs a value"))
        };
        match a.as_str() {
            "--impl" => {
                imp = match val("--impl")?.as_str() {
                    "rust" => Impl::Rust,
                    "c" => Impl::C,
                    o => return Err(format!("--impl must be rust or c (got {o})")),
                }
            }
            "--full-config" => full = true,
            "--simd" => simd = true,
            "--compare" => compare = true,
            "--suite" => suite = val("--suite")?,
            "--jobs" | "-j" => {
                jobs = val("--jobs")?
                    .parse()
                    .map_err(|_| "--jobs needs a number")?
            }
            "--timeout" => {
                timeout = val("--timeout")?
                    .parse()
                    .map_err(|_| "--timeout needs a number")?
            }
            "--rebuild-baseline" => rebase = true,
            "--force" => force = true,
            "--verbose" | "-v" => verbose = true,
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            o if o.starts_with("--") => {
                return Err(format!("upstream-tests: unknown option {o}\n{HELP}"))
            }
            o => filters.push(o.to_string()),
        }
    }
    let src = oracle_libpng()?;
    let tests = select_tests(&src, &suite, &filters)?;
    let timeout = Duration::from_secs(timeout);
    let cfg = Cfg { full, simd };
    // The Rust impl is scalar/simd as built by rs-libpng (feature `simd`); `--simd` selects the C counterpart.
    let m = tests.len();

    if compare {
        return compare_impls(&tests, cfg, jobs, timeout, force, &src, verbose);
    }

    // baseline
    let cb = build_programs(Impl::C, cfg, jobs, force)?;
    let cached = read_results(&cb.run_root);
    let need: Vec<Test> = if rebase || imp == Impl::C {
        tests.clone()
    } else {
        tests
            .iter()
            .filter(|t| !cached.contains_key(&t.name))
            .cloned()
            .collect()
    };
    let main_label = imp.name();
    let (main_built, main_out) = if imp == Impl::C {
        let o = run_all(&need, &cb, &src, jobs, timeout, "c", verbose)?;
        write_results(&cb.run_root, &o)?;
        (cb, o)
    } else {
        // Rust first, then the baseline subset still missing.
        let rb = build_programs(Impl::Rust, cfg, jobs, force)
            .map_err(|e| format!("impl=rust unavailable: {e}"))?;
        let o = run_all(&tests, &rb, &src, jobs, timeout, main_label, verbose)?;
        write_results(&rb.run_root, &o)?;
        if !need.is_empty() {
            println!(
                "-- running the C baseline for {} test(s) not cached --",
                need.len()
            );
            let bo = run_all(&need, &cb, &src, jobs, timeout, "c", false)?;
            write_results(&cb.run_root, &bo)?;
        }
        (rb, o)
    };
    let _ = main_built;
    let n = main_out.iter().filter(|o| o.pass).count();
    let base = read_results(
        &Built {
            bin: PathBuf::new(),
            run_root: root()
                .join("target/upstream-tests")
                .join(format!("c-{}", cfg.name())),
        }
        .run_root,
    );
    let n0 = tests
        .iter()
        .filter(|t| base.get(&t.name).copied().unwrap_or(false))
        .count();
    let failing: Vec<&str> = main_out
        .iter()
        .filter(|o| !o.pass)
        .map(|o| o.name.as_str())
        .collect();
    println!(
        "upstream-tests: {n}/{m} passed (impl={}; baseline C: {n0}/{m})",
        imp.name()
    );
    if !failing.is_empty() {
        println!("failing: {}", failing.join(" "));
        return Err(String::new());
    }
    Ok(())
}

fn compare_impls(
    tests: &[Test],
    cfg: Cfg,
    jobs: usize,
    timeout: Duration,
    force: bool,
    src: &Path,
    verbose: bool,
) -> Result<()> {
    let cb = build_programs(Impl::C, cfg, jobs, force)?;
    let rb = build_programs(Impl::Rust, cfg, jobs, force)
        .map_err(|e| format!("impl=rust unavailable: {e}"))?;
    let co = run_all(tests, &cb, src, jobs, timeout, "c", verbose)?;
    write_results(&cb.run_root, &co)?;
    let ro = run_all(tests, &rb, src, jobs, timeout, "rust", verbose)?;
    write_results(&rb.run_root, &ro)?;
    let mut same = 0;
    for (t, (c, r)) in tests.iter().zip(co.iter().zip(&ro)) {
        let mut problems: Vec<String> = Vec::new();
        if c.pass != r.pass || c.status != r.status {
            problems.push(format!("      status: C {} / Rust {}", c.status, r.status));
        }
        let (cso, cse) = out_paths(&cb.run_root, &t.name);
        let (rso, rse) = out_paths(&rb.run_root, &t.name);
        for (what, cp, rp) in [("stdout", cso, rso), ("stderr", cse, rse)] {
            let a = normalise(
                &fs::read_to_string(&cp).unwrap_or_default(),
                &cb.run_root,
                &t.name,
                src,
            );
            let b = normalise(
                &fs::read_to_string(&rp).unwrap_or_default(),
                &rb.run_root,
                &t.name,
                src,
            );
            if a != b {
                problems.push(format!("    {what} differs:"));
                problems.extend(first_diffs(&a, &b, 5));
            }
        }
        if problems.is_empty() {
            same += 1;
            println!("SAME {}", t.name);
        } else {
            println!("DIFF {}", t.name);
            for p in problems {
                println!("{p}");
            }
        }
    }
    let m = tests.len();
    let (nc, nr) = (
        co.iter().filter(|o| o.pass).count(),
        ro.iter().filter(|o| o.pass).count(),
    );
    println!("upstream-tests --compare: {same}/{m} tests with identical normalised output; passed: Rust {nr}/{m}, C {nc}/{m}");
    if same == m && nr == m {
        Ok(())
    } else {
        Err(String::new())
    }
}
