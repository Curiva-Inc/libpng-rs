//! Test-side helper shared by the `*_diff.rs` integration tests of this package: builds the ORIGINAL C programs
//! (`pngtest.c`, `contrib/libtests/*.c`) with gcc against the C oracle libraries (`cargo xtask build-oracle-c`,
//! `target/oracle-c/<flavour>`) into `target/progs-c/<flavour>/<name>`, runs a C program and its Rust port on the same
//! arguments and compares stdout, stderr, exit status and the produced files byte for byte.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The workspace root (`crates/png-progs/../..`).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

/// `<oracle>/libpng`: `$LIBPNG_RS_ORACLE`, this checkout's `oracle/`, or the main checkout's (worktrees share it).
pub fn oracle_libpng() -> PathBuf {
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p).join("libpng");
    }
    let here = root().join("oracle/libpng");
    if here.join("png.h").is_file() {
        return here;
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(root())
        .output()
        .expect("git rev-parse");
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let main = common
        .parent()
        .expect("main checkout")
        .join("oracle/libpng");
    assert!(
        main.join("png.h").is_file(),
        "oracle not found: run `cargo xtask fetch-oracle`"
    );
    main
}

/// The C original built by `cargo xtask build-oracle-c`.
pub struct OracleC {
    pub include: PathBuf,
    pub libpng: PathBuf,
    pub libz: PathBuf,
}

static BUILD_LOCK: Mutex<()> = Mutex::new(());

/// Build (once) and return the C oracle libraries of `flavour` (`default`, `full`, `default-simd`, `full-simd`).
pub fn oracle_c(flavour: &str) -> OracleC {
    let dir = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root().join("target"), PathBuf::from)
        .join("oracle-c")
        .join(flavour);
    let o = OracleC {
        include: dir.join("include"),
        libpng: dir.join("lib/libpng.a"),
        libz: dir.join("lib/libz.a"),
    };
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !(o.libpng.is_file() && o.libz.is_file() && o.include.join("png.h").is_file()) {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = Command::new(cargo)
            .args(["xtask", "build-oracle-c", "--jobs", "4", flavour])
            .current_dir(root())
            .status()
            .expect("run cargo xtask build-oracle-c");
        assert!(st.success(), "cargo xtask build-oracle-c {flavour} failed");
    }
    o
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Compile `<oracle>/libpng/<src_rel>` UNCHANGED into `target/progs-c/<flavour>/<name>` (rebuilt when older than the
/// source or the libraries) and return the executable. `extra` are additional gcc flags (e.g. `-DPNG_DEBUG=1`).
pub fn c_prog_with(name: &str, src_rel: &str, flavour: &str, extra: &[&str], tag: &str) -> PathBuf {
    let o = oracle_c(flavour);
    let src = oracle_libpng().join(src_rel);
    let outdir = root().join("target/progs-c").join(flavour);
    std::fs::create_dir_all(&outdir).expect("mkdir progs-c");
    let out = outdir.join(format!("{name}{tag}"));
    let _g = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let newest_input = [mtime(&src), mtime(&o.libpng), mtime(&o.libz)]
        .into_iter()
        .flatten()
        .max();
    if let (Some(m), Some(n)) = (mtime(&out), newest_input) {
        if m >= n {
            return out;
        }
    }
    let status = Command::new("gcc")
        .args(["-O2", "-w", "-std=gnu11", "-ffp-contract=off"])
        .args(extra)
        .arg(format!("-I{}", o.include.display()))
        .arg(&src)
        .arg("-o")
        .arg(&out)
        .arg("-Wl,--start-group")
        .arg(&o.libpng)
        .arg(&o.libz)
        .arg("-Wl,--end-group")
        .args(["-lm", "-lpthread", "-ldl"])
        .status()
        .expect("run gcc");
    assert!(status.success(), "gcc failed for {}", src.display());
    out
}

/// [`c_prog_with`] without extra flags.
pub fn c_prog(name: &str, src_rel: &str, flavour: &str) -> PathBuf {
    c_prog_with(name, src_rel, flavour, &[], "")
}

/// A fresh scratch directory `target/progs-tmp/<name>` (emptied).
pub fn scratch(name: &str) -> PathBuf {
    let d = root().join("target/progs-tmp").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("mkdir scratch");
    d
}

/// What one program run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// exit code, or `128 + signal`
    pub code: i32,
    /// the requested output files (relative to the cwd) after the run; `None` = not present
    pub files: BTreeMap<String, Option<Vec<u8>>>,
}

/// Run `exe` (as `argv[0] = argv0`) with `args` in `cwd`; afterwards collect the files named in `outputs` (relative to
/// `cwd`) and delete them. Stdin is closed.
pub fn run(exe: &Path, argv0: &str, args: &[String], cwd: &Path, outputs: &[&str]) -> Run {
    for f in outputs {
        let _ = std::fs::remove_file(cwd.join(f));
    }
    let out = Command::new(exe)
        .arg0(argv0)
        .args(args)
        .current_dir(cwd)
        // The C programs malloc row buffers without initialising them (bits past the image width in the last byte of a
        // row of a 1/2/4-bit image come from the heap). glibc's tcache + perturb tunables make malloc return zeroed
        // memory deterministically, which is what the Rust (Vec) implementation holds, so the written files compare.
        .env(
            "GLIBC_TUNABLES",
            "glibc.malloc.tcache_count=0:glibc.malloc.perturb=255",
        )
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", exe.display()));
    let code = match out.status.code() {
        Some(c) => c,
        None => 128 + out.status.signal().unwrap_or(0),
    };
    let mut files = BTreeMap::new();
    for f in outputs {
        let p = cwd.join(f);
        files.insert(f.to_string(), std::fs::read(&p).ok());
        let _ = std::fs::remove_file(&p);
    }
    Run {
        stdout: out.stdout,
        stderr: out.stderr,
        code,
        files,
    }
}

