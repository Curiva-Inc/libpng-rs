//! Differential tests of the C ABI setters (`info_set.rs`, `transforms.rs`): the C programs under `tests/c` are
//! compiled once against the ORIGINAL C libpng (`oracle/libpng` + `oracle/zlib`, built with `cc`) and once against
//! this crate's `libpng_capi.a`, both with the same `png.h` / `pnglibconf.h`.  Their stdout (values, warning and
//! error texts, longjmp markers) and stderr must be byte-identical and the exit status 0.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn oracle_dir() -> PathBuf {
    if let Ok(d) = std::env::var("LIBPNG_RS_ORACLE") {
        return PathBuf::from(d);
    }
    let local = manifest().join("../../oracle");
    if local.join("libpng/png.c").exists() {
        return local;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("curiva/libpng-rs/oracle")
}

fn run_ok(cmd: &mut Command, what: &str) {
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("{what}: cannot run: {e}"));
    assert!(
        out.status.success(),
        "{what} failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Libs {
    work: PathBuf,
    c_lib: PathBuf,
    rs_lib: PathBuf,
    oracle: PathBuf,
}

/// Builds the oracle static library from the C sources.
fn build_c_lib(oracle: &Path, work: &Path) -> PathBuf {
    let lib = work.join("libpng_c.a");
    let objdir = work.join("obj");
    std::fs::create_dir_all(&objdir).unwrap();
    // The same pnglibconf.h as the Rust port's default headers.
    std::fs::copy(
        manifest().join("include/default/pnglibconf.h"),
        objdir.join("pnglibconf.h"),
    )
    .unwrap();
    let mut objs = Vec::new();
    let srcs: Vec<(PathBuf, String)> = [
        "png", "pngerror", "pngget", "pngmem", "pngpread", "pngread", "pngrio", "pngrtran",
        "pngrutil", "pngset", "pngtrans", "pngwio", "pngwrite", "pngwtran", "pngwutil",
    ]
    .iter()
    .map(|f| {
        (
            oracle.join("libpng").join(format!("{f}.c")),
            format!("png_{f}.o"),
        )
    })
    .chain(
        [
            "adler32", "compress", "crc32", "deflate", "infback", "inffast", "inflate", "inftrees",
            "trees", "uncompr", "zutil",
        ]
        .iter()
        .map(|f| {
            (
                oracle.join("zlib").join(format!("{f}.c")),
                format!("z_{f}.o"),
            )
        }),
    )
    .collect();
    let handles: Vec<_> = srcs
        .into_iter()
        .map(|(src, obj)| {
            let o = objdir.join(&obj);
            let inc_conf = objdir.clone();
            let inc_png = oracle.join("libpng");
            let inc_z = oracle.join("zlib");
            objs.push(o.clone());
            std::thread::spawn(move || {
                run_ok(
                    Command::new("cc")
                        .args(["-O1", "-w", "-DPNG_ARM_NEON_OPT=0", "-c"])
                        .arg(format!("-I{}", inc_conf.display()))
                        .arg(format!("-I{}", inc_png.display()))
                        .arg(format!("-I{}", inc_z.display()))
                        .arg("-o")
                        .arg(&o)
                        .arg(&src),
                    &format!("cc {}", src.display()),
                );
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let tmp = work.join("libpng_c.a.tmp");
    let _ = std::fs::remove_file(&tmp);
    run_ok(Command::new("ar").arg("rcs").arg(&tmp).args(&objs), "ar");
    std::fs::rename(&tmp, &lib).unwrap();
    lib
}

/// Builds `libpng_capi.a` (debug) with a nested cargo in the same target directory.
fn build_rs_lib(target_dir: &Path) -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    run_ok(
        Command::new(cargo)
            .args(["build", "-p", "png-capi", "--lib", "-j4", "--target-dir"])
            .arg(target_dir)
            .current_dir(manifest()),
        "cargo build -p png-capi",
    );
    let lib = target_dir.join("debug/libpng_capi.a");
    assert!(lib.exists(), "staticlib not built: {}", lib.display());
    lib
}

fn libs() -> &'static Libs {
    static L: OnceLock<Libs> = OnceLock::new();
    L.get_or_init(|| {
        let oracle = oracle_dir();
        assert!(
            oracle.join("libpng/png.c").exists(),
            "oracle sources not found at {}",
            oracle.display()
        );
        let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let target_dir = tmp.parent().unwrap().to_path_buf();
        let work = tmp.join("capi-set");
        std::fs::create_dir_all(&work).unwrap();
        let c_lib = build_c_lib(&oracle, &work);
        let rs_lib = build_rs_lib(&target_dir);
        Libs {
            work,
            c_lib,
            rs_lib,
            oracle,
        }
    })
}

struct Run {
    status: i32,
    stdout: String,
    stderr: String,
}

/// Compiles `tests/c/<prog>.c` against the C original (`rust == false`) or the Rust port and runs it.
fn run_prog(prog: &str, rust: bool) -> Run {
    let l = libs();
    let exe = l
        .work
        .join(format!("{prog}.{}", if rust { "rs" } else { "c" }));
    let src = manifest().join(format!("tests/c/{prog}.c"));
    let mut cmd = Command::new("cc");
    cmd.args([
        "-O0",
        "-g",
        "-Wall",
        "-Wno-unused-function",
        "-Wno-deprecated-declarations",
        "-o",
    ])
    .arg(&exe);
    cmd.arg(format!("-I{}", manifest().join("tests/c").display()));
    if rust {
        cmd.arg(format!(
            "-I{}",
            manifest().join("include/default").display()
        ));
        cmd.arg(&src).arg(&l.rs_lib);
        cmd.args(["-lm", "-lpthread", "-ldl"]);
    } else {
        cmd.arg(format!("-I{}", l.work.join("obj").display()));
        cmd.arg(format!("-I{}", l.oracle.join("libpng").display()));
        cmd.arg(&src).arg(&l.c_lib);
        cmd.arg("-lm");
    }
    run_ok(
        &mut cmd,
        &format!("cc {prog} ({})", if rust { "rust" } else { "oracle" }),
    );
    let out = Command::new(&exe).output().expect("run");
    Run {
        status: out.status.code().unwrap_or(
            -1000 - std::os::unix::process::ExitStatusExt::signal(&out.status).unwrap_or(0),
        ),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn first_diff(a: &str, b: &str) -> String {
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    for i in 0..la.len().max(lb.len()) {
        let (x, y) = (la.get(i).copied(), lb.get(i).copied());
        if x != y {
            let ctx: Vec<&str> = la[i.saturating_sub(6)..i.min(la.len())].to_vec();
            return format!(
                "line {}:\n  oracle: {:?}\n  rust:   {:?}\n  preceding oracle lines:\n    {}",
                i + 1,
                x,
                y,
                ctx.join("\n    ")
            );
        }
    }
    String::new()
}

/// The two runs must agree exactly; `min_lines` guards against both producing nothing.
fn differential(prog: &str, min_lines: usize) {
    let c = run_prog(prog, false);
    let r = run_prog(prog, true);
    assert_eq!(
        c.status, 0,
        "{prog}: oracle exit status; stderr:\n{}",
        c.stderr
    );
    assert!(
        c.stdout.trim_end().ends_with("DONE"),
        "{prog}: oracle output incomplete:\n{}",
        c.stdout
    );
    assert!(
        c.stdout.lines().count() >= min_lines,
        "{prog}: oracle produced only {} lines",
        c.stdout.lines().count()
    );
    assert_eq!(
        r.status,
        0,
        "{prog}: rust exit status; stdout tail:\n{}\nstderr:\n{}",
        r.stdout
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .join("\n"),
        r.stderr
    );
    assert!(
        r.stdout == c.stdout,
        "{prog}: stdout differs at {}",
        first_diff(&c.stdout, &r.stdout)
    );
    assert!(
        r.stderr == c.stderr,
        "{prog}: stderr differs at {}",
        first_diff(&c.stderr, &r.stderr)
    );
}

#[test]
fn set_get_roundtrips_match_c() {
    differential("set_get", 800);
}

#[test]
fn transform_setters_match_c() {
    differential("transforms", 150);
}

#[test]
fn transforms_and_chunk_setters_on_real_reads_and_writes_match_c() {
    differential("transforms_rw", 1500);
}
