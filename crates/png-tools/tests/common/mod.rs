//! Shared helpers of the `contrib/tools` differential tests: building the ORIGINAL C tools against the C oracle
//! libraries (`target/oracle-c/default`) into `target/tools-c`, running a C and a Rust binary on identical inputs in
//! scratch directories, a deterministic corpus (PngSuite, testpngs incl. crashers/badpal, mutated variants) and a
//! deterministic PNG mutator.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The workspace root (the worktree this crate is built in).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// `$LIBPNG_RS_ORACLE`, else this checkout's `oracle/`, else the main checkout's (shared by worktrees).
pub fn oracle_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let here = root().join("oracle");
    if here.join("libpng/png.h").is_file() {
        return here;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(root())
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output();
    if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let common = PathBuf::from(s);
        if common.file_name().is_some_and(|n| n == ".git") {
            let main = common.parent().unwrap().join("oracle");
            if main.join("libpng/png.h").is_file() {
                return main;
            }
        }
    }
    here
}

pub fn oracle_libpng() -> PathBuf {
    let d = oracle_dir().join("libpng");
    assert!(
        d.join("png.h").is_file(),
        "{} missing: run `cargo xtask fetch-oracle`",
        d.display()
    );
    d
}

/// Build (once) the C original of `contrib/tools/<name>.c` into `target/tools-c/<name>` and return its path.
pub fn c_tool(name: &str) -> PathBuf {
    // Test threads share one pid, so the temp name below collides without this.
    static BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = BUILD.lock().unwrap_or_else(|e| e.into_inner());
    let r = root();
    let t = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| r.join("target"), PathBuf::from);
    let o = t.join("oracle-c/default");
    let out_dir = t.join("tools-c");
    let out = out_dir.join(name);
    if out.is_file() {
        return out;
    }
    if !o.join("lib/libpng.a").is_file() {
        let st = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(&r)
            .args([
                "run",
                "-q",
                "-p",
                "xtask",
                "--",
                "build-oracle-c",
                "--jobs",
                "4",
                "default",
            ])
            .status()
            .expect("cargo xtask build-oracle-c");
        assert!(st.success(), "build-oracle-c failed");
    }
    std::fs::create_dir_all(&out_dir).unwrap();
    let src = oracle_libpng()
        .join("contrib/tools")
        .join(format!("{name}.c"));
    let tmp = out_dir.join(format!("{name}.tmp{}", std::process::id()));
    let st = Command::new("gcc")
        .args(["-O1", "-g", "-w"])
        .arg(format!("-I{}", o.join("include").display()))
        .arg("-o")
        .arg(&tmp)
        .arg(&src)
        .arg(o.join("lib/libpng.a"))
        .arg(o.join("lib/libz.a"))
        .arg("-lm")
        .status()
        .expect("gcc");
    assert!(st.success(), "gcc {name}.c failed");
    if std::fs::rename(&tmp, &out).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// killed by the harness after `RUN_TIMEOUT`
    pub timed_out: bool,
    /// every regular file left in the working directory (name -> bytes)
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Hard limits applied to every spawned tool: the child is killed after this long ...
const RUN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// ... may not write a file larger than this many KiB (`ulimit -f`; SIGXFSZ kills it beyond; far above any legitimate output of the corpus) ...
const MAX_FILE_KIB: u64 = 8 * 1024;
/// ... and at most this many bytes of stdout / stderr are kept (the rest is drained and dropped).
const MAX_PIPE_BYTES: usize = 64 << 20;

fn drain<R: std::io::Read + Send + 'static>(mut r: R) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut keep = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if keep.len() < MAX_PIPE_BYTES {
                        keep.extend_from_slice(&buf[..n.min(MAX_PIPE_BYTES - keep.len())]);
                    }
                }
            }
        }
        keep
    })
}

