//! Shared helpers of the `toolsc` differential tests: locate the pinned C oracle, build the original C programs
//! against the oracle libraries into `target/tools-c`, run programs and compare their observable behaviour.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// `<oracle>/libpng` (same lookup as xtask: env override, this checkout, else the main checkout).
pub fn oracle_libpng() -> PathBuf {
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p).join("libpng");
    }
    let here = root().join("oracle/libpng");
    if here.join("png.h").is_file() {
        return here;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(root())
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .expect("git");
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let main = common.parent().unwrap().join("oracle/libpng");
    assert!(
        main.join("png.h").is_file(),
        "oracle missing: run `cargo xtask fetch-oracle`"
    );
    main
}

static BUILD_LOCK: Mutex<()> = Mutex::new(());

/// `(include dir, libpng.a, libz.a)` of the original C libpng + zlib, built on demand with `cargo xtask build-oracle-c`.
pub fn oracle_c() -> (PathBuf, PathBuf, PathBuf) {
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root().join("target"), PathBuf::from)
        .join("oracle-c/default");
    let (inc, lp, lz) = (
        base.join("include"),
        base.join("lib/libpng.a"),
        base.join("lib/libz.a"),
    );
    if !(lp.is_file() && lz.is_file() && inc.join("png.h").is_file()) {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = Command::new(cargo)
            .current_dir(root())
            .args(["xtask", "build-oracle-c", "--jobs", "4", "default"])
            .status()
            .expect("cargo xtask");
        assert!(st.success(), "build-oracle-c failed");
    }
    (inc, lp, lz)
}

/// One C source to compile: a file of the oracle with optional textual repairs (`(from, to)`, each must match).
pub struct Src {
    pub file: &'static str,
    pub patches: Vec<(&'static str, &'static str)>,
}

pub fn src(file: &'static str) -> Src {
    Src {
        file,
        patches: vec![],
    }
}

pub fn src_patched(file: &'static str, patches: Vec<(&'static str, &'static str)>) -> Src {
    Src { file, patches }
}

fn newer_than(out: &Path, inputs: &[PathBuf]) -> bool {
    let Ok(m) = fs::metadata(out).and_then(|m| m.modified()) else {
        return false;
    };
    inputs.iter().all(|i| {
        fs::metadata(i)
            .and_then(|x| x.modified())
            .map(|t| t <= m)
            .unwrap_or(false)
    })
}

/// Compiles C (or C++ when a source ends in `.cc`/`.cpp`) sources of `<oracle>/libpng/<dir>` linked against the
/// oracle libpng/zlib; returns the executable `target/tools-c/<name>`.
/// `extra_inc`: extra `-I` dirs, `extra_files`: additional (non-oracle) sources, `libs`: extra linker args.
pub fn build_c(
    name: &str,
    dir: &str,
    srcs: &[Src],
    extra_inc: &[PathBuf],
    extra_files: &[PathBuf],
    cflags: &[&str],
    libs: &[&str],
) -> PathBuf {
    let (inc, lp, lz) = oracle_c();
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let outdir = root().join("target/tools-c");
    fs::create_dir_all(outdir.join("src")).unwrap();
    let out = outdir.join(name);
    let odir = oracle_libpng().join(dir);
    let mut files: Vec<PathBuf> = vec![];
    let mut inputs: Vec<PathBuf> = vec![lp.clone(), lz.clone()];
    let mut cxx = false;
    for s in srcs {
        let orig = odir.join(s.file);
        inputs.push(orig.clone());
        if s.file.ends_with(".cc") || s.file.ends_with(".cpp") {
            cxx = true;
        }
        if s.patches.is_empty() {
            files.push(orig);
        } else {
            let mut text = fs::read_to_string(&orig).unwrap();
            for (from, to) in &s.patches {
                assert!(
                    text.contains(from),
                    "patch target not found in {}: {from}",
                    s.file
                );
                text = text.replacen(from, to, 1);
            }
            let p = outdir.join("src").join(format!("{name}-{}", s.file));
            fs::write(&p, text).unwrap();
            files.push(p);
        }
    }
    for f in extra_files {
        inputs.push(f.clone());
        if f.extension().is_some_and(|e| e == "cc" || e == "cpp") {
            cxx = true;
        }
        files.push(f.clone());
    }
    // the C test programs include local headers: also depend on every header in the directory
    if let Ok(rd) = fs::read_dir(&odir) {
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "h") {
                inputs.push(e.path());
            }
        }
    }
    if newer_than(&out, &inputs) {
        return out;
    }
    let mut cmd = Command::new(if cxx { "g++" } else { "gcc" });
    cmd.args(["-O2", "-w", "-fno-strict-aliasing"]);
    cmd.args(cflags);
    cmd.arg(format!("-I{}", odir.display()));
    for i in extra_inc {
        cmd.arg(format!("-I{}", i.display()));
    }
    cmd.arg(format!("-I{}", inc.display()));
    cmd.args(&files);
    cmd.arg(&lp).arg(&lz).arg("-lm");
    cmd.args(libs);
    cmd.arg("-o").arg(&out);
    let o = cmd.output().expect("gcc");
    assert!(
        o.status.success(),
        "compiling {name} failed:\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Files in the working directory after the run: name -> contents.
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Runs `exe args` in `cwd` with `stdin`, captures everything and the files left in `cwd`.
pub fn run(exe: &Path, args: &[&str], stdin: Option<&[u8]>, cwd: &Path) -> Run {
    run_env(exe, args, stdin, cwd, &[])
}

/// Hard limits for every child the tests spawn: 3 GiB address space, 120 s CPU, 256 MiB per written file, no core
/// dumps (a runaway child must not be able to fill the shared disk or hang the run).
pub const LIMITS_SH: &str =
    "ulimit -v 3145728; ulimit -t 120; ulimit -f 262144; ulimit -c 0; exec \"$0\" \"$@\"";

/// Cap on captured stdout / stderr per child.
pub const OUTPUT_CAP: u64 = 64 << 20;

/// Reads at most [`OUTPUT_CAP`] bytes from `r`, then keeps draining (discarding) so the child is never blocked.
pub fn read_capped<R: std::io::Read + Send + 'static>(
    mut r: R,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::by_ref(&mut r)
            .take(OUTPUT_CAP)
            .read_to_end(&mut v);
        let _ = std::io::copy(&mut r, &mut std::io::sink());
        v
    })
}