/// Build the args as `Vec<String>`.
pub fn args<S: AsRef<OsStr>>(a: &[S]) -> Vec<String> {
    a.iter()
        .map(|s| s.as_ref().to_string_lossy().into_owned())
        .collect()
}

fn first_diff(a: &[u8], b: &[u8]) -> usize {
    a.iter()
        .zip(b.iter())
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()))
}

fn excerpt(b: &[u8], at: usize) -> String {
    let s = at.saturating_sub(60);
    let e = (at + 120).min(b.len());
    String::from_utf8_lossy(&b[s..e]).into_owned()
}

/// Compare a C run and a Rust run; returns a description of the first difference (`None` = identical).
pub fn diff(c: &Run, r: &Run) -> Option<String> {
    if c.stdout != r.stdout {
        let at = first_diff(&c.stdout, &r.stdout);
        return Some(format!(
            "stdout differs at byte {at} (C {} bytes, Rust {} bytes)\n--- C: ...{}\n--- Rust: ...{}",
            c.stdout.len(),
            r.stdout.len(),
            excerpt(&c.stdout, at),
            excerpt(&r.stdout, at)
        ));
    }
    if c.stderr != r.stderr {
        let at = first_diff(&c.stderr, &r.stderr);
        return Some(format!(
            "stderr differs at byte {at}\n--- C: ...{}\n--- Rust: ...{}",
            excerpt(&c.stderr, at),
            excerpt(&r.stderr, at)
        ));
    }
    if c.code != r.code {
        return Some(format!("exit status differs: C {} Rust {}", c.code, r.code));
    }
    for (name, cf) in &c.files {
        let rf = &r.files[name];
        if cf != rf {
            return Some(match (cf, rf) {
                (Some(a), Some(b)) => {
                    format!(
                        "file {name} differs at byte {} (C {} bytes, Rust {} bytes)",
                        first_diff(a, b),
                        a.len(),
                        b.len()
                    )
                }
                _ => format!(
                    "file {name}: C present={} Rust present={}",
                    cf.is_some(),
                    rf.is_some()
                ),
            });
        }
    }
    None
}

/// All `*.png` below `dir`, recursively, sorted.
pub fn pngs_under(dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, v: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, v);
                } else if p.extension().map(|x| x == "png").unwrap_or(false) {
                    v.push(p);
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, &mut v);
    v.sort();
    v
}

/// Every PNG of the libpng source tree that the upstream tests use: `pngtest.png`, `pngbar.png`, `pngnow.png`,
/// `contrib/pngsuite/**`, `contrib/testpngs/**` (including the `crashers` and `badpal` directories).
pub fn corpus() -> Vec<PathBuf> {
    let lp = oracle_libpng();
    let mut v = vec![
        lp.join("pngtest.png"),
        lp.join("pngbar.png"),
        lp.join("pngnow.png"),
    ];
    v.extend(pngs_under(&lp.join("contrib/pngsuite")));
    v.extend(pngs_under(&lp.join("contrib/testpngs")));
    v.retain(|p| p.is_file());
    v
}

/// A tiny deterministic generator (SplitMix64) for the fixed-seed corruption tests.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Corrupt variants of a PNG: truncations, flipped bytes, corrupted chunk CRCs/lengths, dropped chunks.
/// Deterministic for a given `seed`.
pub fn mutants(data: &[u8], seed: u64, count: usize) -> Vec<Vec<u8>> {
    let mut rng = Rng(seed);
    let mut out = Vec::new();
    // chunk offsets
    let mut chunks = Vec::new();
    let mut p = 8usize;
    while p + 12 <= data.len() {
        let len = u32::from_be_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) as usize;
        chunks.push((p, len));
        p += 12 + len;
    }
    for i in 0..count {
        let mut d = data.to_vec();
        match i % 6 {
            0 => {
                let n = rng.below(d.len().max(1));
                d.truncate(n);
            }
            1 => {
                for _ in 0..1 + rng.below(3) {
                    let at = rng.below(d.len());
                    d[at] ^= 1 << rng.below(8);
                }
            }
            2 => {
                if let Some(&(off, len)) = chunks.get(rng.below(chunks.len().max(1))) {
                    let at = off + 8 + len + rng.below(4); // CRC byte
                    if at < d.len() {
                        d[at] ^= 0xff;
                    }
                }
            }
            3 => {
                if let Some(&(off, _)) = chunks.get(rng.below(chunks.len().max(1))) {
                    let at = off + rng.below(4); // length field
                    if at < d.len() {
                        d[at] = d[at].wrapping_add(1 + rng.below(200) as u8);
                    }
                }
            }
            4 => {
                if chunks.len() > 2 {
                    let (off, len) = chunks[1 + rng.below(chunks.len() - 1)];
                    let end = (off + 12 + len).min(d.len());
                    d.drain(off..end);
                }
            }
            _ => {
                if let Some(&(off, _)) = chunks.get(rng.below(chunks.len().max(1))) {
                    let at = off + 4 + rng.below(4); // chunk name
                    if at < d.len() {
                        d[at] ^= 0x20 << rng.below(2);
                    }
                }
            }
        }
        out.push(d);
    }
    out
}