/// Run `exe` (with `argv[0]` = `argv0`) in `dir`. Every run has a hard wall-clock timeout, a cap on the size of any
/// file it may write and a cap on captured output, so a looping tool can never fill the disk or hang the test.
impl Run {
    /// killed by the watchdog or by the file-size limit
    pub fn ran_away(&self) -> bool {
        const SIGXFSZ: i32 = 25;
        self.timed_out || self.signal == Some(SIGXFSZ)
    }
}

pub fn run_in(dir: &Path, exe: &Path, argv0: &str, args: &[String], stdin: Option<&[u8]>) -> Run {
    // `bash -c 'ulimit -f N; exec -a "$0" "$@"' argv0 exe args...` keeps the requested argv[0] and the exact child.
    let mut cmd = Command::new("bash");
    cmd.arg("-c")
        .arg(format!("ulimit -f {MAX_FILE_KIB}; exec -a \"$0\" \"$@\""))
        .arg(argv0)
        .arg(exe)
        .args(args)
        .current_dir(dir)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", exe.display()));
    let writer = stdin.map(|d| {
        let mut si = child.stdin.take().unwrap();
        let d = d.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&d);
        })
    });
    let out_t = drain(child.stdout.take().unwrap());
    let err_t = drain(child.stderr.take().unwrap());
    let start = std::time::Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait().unwrap() {
            Some(st) => break st,
            None if start.elapsed() > RUN_TIMEOUT => {
                timed_out = true;
                let _ = child.kill(); // our own child, spawned above
                break child.wait().unwrap();
            }
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    };
    let out = std::process::Output {
        status,
        stdout: out_t.join().unwrap_or_default(),
        stderr: err_t.join().unwrap_or_default(),
    };
    if let Some(w) = writer {
        let _ = w.join();
    }
    let mut files = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                files.insert(
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap_or_default(),
                );
            }
        }
    }
    Run {
        stdout: out.stdout,
        stderr: out.stderr,
        code: out.status.code(),
        signal: out.status.signal(),
        timed_out,
        files,
    }
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A fresh scratch directory under the target tmp dir.
pub fn scratch(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Describe the differences between two runs (empty string when identical).
pub fn describe_diff(c: &Run, r: &Run) -> String {
    let mut s = String::new();
    // A tool that loops forever (writing output as it goes, as pngfix does on some mutated streams) ends either by
    // the watchdog or by SIGXFSZ, depending only on how fast it writes: both mean "ran away" and are equivalent.
    if c.ran_away() || r.ran_away() {
        if c.ran_away() != r.ran_away() {
            s += &format!(
                "  run-away: C ran_away={} (timed_out={} sig={:?}) Rust ran_away={} (timed_out={} sig={:?})\n",
                c.ran_away(),
                c.timed_out,
                c.signal,
                r.ran_away(),
                r.timed_out,
                r.signal
            );
        }
        return s;
    }
    if c.code != r.code || c.signal != r.signal {
        s += &format!(
            "  status: C code={:?} sig={:?}  Rust code={:?} sig={:?}\n",
            c.code, c.signal, r.code, r.signal
        );
    }
    if c.stdout != r.stdout {
        s += &format!(
            "  stdout differs:\n   C   : {:?}\n   Rust: {:?}\n",
            trunc(&String::from_utf8_lossy(&c.stdout)),
            trunc(&String::from_utf8_lossy(&r.stdout))
        );
    }
    if c.stderr != r.stderr {
        s += &format!(
            "  stderr differs:\n   C   : {:?}\n   Rust: {:?}\n",
            trunc(&String::from_utf8_lossy(&c.stderr)),
            trunc(&String::from_utf8_lossy(&r.stderr))
        );
    }
    if c.files != r.files {
        let names: Vec<_> = c.files.keys().chain(r.files.keys()).collect();
        for n in names {
            if c.files.get(n) != r.files.get(n) {
                s += &format!(
                    "  file {n} differs: C {:?} bytes, Rust {:?} bytes\n",
                    c.files.get(n).map(|v| v.len()),
                    r.files.get(n).map(|v| v.len())
                );
            }
        }
    }
    s
}

fn trunc(s: &str) -> String {
    if s.len() > 600 {
        format!("{}...[{} bytes]", &s[..600], s.len())
    } else {
        s.to_string()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Corpus
// ---------------------------------------------------------------------------------------------------------------

fn collect_png(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            collect_png(&p, out);
        } else if p.extension().is_some_and(|e| e == "png") {
            out.push(p);
        }
    }
}

/// Every PNG of the oracle: contrib/pngsuite, contrib/testpngs (incl. crashers/ and badpal/) and pngtest.png.
pub fn corpus() -> Vec<(String, Vec<u8>)> {
    let lp = oracle_libpng();
    let mut files = Vec::new();
    collect_png(&lp.join("contrib/pngsuite"), &mut files);
    collect_png(&lp.join("contrib/testpngs"), &mut files);
    files.push(lp.join("pngtest.png"));
    let mut v = Vec::new();
    for f in files {
        if let Ok(d) = std::fs::read(&f) {
            let name = f.strip_prefix(&lp).unwrap().display().to_string();
            v.push((name, d));
        }
    }
    v
}

// ---------------------------------------------------------------------------------------------------------------
// PNG construction / mutation (deterministic)
// ---------------------------------------------------------------------------------------------------------------

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    rs_zlib::crc32(0, data)
}

