//! Differential-test helpers for the `toolsb` tool ports: build the ORIGINAL C tool (gcc against the C oracle
//! libraries produced by `cargo xtask build-oracle-c`), run it and the Rust binary on the same inputs in separate
//! scratch directories, and compare stdout, stderr, exit status and every file left in the working directory.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// `$LIBPNG_RS_ORACLE`, else `<root>/oracle`, else the main checkout's `oracle/` (git common dir's parent).
pub fn oracle_dir() -> PathBuf {
    if let Ok(d) = std::env::var("LIBPNG_RS_ORACLE") {
        return PathBuf::from(d);
    }
    let root = workspace_root();
    if root.join("oracle/libpng").is_dir() {
        return root.join("oracle");
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(&root)
        .output()
        .expect("git");
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    common.parent().unwrap().join("oracle")
}

pub fn libpng_src() -> PathBuf {
    oracle_dir().join("libpng")
}

/// PngSuite files (valid), sorted.
pub fn pngsuite() -> Vec<PathBuf> {
    pngs_in(&libpng_src().join("contrib/pngsuite"))
}

/// contrib/testpngs files (valid), sorted.
pub fn testpngs() -> Vec<PathBuf> {
    pngs_in(&libpng_src().join("contrib/testpngs"))
}

pub fn pngs_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "png").unwrap_or(false))
        .collect();
    v.sort();
    v
}

fn target_dir() -> PathBuf {
    match std::env::var("CARGO_TARGET_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => workspace_root().join("target"),
    }
}

fn oracle_c_default() -> PathBuf {
    target_dir().join("oracle-c/default")
}

fn ensure_oracle_c() {
    let d = oracle_c_default();
    if d.join("lib/libpng.a").exists()
        && d.join("lib/libz.a").exists()
        && d.join("include/png.h").exists()
    {
        return;
    }
    let st = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "run",
            "-q",
            "-j4",
            "-p",
            "xtask",
            "--",
            "build-oracle-c",
            "default",
        ])
        .current_dir(workspace_root())
        .status()
        .expect("cargo xtask build-oracle-c");
    assert!(st.success(), "cargo xtask build-oracle-c failed");
}

/// Compile `contrib/tools/<name>.c` (once; rebuilt when the source is newer) into `target/tools-c/<name>`.
pub fn c_tool(name: &str) -> PathBuf {
    // Test threads share one pid, so the temp name below collides without this.
    static BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = BUILD.lock().unwrap_or_else(|e| e.into_inner());
    let out_dir = target_dir().join("tools-c");
    fs::create_dir_all(&out_dir).unwrap();
    let out = out_dir.join(name);
    let src = libpng_src().join(format!("contrib/tools/{name}.c"));
    let up_to_date = match (fs::metadata(&out), fs::metadata(&src)) {
        (Ok(o), Ok(s)) => o.modified().unwrap() >= s.modified().unwrap(),
        _ => false,
    };
    if up_to_date {
        return out;
    }
    ensure_oracle_c();
    let b = oracle_c_default();
    let tmp = out_dir.join(format!("{name}.{}.tmp", std::process::id()));
    let st = Command::new("gcc")
        .arg("-O2")
        .arg("-w")
        .arg(format!("-I{}", b.join("include").display()))
        .arg(format!("-I{}", src.parent().unwrap().display()))
        .arg("-o")
        .arg(&tmp)
        .arg(&src)
        .arg(b.join("lib/libpng.a"))
        .arg(b.join("lib/libz.a"))
        .arg("-lm")
        .status()
        .expect("gcc");
    assert!(st.success(), "gcc failed for {name}");
    fs::rename(&tmp, &out).unwrap();
    out
}

#[derive(Debug, PartialEq, Eq)]
pub struct Out {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: Option<i32>,
    pub signal: Option<i32>,
    pub files: BTreeMap<String, Vec<u8>>,
}

