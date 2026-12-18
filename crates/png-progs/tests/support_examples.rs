//! Test support for the `contrib/examples` / `example.c` differential tests: build the ORIGINAL C programs with gcc
//! against the C oracle libpng+zlib (`cargo xtask build-oracle-c`), run C and Rust on the same inputs in two scratch
//! directories, and compare stdout, stderr, exit status and every file the program leaves behind.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf()
}

fn main_checkout() -> PathBuf {
    let here = root();
    if let Ok(o) = Command::new("git")
        .arg("-C")
        .arg(&here)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .stderr(Stdio::null())
        .output()
    {
        if o.status.success() {
            let c = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim().to_string());
            if c.file_name().is_some_and(|n| n == ".git") {
                if let Some(p) = c.parent() {
                    return p.to_path_buf();
                }
            }
        }
    }
    here
}

/// `<oracle>/libpng` (the pinned C original: headers, contrib/, example.c ...).
pub fn oracle_libpng() -> PathBuf {
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p).join("libpng");
    }
    let here = root().join("oracle/libpng");
    if here.join("png.h").is_file() {
        return here;
    }
    main_checkout().join("oracle/libpng")
}

pub struct OracleC {
    pub include: PathBuf,
    pub libpng: PathBuf,
    pub libz: PathBuf,
}

/// The default-config C oracle libraries, built on first use by `cargo xtask build-oracle-c default`.
pub fn oracle_c() -> &'static OracleC {
    use std::sync::OnceLock;
    static O: OnceLock<OracleC> = OnceLock::new();
    O.get_or_init(|| {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root().join("target"), PathBuf::from)
            .join("oracle-c/default");
        let o = OracleC {
            include: base.join("include"),
            libpng: base.join("lib/libpng.a"),
            libz: base.join("lib/libz.a"),
        };
        if !o.libpng.is_file() || !o.libz.is_file() {
            let st = Command::new("cargo")
                .current_dir(root())
                .args(["xtask", "build-oracle-c", "default"])
                .status()
                .expect("run cargo xtask build-oracle-c");
            assert!(st.success(), "cargo xtask build-oracle-c default failed");
        }
        assert!(
            o.libpng.is_file() && o.libz.is_file(),
            "oracle-c libraries missing"
        );
        o
    })
}

static BUILD_LOCK: Mutex<()> = Mutex::new(());

