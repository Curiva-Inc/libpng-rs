//! Shared helpers of the progs-c differential tests: build the ORIGINAL C programs of `contrib/libtests` with gcc
//! against the C oracle libraries (`cargo xtask build-oracle-c`, flavour `default`) into `target/progs-c/`, run C and
//! Rust programs and compare stdout / stderr / exit status / output files.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// Repository root (the worktree root).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// `oracle/libpng` (the pinned C original; shared through the main checkout).
pub fn oracle_src() -> PathBuf {
    root().join("oracle/libpng")
}

/// `$CARGO_TARGET_DIR` or `<root>/target`.
pub fn target_dir() -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(d) => PathBuf::from(d),
        None => root().join("target"),
    }
}

static BUILD_LOCK: Mutex<()> = Mutex::new(());

/// The C oracle build of flavour `default` (include dir, libpng.a, libz.a); builds it with xtask when missing.
pub fn oracle_c() -> (PathBuf, PathBuf, PathBuf) {
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = target_dir().join("oracle-c/default");
    let inc = d.join("include");
    let png = d.join("lib/libpng.a");
    let z = d.join("lib/libz.a");
    if !png.exists() || !z.exists() || !inc.join("png.h").exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = Command::new(cargo)
            .args(["xtask", "build-oracle-c", "default"])
            .current_dir(root())
            .status()
            .expect("run cargo xtask build-oracle-c");
        assert!(st.success(), "cargo xtask build-oracle-c failed");
    }
    (inc, png, z)
}

/// Compile `oracle/libpng/contrib/libtests/<name>.c` unchanged (freestanding header mode) into
/// `target/progs-c/<name>` and return the path.  `-ffp-contract=off` keeps the floating point arithmetic of the C
/// programs the plain IEEE double arithmetic that the Rust ports perform (no fused multiply-add).
pub fn build_c(name: &str) -> PathBuf {
    build_c_patched(name, &[])
}

/// As [`build_c`], but applies exact-text replacements to a copy of the source first (used only for the one-line
/// syntax error of the pinned `makepng.c`, see `makepng_diff.rs`).  Each replacement must match exactly once.
pub fn build_c_patched(name: &str, patches: &[(&str, &str)]) -> PathBuf {
    let (inc, png, z) = oracle_c();
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let outdir = target_dir().join("progs-c");
    std::fs::create_dir_all(&outdir).unwrap();
    let out = outdir.join(name);
    let mut src = oracle_src()
        .join("contrib/libtests")
        .join(format!("{name}.c"));
    if !patches.is_empty() {
        let mut text = std::fs::read_to_string(&src).unwrap();
        for (from, to) in patches {
            assert_eq!(
                text.matches(from).count(),
                1,
                "patch text must match exactly once: {from}"
            );
            text = text.replace(from, to);
        }
        let psrc = outdir.join(format!("{name}-patched.c"));
        std::fs::write(&psrc, text).unwrap();
        src = psrc;
    }
    let newer = match (std::fs::metadata(&out), std::fs::metadata(&png)) {
        (Ok(o), Ok(p)) => o.modified().unwrap() > p.modified().unwrap(),
        _ => false,
    };
    if !newer {
        let tmp = outdir.join(format!("{name}.{}.tmp", std::process::id()));
        let o = Command::new("gcc")
            .args([
                "-O2",
                "-ffp-contract=off",
                "-DPNG_FREESTANDING_TESTS",
                "-w",
                "-I",
            ])
            .arg(&inc)
            .arg("-o")
            .arg(&tmp)
            .arg(&src)
            .arg(&png)
            .arg(&z)
            .arg("-lm")
            .output()
            .expect("run gcc");
        assert!(
            o.status.success(),
            "gcc {name}.c failed:\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
        std::fs::rename(&tmp, &out).unwrap();
    }
    out
}

/// A finished child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Out {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
}

/// Run `prog args` (cwd `cwd`) feeding `stdin`; collect everything.
pub fn run(prog: &Path, args: &[String], stdin: &[u8], cwd: &Path) -> Out {
    let mut child = Command::new(prog)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", prog.display()));
    let mut si = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let o = child.wait_with_output().unwrap();
    let _ = w.join();
    Out {
        stdout: o.stdout,
        stderr: o.stderr,
        code: o.status.code(),
    }
}

/// Output and left-behind files of one program run.
pub type RunResult = (Out, BTreeMap<String, Vec<u8>>);

/// Run the C program and the Rust program in two fresh scratch directories (so that output files can be compared),
/// with `args` given by `mk(dir)` (the arguments may mention the scratch directory); returns both results and both
/// directories' file contents (name -> bytes).
pub fn run_pair(
    c_prog: &Path,
    rust_prog: &Path,
    tag: &str,
    stdin: &[u8],
    mk: &dyn Fn(&Path) -> Vec<String>,
) -> (RunResult, RunResult) {
    let base = target_dir().join("progs-c-scratch");
    let mut res = Vec::new();
    for (side, prog) in [("c", c_prog), ("rs", rust_prog)] {
        let dir = base.join(format!("{tag}-{side}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let args = mk(&dir);
        let o = run(prog, &args, stdin, &dir);
        let files = read_dir_files(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        res.push((o, files));
    }
    let b = res.pop().unwrap();
    let a = res.pop().unwrap();
    (a, b)
}

pub fn read_dir_files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut m = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                m.insert(
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap(),
                );
            }
        }
    }
    m
}

/// Read up to `n` bytes of a program's stdout, then kill it (a process this test started).
pub fn read_prefix(prog: &Path, n: usize) -> Vec<u8> {
    let mut child = Command::new(prog)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut so = child.stdout.take().unwrap();
    let mut buf = vec![0u8; n];
    so.read_exact(&mut buf).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    buf
}

/// All `*.png` files under the given directories (non-recursive), sorted.
pub fn png_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "png") {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    v
}

/// The corpora: contrib/testpngs, contrib/pngsuite (+ its `crashers`), contrib/testpngs/crashers/badpal and pngtest.png.
pub fn corpus() -> Vec<PathBuf> {
    let s = oracle_src();
    let mut dirs = vec![
        s.join("contrib/testpngs"),
        s.join("contrib/pngsuite"),
        s.join("contrib/testpngs/crashers"),
        s.join("contrib/testpngs/badpal"),
        s.join("contrib/pngsuite/interlaced"),
    ];
    dirs.retain(|d| d.is_dir());
    let mut v = png_files(&dirs);
    v.push(s.join("pngtest.png"));
    v
}

/// The Rust binary built by cargo for this test run, e.g. `rust_bin!("pngstest")`.
#[macro_export]
macro_rules! rust_bin {
    ($name:literal) => {
        std::path::PathBuf::from(env!(concat!("CARGO_BIN_EXE_", $name)))
    };
}