pub fn chunk(ty: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = ty.to_vec();
    body.extend_from_slice(data);
    v.extend_from_slice(&body);
    v.extend_from_slice(&crc32(&body).to_be_bytes());
    v
}

pub const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

pub fn zlib_compress(data: &[u8], level: i32, wbits: i32) -> Vec<u8> {
    let mut d = rs_zlib::Deflater::new(level, 8, wbits, 8, 0).expect("deflateInit2");
    let mut out = vec![0u8; data.len() + data.len() / 100 + 1024];
    let (rc, consumed, produced) = d.deflate(data, &mut out, 4);
    assert_eq!(rc, 1);
    assert_eq!(consumed, data.len());
    out.truncate(produced);
    out
}

/// (offset of the length field, total chunk length, type) of every chunk of a (well formed prefix of a) PNG.
pub fn parse_chunks(d: &[u8]) -> Vec<(usize, usize, [u8; 4])> {
    let mut v = Vec::new();
    let mut p = 8usize;
    while p + 12 <= d.len() {
        let len = u32::from_be_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]) as usize;
        let ty = [d[p + 4], d[p + 5], d[p + 6], d[p + 7]];
        if p + 12 + len > d.len() {
            break;
        }
        v.push((p, 12 + len, ty));
        p += 12 + len;
    }
    v
}

pub fn fix_crc(d: &mut [u8], off: usize, total: usize) {
    let c = crc32(&d[off + 4..off + total - 4]);
    d[off + total - 4..off + total].copy_from_slice(&c.to_be_bytes());
}

/// A gray 8-bit image whose rows repeat with a long period, deflated with a 32 KiB window, so the stream contains
/// distances well beyond 256/1024/4096 bytes; `patch` says how to patch the zlib header window bits.
pub fn far_back_png(
    width: u32,
    height: u32,
    period: u32,
    wbits_hdr: Option<u8>,
    fix_check: bool,
    split: usize,
) -> Vec<u8> {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let rows: Vec<Vec<u8>> = (0..period)
        .map(|_| (0..width).map(|_| rng.next() as u8).collect())
        .collect();
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        raw.extend_from_slice(&rows[(y % period) as usize]);
    }
    let mut z = zlib_compress(&raw, 6, 15);
    if let Some(b) = wbits_hdr {
        z[0] = (z[0] & 0x0f) | ((b - 8) << 4);
        if fix_check {
            z[1] &= 0xe0;
            let v = (u32::from(z[0]) << 8) | u32::from(z[1]);
            z[1] |= ((31 - v % 31) % 31) as u8;
        }
    }
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    let mut png = SIG.to_vec();
    png.extend(chunk(b"IHDR", &ihdr));
    if split == 0 {
        png.extend(chunk(b"IDAT", &z));
    } else {
        for c in z.chunks(split) {
            png.extend(chunk(b"IDAT", c));
        }
    }
    png.extend(chunk(b"IEND", &[]));
    png
}