/// Compile `sources` (absolute paths) with gcc against the oracle libs into `target/progs-c/<name>`; cached.
/// `include_dirs` come before the oracle include dir (so that a program's `"../../png.h"` can be satisfied by the
/// original tree).
pub fn build_c(name: &str, sources: &[PathBuf], extra: &[&str]) -> PathBuf {
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let o = oracle_c();
    let dir = root().join("target/progs-c");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(name);
    let newest_src = sources
        .iter()
        .filter_map(|s| std::fs::metadata(s).and_then(|m| m.modified()).ok())
        .max();
    let have = std::fs::metadata(&exe).and_then(|m| m.modified()).ok();
    if let (Some(h), Some(n)) = (have, newest_src) {
        if h >= n
            && std::fs::metadata(&o.libpng)
                .and_then(|m| m.modified())
                .map(|l| h >= l)
                .unwrap_or(false)
        {
            return exe;
        }
    }
    let tmp = dir.join(format!("{name}.tmp{}", std::process::id()));
    let mut cmd = Command::new("gcc");
    cmd.args(["-O1", "-w", "-I"]).arg(&o.include);
    cmd.args(extra);
    cmd.args(sources);
    cmd.arg("-o")
        .arg(&tmp)
        .arg(&o.libpng)
        .arg(&o.libz)
        .arg("-lm");
    let out = cmd.output().expect("run gcc");
    assert!(
        out.status.success(),
        "gcc failed for {name}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::rename(&tmp, &exe).unwrap();
    exe
}

/// A scratch directory under `target/tmp-examples`.
pub struct Scratch {
    pub dir: PathBuf,
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

impl Scratch {
    pub fn new(tag: &str) -> Scratch {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = root().join("target/tmp-examples").join(format!(
            "{}-{}-{}",
            std::process::id(),
            n,
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch { dir }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Outcome {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: Option<i32>,
    /// path (relative, `/` separated) -> contents, `None` for a directory
    pub files: BTreeMap<String, Option<Vec<u8>>>,
}

fn snapshot(dir: &Path, rel: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
    let mut ents: Vec<_> = match std::fs::read_dir(dir.join(rel)) {
        Ok(r) => r.filter_map(|e| e.ok()).collect(),
        Err(_) => return,
    };
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let r = rel.join(e.file_name());
        let key = r.to_string_lossy().into_owned();
        let ft = e.file_type().unwrap();
        if ft.is_dir() {
            out.insert(key, None);
            snapshot(dir, &r, out);
        } else {
            out.insert(key, Some(std::fs::read(e.path()).unwrap_or_default()));
        }
    }
}

/// Run `exe args...` with `cwd` = a fresh scratch dir holding `files` (name -> bytes; `dirs` are created empty).
pub fn run_in_scratch(
    exe: &Path,
    args: &[&str],
    files: &[(&str, &[u8])],
    dirs: &[&str],
    stdin: Option<&[u8]>,
) -> Outcome {
    use std::io::Write;
    let sc = Scratch::new(exe.file_name().unwrap().to_str().unwrap());
    for d in dirs {
        std::fs::create_dir_all(sc.dir.join(d)).unwrap();
    }
    for (n, b) in files {
        let p = sc.dir.join(n);
        if let Some(par) = p.parent() {
            std::fs::create_dir_all(par).unwrap();
        }
        std::fs::write(p, b).unwrap();
    }
    let mut cmd = Command::new(exe);
    cmd.current_dir(&sc.dir);
    for a in args {
        cmd.arg(a);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn");
    if let Some(data) = stdin {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(data);
    }
    let o = child.wait_with_output().unwrap();
    let mut fl = BTreeMap::new();
    snapshot(&sc.dir, Path::new(""), &mut fl);
    Outcome {
        stdout: o.stdout,
        stderr: o.stderr,
        status: o.status.code(),
        files: fl,
    }
}

/// Rewrites an output file (name, bytes) before comparison.
pub type Normalizer = dyn Fn(&str, &[u8]) -> Vec<u8>;

/// How strictly two outcomes are compared.
pub struct Cmp<'a> {
    /// compare stderr (the minimal C libraries are built without error/warning message text)
    pub stderr: bool,
    /// rewrite every output file before comparing
    pub norm: Option<&'a Normalizer>,
}

impl Default for Cmp<'_> {
    fn default() -> Self {
        Cmp {
            stderr: true,
            norm: None,
        }
    }
}

pub struct Diff<'a> {
    pub c: &'a Path,
    pub rs: &'a Path,
}

impl Diff<'_> {
    /// Run both programs identically; panic with a readable report on any difference.
    pub fn check(
        &self,
        label: &str,
        args: &[&str],
        files: &[(&str, &[u8])],
        dirs: &[&str],
    ) -> Outcome {
        self.check_stdin(label, args, files, dirs, None)
    }

    pub fn check_stdin(
        &self,
        label: &str,
        args: &[&str],
        files: &[(&str, &[u8])],
        dirs: &[&str],
        stdin: Option<&[u8]>,
    ) -> Outcome {
        self.check_cmp(label, args, files, dirs, stdin, &Cmp::default())
    }

    /// Like `check_stdin` with a relaxed comparison (see [`Cmp`]).
    pub fn check_cmp(
        &self,
        label: &str,
        args: &[&str],
        files: &[(&str, &[u8])],
        dirs: &[&str],
        stdin: Option<&[u8]>,
        cmp: &Cmp,
    ) -> Outcome {
        let mut c = run_in_scratch(self.c, args, files, dirs, stdin);
        let mut r = run_in_scratch(self.rs, args, files, dirs, stdin);
        if !cmp.stderr {
            c.stderr.clear();
            r.stderr.clear();
        }
        if let Some(n) = cmp.norm {
            for o in [&mut c, &mut r] {
                for (k, v) in o.files.iter_mut() {
                    if let Some(b) = v {
                        *b = n(k, b);
                    }
                }
            }
        }
        if c != r {
            let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let mut msg = format!("MISMATCH [{label}] args={argv:?}\n");
            if c.status != r.status {
                msg += &format!("  status: C={:?} Rust={:?}\n", c.status, r.status);
            }
            if c.stdout != r.stdout {
                let cut = |b: &[u8]| {
                    let t = String::from_utf8_lossy(&b[..b.len().min(300)]).into_owned();
                    format!("{} bytes {:?}", b.len(), t)
                };
                msg += &format!(
                    "  stdout: C={}\n          Rust={}\n",
                    cut(&c.stdout),
                    cut(&r.stdout)
                );
            }
            if c.stderr != r.stderr {
                msg += &format!(
                    "  stderr: C={:?}\n          Rust={:?}\n",
                    String::from_utf8_lossy(&c.stderr),
                    String::from_utf8_lossy(&r.stderr)
                );
            }
            for k in c.files.keys().chain(r.files.keys()) {
                if c.files.get(k) != r.files.get(k) {
                    let d = |o: &Outcome| match o.files.get(k) {
                        None => "absent".to_string(),
                        Some(None) => "dir".to_string(),
                        Some(Some(b)) => format!("{} bytes", b.len()),
                    };
                    msg += &format!("  file {k}: C={} Rust={}\n", d(&c), d(&r));
                    if let (Some(Some(a)), Some(Some(b))) = (c.files.get(k), r.files.get(k)) {
                        if let Some(i) = a.iter().zip(b.iter()).position(|(x, y)| x != y) {
                            let lo = i.saturating_sub(4);
                            msg += &format!(
                                "    first difference at byte {i}: C={:02x?} Rust={:02x?}\n",
                                &a[lo..(i + 8).min(a.len())],
                                &b[lo..(i + 8).min(b.len())]
                            );
                        }
                    }
                }
            }
            panic!("{msg}");
        }
        c
    }
}

/// All `*.png` below `dir`, sorted (absolute paths).
pub fn pngs_in(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut ents: Vec<_> = match std::fs::read_dir(dir) {
        Ok(r) => r.filter_map(|e| e.ok()).collect(),
        Err(_) => return,
    };
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let p = e.path();
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            pngs_in(&p, out);
        } else if p.extension().is_some_and(|x| x == "png") {
            out.push(p);
        }
    }
}