fn collect(dir: &Path, base: &Path, into: &mut BTreeMap<String, Vec<u8>>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect(&p, base, into);
            } else {
                into.insert(
                    p.strip_prefix(base).unwrap().display().to_string(),
                    fs::read(&p).unwrap_or_default(),
                );
            }
        }
    }
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub fn scratch(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = target_dir().join(format!("tmp-toolsb/{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Run `exe` as `argv[0] = prog` in `cwd`.
pub fn run_in(exe: &Path, prog: &str, args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> Out {
    use std::os::unix::process::ExitStatusExt;
    let mut cmd = Command::new(exe);
    cmd.arg0(prog).args(args).current_dir(cwd);
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", exe.display()));
    if let Some(data) = stdin {
        let mut si = child.stdin.take().unwrap();
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&data);
        });
    }
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut so, &mut v);
        v
    });
    let t2 = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut se, &mut v);
        v
    });
    // Our own child only: kill it when it runs unreasonably long.
    let t0 = std::time::Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if t0.elapsed() > std::time::Duration::from_secs(90) {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let o = std::process::Output {
        status,
        stdout: t1.join().unwrap(),
        stderr: t2.join().unwrap(),
    };
    let mut files = BTreeMap::new();
    collect(cwd, cwd, &mut files);
    Out {
        stdout: o.stdout,
        stderr: o.stderr,
        status: o.status.code(),
        signal: o.status.signal(),
        files,
    }
}

/// A test case: arguments, optional stdin, and a setup closure that prepares the working directory (identically
/// for the C and the Rust run).
pub struct Case<'a> {
    pub tool: &'a str,
    pub args: Vec<String>,
    pub stdin: Option<Vec<u8>>,
    pub setup: Option<&'a dyn Fn(&Path)>,
}

pub fn case<'a>(tool: &'a str, args: &[&str]) -> Case<'a> {
    Case {
        tool,
        args: args.iter().map(|s| s.to_string()).collect(),
        stdin: None,
        setup: None,
    }
}

pub fn rust_bin(tool: &str) -> PathBuf {
    // The integration tests of a package are built together with its binaries in the same profile.
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let bin = target_dir().join(profile).join(tool);
    assert!(bin.exists(), "{} not built", bin.display());
    bin
}

pub fn run_pair(c: &Case) -> (Out, Out) {
    let ctool = c_tool(c.tool);
    let rtool = rust_bin(c.tool);
    let base = scratch(c.tool);
    let (cd, rd) = (base.join("c"), base.join("r"));
    fs::create_dir_all(&cd).unwrap();
    fs::create_dir_all(&rd).unwrap();
    if let Some(s) = c.setup {
        s(&cd);
        s(&rd);
    }
    let co = run_in(&ctool, c.tool, &c.args, c.stdin.as_deref(), &cd);
    let ro = run_in(&rtool, c.tool, &c.args, c.stdin.as_deref(), &rd);
    let _ = fs::remove_dir_all(&base);
    (co, ro)
}

fn show(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    if s.len() > 600 {
        format!("{}...({} bytes)", &s[..600], b.len())
    } else {
        s.into_owned()
    }
}

/// Compare; returns a description of the first difference or None.
pub fn diff(c: &Out, r: &Out) -> Option<String> {
    if c.stdout != r.stdout {
        return Some(format!(
            "stdout differs\n C: {}\n R: {}",
            show(&c.stdout),
            show(&r.stdout)
        ));
    }
    if c.stderr != r.stderr {
        return Some(format!(
            "stderr differs\n C: {}\n R: {}",
            show(&c.stderr),
            show(&r.stderr)
        ));
    }
    if c.status != r.status || c.signal != r.signal {
        return Some(format!(
            "status differs: C {:?}/{:?} R {:?}/{:?}",
            c.status, c.signal, r.status, r.signal
        ));
    }
    if c.files.keys().ne(r.files.keys()) {
        return Some(format!(
            "file set differs: C {:?} R {:?}",
            c.files.keys().collect::<Vec<_>>(),
            r.files.keys().collect::<Vec<_>>()
        ));
    }
    for (k, v) in &c.files {
        if v != &r.files[k] {
            return Some(format!(
                "file {k} differs: C {} bytes, R {} bytes",
                v.len(),
                r.files[k].len()
            ));
        }
    }
    None
}

/// Run every case; panic listing all failures (a failing case is never skipped).
pub fn check_all(cases: Vec<Case>) {
    let mut fails = Vec::new();
    let n = cases.len();
    for c in &cases {
        let (co, ro) = run_pair(c);
        if let Some(d) = diff(&co, &ro) {
            fails.push(format!("{} {:?}: {d}", c.tool, c.args));
        }
    }
    if !fails.is_empty() {
        let shown = fails.len().min(10);
        panic!(
            "{} of {} cases differ; first {}:\n{}",
            fails.len(),
            n,
            shown,
            fails[..shown].join("\n---\n")
        );
    }
    eprintln!("{n} cases identical");
}

/// Deterministic xorshift for mutation tests.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