/// Apply one deterministic mutation (selected by `seed`) to a PNG.
pub fn mutate(base: &[u8], seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    for _ in 0..4 {
        rng.next();
    }
    let mut d = base.to_vec();
    let chunks = parse_chunks(&d);
    let kind = rng.below(16);
    match kind {
        0 => {
            // flip a random bit anywhere
            if !d.is_empty() {
                let i = rng.below(d.len());
                d[i] ^= 1 << rng.below(8);
            }
        }
        1 => {
            // truncate
            let n = rng.below(d.len() + 1);
            d.truncate(n);
        }
        2 => {
            // corrupt the CRC of a random chunk
            if !chunks.is_empty() {
                let (o, t, _) = chunks[rng.below(chunks.len())];
                d[o + t - 1 - rng.below(4)] ^= 0x55;
            }
        }
        3 => {
            // wrong length (+-small) on a random chunk
            if !chunks.is_empty() {
                let (o, _, _) = chunks[rng.below(chunks.len())];
                let len = u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
                let delta = (rng.below(7) as i64) - 3;
                let nl = (i64::from(len) + delta).max(0) as u32;
                d[o..o + 4].copy_from_slice(&nl.to_be_bytes());
            }
        }
        4 => {
            // damage a byte inside an IDAT chunk (zlib data) and optionally repair the CRC
            let idats: Vec<_> = chunks.iter().filter(|c| &c.2 == b"IDAT").collect();
            if !idats.is_empty() {
                let (o, t, _) = *idats[rng.below(idats.len())];
                if t > 12 {
                    let i = o + 8 + rng.below(t - 12);
                    d[i] ^= (rng.below(255) + 1) as u8;
                    if rng.below(2) == 0 {
                        fix_crc(&mut d, o, t);
                    }
                }
            }
        }
        5 => {
            // insert a random ancillary/unknown chunk before IEND
            const TYPES: [&[u8; 4]; 12] = [
                b"teSt", b"tEsT", b"TEST", b"gAMA", b"sRGB", b"tEXt", b"pHYs", b"bKGD", b"cHRM",
                b"tIME", b"hIST", b"sBIT",
            ];
            let ty = TYPES[rng.below(TYPES.len())];
            let n = rng.below(40);
            let data: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
            let c = chunk(ty, &data);
            if let Some(&(o, _, _)) = chunks.last() {
                let at = if rng.below(2) == 0 {
                    o
                } else {
                    8 + rng.below(d.len().saturating_sub(8))
                };
                let at = if chunks.iter().any(|c| c.0 == at) {
                    at
                } else {
                    o
                };
                d.splice(at..at, c);
            }
        }
        6 => {
            // re-split the IDAT data into many chunks, some of zero length
            let idats: Vec<_> = chunks.iter().filter(|c| &c.2 == b"IDAT").collect();
            if let (Some(first), Some(last)) = (idats.first(), idats.last()) {
                let mut z = Vec::new();
                for &&(o, t, _) in &idats {
                    z.extend_from_slice(&d[o + 8..o + t - 4]);
                }
                let mut new = Vec::new();
                let mut p = 0;
                while p < z.len() {
                    if rng.below(5) == 0 {
                        new.extend(chunk(b"IDAT", &[]));
                    }
                    let n = (1 + rng.below(40)).min(z.len() - p);
                    new.extend(chunk(b"IDAT", &z[p..p + n]));
                    p += n;
                }
                d.splice(first.0..last.0 + last.1, new);
            }
        }
        7 => {
            // patch the zlib header window bits (and sometimes the check bits)
            let idats: Vec<_> = chunks.iter().filter(|c| &c.2 == b"IDAT").collect();
            if let Some(&&(o, t, _)) = idats.first() {
                if t >= 14 {
                    let wb = 8 + rng.below(8) as u8;
                    d[o + 8] = (d[o + 8] & 0x0f) | ((wb - 8) << 4);
                    if rng.below(2) == 0 {
                        let v = (u32::from(d[o + 8]) << 8) | u32::from(d[o + 9] & 0xe0);
                        d[o + 9] = (d[o + 9] & 0xe0) | ((31 - v % 31) % 31) as u8;
                    }
                    if rng.below(3) != 0 {
                        fix_crc(&mut d, o, t);
                    }
                }
            }
        }
        8 => {
            // delete a random chunk
            if !chunks.is_empty() {
                let (o, t, _) = chunks[rng.below(chunks.len())];
                d.drain(o..o + t);
            }
        }
        9 => {
            // trailing garbage
            let n = rng.below(30);
            for _ in 0..n {
                d.push(rng.next() as u8);
            }
        }
        10..=12 => {
            // insert a zTXt / iCCP / iTXt chunk with a valid or damaged zlib stream
            let text: Vec<u8> = (0..(1 + rng.below(300)))
                .map(|i| b"abcde fgh"[(i * 7 + rng.below(3)) % 9])
                .collect();
            let mut z = zlib_compress(&text, 6, 15);
            match rng.below(5) {
                0 => {
                    let i = rng.below(z.len());
                    z[i] ^= 0x40;
                }
                1 => z.truncate(rng.below(z.len() + 1)),
                2 => {
                    let wb = 8 + rng.below(7) as u8;
                    z[0] = (z[0] & 0x0f) | ((wb - 8) << 4);
                }
                3 => z.extend_from_slice(&[1, 2, 3, 4, 5]),
                _ => {}
            }
            let mut data = Vec::new();
            let ty: &[u8; 4] = match kind {
                10 => {
                    data.extend_from_slice(b"Title\0\0");
                    b"zTXt"
                }
                11 => {
                    data.extend_from_slice(b"prof\0\0");
                    b"iCCP"
                }
                _ => {
                    // iTXt: keyword, compressed flag, method, language, translated keyword
                    match rng.below(3) {
                        0 => data.extend_from_slice(b"Title\0\0\0\0\0"),
                        1 => data.extend_from_slice(b"Title\0\x01\0en\0t\0"),
                        _ => data.extend_from_slice(b"Title\0\x01\0\0\0"),
                    }
                    b"iTXt"
                }
            };
            data.extend_from_slice(&z);
            if rng.below(6) == 0 {
                data.truncate(rng.below(data.len() + 1));
            }
            let c = chunk(ty, &data);
            if let Some(&(o, _, _)) = chunks.last() {
                d.splice(o..o, c);
            }
        }
        13 => {
            // duplicate a random chunk
            if !chunks.is_empty() {
                let (o, t, _) = chunks[rng.below(chunks.len())];
                let c = d[o..o + t].to_vec();
                let (o2, _, _) = chunks[rng.below(chunks.len())];
                d.splice(o2..o2, c);
            }
        }
        14 => {
            // random overwrite of a short span
            if d.len() > 8 {
                let o = 8 + rng.below(d.len() - 8);
                for i in 0..rng.below(6) {
                    if o + i < d.len() {
                        d[o + i] = rng.next() as u8;
                    }
                }
            }
        }
        _ => {
            // IHDR field mutation
            if let Some(&(o, t, ty)) = chunks.first() {
                if &ty == b"IHDR" && t == 25 {
                    let i = o + 8 + rng.below(13);
                    d[i] = rng.next() as u8;
                    if rng.below(2) == 0 {
                        fix_crc(&mut d, o, t);
                    }
                }
            }
        }
    }
    d
}