/// Every PNG of the upstream test data: contrib/pngsuite, contrib/testpngs (incl. crashers/badpal), pngtest.png.
pub fn corpus() -> Vec<(String, Vec<u8>)> {
    let lp = oracle_libpng();
    let mut v = Vec::new();
    pngs_in(&lp.join("contrib/pngsuite"), &mut v);
    pngs_in(&lp.join("contrib/testpngs"), &mut v);
    v.push(lp.join("pngtest.png"));
    v.into_iter()
        .map(|p| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            let b = std::fs::read(&p).unwrap();
            (n, b)
        })
        .collect()
}

/// Deterministic damaged variants of `data`: truncations and byte flips (fixed LCG, no randomness).
pub fn damaged(data: &[u8], seed: u32) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    let n = data.len();
    for (tag, len) in [
        ("t8", 8usize),
        ("t20", 20),
        ("t40", 40),
        ("thalf", n / 2),
        ("tm1", n.saturating_sub(1)),
        ("tm12", n.saturating_sub(12)),
    ] {
        if len < n {
            v.push((tag.to_string(), data[..len].to_vec()));
        }
    }
    let mut s = seed.wrapping_mul(2654435761).wrapping_add(12345);
    for i in 0..6 {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        let pos = (s >> 8) as usize % n.max(1);
        let mut d = data.to_vec();
        if !d.is_empty() {
            d[pos] ^= 1 << ((s >> 4) & 7);
        }
        v.push((format!("flip{i}"), d));
    }
    v
}