pub fn run_env(
    exe: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
    cwd: &Path,
    env: &[(&str, &str)],
) -> Run {
    // address-space limit so that absurd allocations fail (malloc -> NULL) instead of exhausting the shared box
    let mut cmd = Command::new("sh");
    cmd.args(["-c", LIMITS_SH, exe.to_str().unwrap()]);
    cmd.args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", exe.display()));
    if let Some(data) = stdin {
        let mut si = child.stdin.take().unwrap();
        let d = data.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&d);
        });
    }
    let so = read_capped(child.stdout.take().unwrap());
    let se = read_capped(child.stderr.take().unwrap());
    let status = child.wait().unwrap();
    Run {
        code: status.code(),
        stdout: so.join().unwrap(),
        stderr: se.join().unwrap(),
        files: snapshot(cwd),
    }
}

pub fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut m = BTreeMap::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                m.insert(
                    e.file_name().to_string_lossy().into_owned(),
                    fs::read(e.path()).unwrap(),
                );
            }
        }
    }
    m
}

/// A fresh empty scratch directory `target/tools-c/work/<test>/<tag>-<pid>-<n>`, unique per call so parallel
/// tests sharing a `test` name never delete each other's working directory.
pub fn scratch(test: &str, tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = root()
        .join("target/tools-c/work")
        .join(test)
        .join(format!("{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Copies `files` (path, new name) into `dir`.
pub fn stage(dir: &Path, files: &[(&Path, &str)]) {
    for (src, name) in files {
        fs::copy(src, dir.join(name)).unwrap();
    }
}

/// All `*.png` files directly in `dir`, sorted.
pub fn pngs_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "png"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Describes where two runs differ (for assertion messages).
pub fn diff_runs(label: &str, c: &Run, r: &Run) -> Option<String> {
    let mut msg = String::new();
    if c.code != r.code {
        msg += &format!("exit status: C {:?} vs Rust {:?}\n", c.code, r.code);
    }
    if c.stdout != r.stdout {
        msg += &format!(
            "stdout differs (C {} bytes, Rust {} bytes)\n  C: {:?}\n  R: {:?}\n",
            c.stdout.len(),
            r.stdout.len(),
            String::from_utf8_lossy(&c.stdout[..c.stdout.len().min(200)]),
            String::from_utf8_lossy(&r.stdout[..r.stdout.len().min(200)])
        );
    }
    if c.stderr != r.stderr {
        msg += &format!(
            "stderr differs\n  C: {:?}\n  R: {:?}\n",
            String::from_utf8_lossy(&c.stderr[..c.stderr.len().min(600)]),
            String::from_utf8_lossy(&r.stderr[..r.stderr.len().min(600)])
        );
    }
    let names: std::collections::BTreeSet<&String> = c.files.keys().chain(r.files.keys()).collect();
    for n in names {
        match (c.files.get(n), r.files.get(n)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                msg += &format!(
                    "file {n} differs (C {} bytes, Rust {} bytes)\n",
                    a.len(),
                    b.len()
                )
            }
            (Some(_), None) => msg += &format!("file {n} only produced by C\n"),
            (None, Some(_)) => msg += &format!("file {n} only produced by Rust\n"),
            _ => {}
        }
    }
    if msg.is_empty() {
        None
    } else {
        Some(format!("[{label}]\n{msg}"))
    }
}