/// (width, height) from the IHDR of a PNG byte string.
pub fn dims(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() >= 24 && &data[12..16] == b"IHDR" {
        Some((
            u32::from_be_bytes(data[16..20].try_into().unwrap()),
            u32::from_be_bytes(data[20..24].try_into().unwrap()),
        ))
    } else {
        None
    }
}

static MIN_LOCK: Mutex<()> = Mutex::new(());

/// Build the real minimal C libpng+zlib of `contrib/pngminim/<name>` (makefile + pngusr.dfa + pngusr.h, generated
/// `pnglibconf.h`) in `target/pngminim-c/<name>` and return (directory, object files). The makefile's own program does
/// not link (see `png_progs::pngminim`), so `make -k` is run and its failure ignored; only the library objects count.
pub fn minimal_lib(name: &str) -> (PathBuf, Vec<PathBuf>) {
    let _g = MIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let lp = oracle_libpng();
    let zl = lp.parent().unwrap().join("zlib");
    let dir = root().join("target/pngminim-c").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["makefile", "pngusr.dfa", "pngusr.h"] {
        std::fs::copy(lp.join("contrib/pngminim").join(name).join(f), dir.join(f)).unwrap();
    }
    for _attempt in 0..3 {
        if dir.join("pnglibconf.h").is_file()
            && dir.join("png.o").is_file()
            && dir.join("zutil.o").is_file()
        {
            break;
        }
        // the makefile's own program does not link; the library objects are what is wanted
        let out = Command::new("make")
            .current_dir(&dir)
            .arg("-k")
            .arg(format!("PNGSRC={}", lp.display()))
            .arg(format!("ZLIBSRC={}", zl.display()))
            .output()
            .expect("run make");
        let _ = out;
    }
    assert!(
        dir.join("pnglibconf.h").is_file(),
        "minimal pnglibconf.h was not generated in {}",
        dir.display()
    );
    let skip = ["pngm2pnm.o", "pnm2pngm.o", "rpng2-x.o", "readpng2.o"];
    let mut objs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "o"))
        .filter(|p| !skip.contains(&p.file_name().unwrap().to_str().unwrap()))
        .collect();
    objs.sort();
    assert!(
        objs.len() > 10,
        "too few objects built in {}",
        dir.display()
    );
    (dir, objs)
}

/// Compile `src` with `-D<define>` against the minimal library objects of `minimal_lib` (`-DPNG_USER_CONFIG` etc. like
/// the makefile).
pub fn build_c_minimal(
    name: &str,
    src: &Path,
    define: &str,
    lib: &(PathBuf, Vec<PathBuf>),
) -> PathBuf {
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = root().join("target/progs-c");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp{}", std::process::id()));
    let mut cmd = Command::new("gcc");
    cmd.args(["-O1", "-w", "-I"]).arg(&lib.0);
    cmd.args([
        "-DPNG_USER_CONFIG",
        "-DNO_GZCOMPRESS",
        "-DZ_SOLO",
        "-DNO_GZIP",
    ]);
    cmd.arg(format!("-D{define}"));
    cmd.arg(src);
    cmd.arg("-o").arg(&tmp);
    cmd.args(&lib.1);
    cmd.arg("-lm");
    let out = cmd.output().expect("run gcc");
    assert!(
        out.status.success(),
        "gcc failed for {name}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::rename(&tmp, &exe).unwrap();
    exe
}
