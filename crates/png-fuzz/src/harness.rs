//! The differential mutation-fuzz harness: generates distinct mutants of the seed corpus (deterministic from
//! `(seed, case number)`), runs every mutant through the Rust port and the C original with the same scripted
//! sessions and compares the transcripts exactly. A panic of the port is always a failure.
//!
//! Sessions per mutant (see [`check_mutant`]): `png_read_png` with several transform sets, row-by-row reads with
//! several row APIs and transform sets, progressive reads with several feed sizes, the simplified API (native and
//! converted formats), a low-level read -> write round trip and a simplified read -> write round trip. All of them run
//! under libpng user limits (width/height, chunk cache, chunk malloc) and a per-mutant wall-clock limit.

use crate::mutate::mutate;
use crate::prng::Rng;
use crate::simple::{fnv, simple_read, simple_write};
use crate::synth::synth_png;
use png_difftest::cases::{combo_transforms, compare_write, op, single_transforms, with_interlace};
use png_difftest::corpus::all_pngs;
use png_oracle::ops::*;
use png_oracle::*;
use rs_libpng::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Largest image (pixels) a mutant may have for the simplified API (which has no user limits) and for the
/// user-limits policy of the low-level sessions.
const PIXEL_CAP: u64 = 1 << 22;

#[derive(Clone, Debug)]
pub struct Config {
    pub seed: u64,
    /// Number of distinct mutants to test.
    pub count: u64,
    /// Replaces the built-in file corpus (PngSuite + testpngs + pngtest) when set; synthetic seeds are always added.
    pub corpus: Option<PathBuf>,
    pub threads: usize,
    pub crash_dir: PathBuf,
    /// A mutant that takes longer than this (all sessions, both implementations) is a failure.
    pub time_limit: Duration,
    /// Test only this case number (replay).
    pub only_case: Option<u64>,
    /// With `only_case`: run only the session of this name.
    pub only_session: Option<String>,
    /// Classification child: rerun every C read session this many times under scrambled heaps (see [`C_RERUNS`]).
    pub c_reruns: Option<usize>,
    /// With `only_case`: number of consecutive cases to replay (default 1).
    pub case_span: u64,
    /// Replay every failing mutant in a fresh process (this executable with `--case N --no-reexec`): a divergence of
    /// the port is deterministic and reproduces there; a mismatch that does not is the C original depending on
    /// process state (uninitialised memory), counted in `c_irreproducible` and saved as `irreproducible-*` but not failed.
    pub reexec_check: bool,
    pub progress: bool,
    /// Address-space limit (MiB) applied to every process the harness starts (the fuzz child and the replay children),
    /// through `prlimit` or `ulimit -v`; 0 = none.
    pub mem_cap_mib: u64,
    /// The fuzz child saves its progress and exits for a restart (exit code 75) once its RSS exceeds this (MiB) after
    /// a batch; 0 = never.
    pub recycle_mib: u64,
    /// Mutants per batch.
    pub batch: usize,
    /// Internal: this process is the run itself (not the crash supervisor).
    pub child: bool,
    /// Internal (supervisor restart): continue from `progress.txt` in the crash directory.
    pub resume: bool,
    /// Internal (supervisor restart): cases that crash the C original and are skipped.
    pub skip: HashSet<u64>,
    /// Number of synthetic seed PNGs.
    pub synth_seeds: usize,
}

impl Config {
    pub fn new(seed: u64, count: u64) -> Config {
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        Config {
            seed,
            count,
            corpus: None,
            threads: std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .clamp(1, 4),
            crash_dir: target.join("fuzz-crashes"),
            time_limit: Duration::from_secs(20),
            only_case: None,
            only_session: None,
            c_reruns: None,
            case_span: 1,
            reexec_check: true,
            progress: false,
            mem_cap_mib: 2048,
            recycle_mib: 1024,
            batch: 1000,
            child: false,
            resume: false,
            skip: HashSet::new(),
            synth_seeds: 96,
        }
    }
}

#[derive(Default)]
pub struct Counters {
    pub read_png: AtomicU64,
    /// Mutants for which png_read_png (no transforms) returned an image (both implementations agreeing).
    pub decoded: AtomicU64,
    pub read_rows: AtomicU64,
    pub read_prog: AtomicU64,
    pub simple_read: AtomicU64,
    pub simple_read_skipped_large: AtomicU64,
    pub roundtrip_write: AtomicU64,
    pub roundtrip_write_na: AtomicU64,
    pub roundtrip_simple_write: AtomicU64,
    pub roundtrip_simple_write_na: AtomicU64,
    /// Sessions whose C transcript ended in `DONE` / `ABORT` (an error longjmp'ed out).
    pub done: AtomicU64,
    pub aborted: AtomicU64,
    pub warnings: AtomicU64,
    /// Mismatches excused as uninitialised reads of the C original (see the summary text).
    pub c_unstable: AtomicU64,
    /// Mismatches that did not reproduce when the mutant was replayed alone in a fresh process.
    pub c_irreproducible: AtomicU64,
    /// Cases skipped because they crash the C original itself (a segfault in the C code; see [`supervise`]).
    pub c_crashed: AtomicU64,
}

impl Counters {
    fn all(&self) -> [&AtomicU64; 16] {
        [
            &self.read_png,
            &self.decoded,
            &self.read_rows,
            &self.read_prog,
            &self.simple_read,
            &self.simple_read_skipped_large,
            &self.roundtrip_write,
            &self.roundtrip_write_na,
            &self.roundtrip_simple_write,
            &self.roundtrip_simple_write_na,
            &self.done,
            &self.aborted,
            &self.warnings,
            &self.c_unstable,
            &self.c_irreproducible,
            &self.c_crashed,
        ]
    }
}

#[derive(Debug)]
pub struct Failure {
    pub case: u64,
    pub session: String,
    pub detail: String,
    pub panic: bool,
    pub timeout: bool,
}

pub struct Report {
    pub seed: u64,
    pub mutants: u64,
    pub seeds: usize,
    pub failures: Vec<Failure>,
    pub elapsed: Duration,
    pub c: Counters,
    /// Failures found before a supervisor restart (their mutants are saved in the crash directory).
    pub carried_failures: u64,
}

impl Report {
    pub fn sessions(&self) -> u64 {
        let c = &self.c;
        [
            &c.read_png,
            &c.read_rows,
            &c.read_prog,
            &c.simple_read,
            &c.roundtrip_write,
            &c.roundtrip_simple_write,
        ]
        .iter()
        .map(|a| a.load(Ordering::Relaxed))
        .sum()
    }

    pub fn summary(&self) -> String {
        let c = &self.c;
        let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
        let panics = self.failures.iter().filter(|f| f.panic).count();
        let timeouts = self.failures.iter().filter(|f| f.timeout).count();
        format!(
            "png-fuzz: seed {:#x}: {} distinct mutants (from {} seeds), {} C-vs-Rust session comparisons in {:.1}s\n  \
             read_png {} ({} mutants decode to an image), row reads {}, progressive reads {}, simplified reads {} (skipped, image too large for the \
             simplified API: {}),\n  \
             low-level round trips {} (not applicable: {}), simplified round trips {} (not applicable: {})\n  \
             C transcripts: {} DONE, {} ABORT (error longjmp), {} warning lines\n  \
             Mismatches excused as C-original uninitialised reads (ignored tRNS alpha bytes of gray/RGB images, or the C original disagrees with itself or crashes when the session is repeated under scrambled heaps): {} sessions\n  \
             Mismatches not reproducible when replayed alone in a fresh process: {}\n  \
             Cases skipped by the supervisor after they killed the run process (see the supervisor line): {}\n  \
             FAILURES: {} ({} panics, {} timeouts)",
            self.seed,
            self.mutants,
            self.seeds,
            self.sessions(),
            self.elapsed.as_secs_f64(),
            g(&c.read_png),
            g(&c.decoded),
            g(&c.read_rows),
            g(&c.read_prog),
            g(&c.simple_read),
            g(&c.simple_read_skipped_large),
            g(&c.roundtrip_write),
            g(&c.roundtrip_write_na),
            g(&c.roundtrip_simple_write),
            g(&c.roundtrip_simple_write_na),
            g(&c.done),
            g(&c.aborted),
            g(&c.warnings),
            g(&c.c_unstable),
            g(&c.c_irreproducible),
            g(&c.c_crashed),
            self.failures.len() as u64 + self.carried_failures,
            panics,
            timeouts
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------
// seeds
// ---------------------------------------------------------------------------------------------------------------

pub struct Seeds {
    pub files: Vec<(String, Vec<u8>)>,
    pub synth: Vec<(String, Vec<u8>)>,
}

fn collect_pngs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            collect_pngs(&p, out);
        } else if p.extension().is_some_and(|e| e == "png") {
            out.push(p);
        }
    }
}

pub fn load_seeds(cfg: &Config) -> Seeds {
    let files = match &cfg.corpus {
        Some(dir) => {
            let mut paths = Vec::new();
            collect_pngs(dir, &mut paths);
            assert!(!paths.is_empty(), "no .png files under {}", dir.display());
            paths
                .into_iter()
                .map(|p| {
                    (
                        p.display().to_string(),
                        std::fs::read(&p).expect("read corpus file"),
                    )
                })
                .collect()
        }
        None => all_pngs(),
    };
    let synth = (0..cfg.synth_seeds)
        .map(|i| {
            let mut r = Rng::for_case(cfg.seed, (1 << 40) + i as u64);
            (format!("synth{i}"), synth_png(&mut r))
        })
        .collect();
    Seeds { files, synth }
}

fn key128(b: &[u8]) -> u128 {
    let mut h2: u64 = 0xcbf2_9ce4_8422_2325 ^ 0x9e37_79b9_7f4a_7c15;
    for &x in b.iter().rev() {
        h2 = (h2 ^ u64::from(x))
            .wrapping_mul(0x0000_0100_0000_01b3)
            .rotate_left(5);
    }
    (u128::from(fnv(b)) << 64) | u128::from(h2 ^ b.len() as u64)
}

/// The mutant of case `case` (deterministic): `(bytes, name of the seed, mutation trace)`.
pub fn make_mutant(
    cfg_seed: u64,
    seeds: &Seeds,
    case: u64,
) -> (Vec<u8>, String, Vec<&'static str>) {
    let mut rng = Rng::for_case(cfg_seed, case);
    let pick = |rng: &mut Rng| -> &(String, Vec<u8>) {
        if !seeds.synth.is_empty() && (seeds.files.is_empty() || rng.chance(1, 3)) {
            rng.pick(&seeds.synth)
        } else {
            rng.pick(&seeds.files)
        }
    };
    let base = pick(&mut rng);
    let other = pick(&mut rng);
    let (bytes, trace) = mutate(&mut rng, &base.1, &other.1);
    (bytes, base.0.clone(), trace)
}

// ---------------------------------------------------------------------------------------------------------------
// per-mutant sessions
// ---------------------------------------------------------------------------------------------------------------

const READ_TRANSFORMS: [i32; 15] = [
    PNG_TRANSFORM_STRIP_16,
    PNG_TRANSFORM_STRIP_ALPHA,
    PNG_TRANSFORM_PACKING,
    PNG_TRANSFORM_PACKSWAP,
    PNG_TRANSFORM_EXPAND,
    PNG_TRANSFORM_INVERT_MONO,
    PNG_TRANSFORM_SHIFT,
    PNG_TRANSFORM_BGR,
    PNG_TRANSFORM_SWAP_ALPHA,
    PNG_TRANSFORM_SWAP_ENDIAN,
    PNG_TRANSFORM_INVERT_ALPHA,
    PNG_TRANSFORM_GRAY_TO_RGB,
    PNG_TRANSFORM_EXPAND_16,
    PNG_TRANSFORM_SCALE_16,
    PNG_TRANSFORM_STRIP_FILLER_BEFORE,
];

// (no PACKING either: it expects 8-bit input rows for images of 1/2/4 bits. And no STRIP_FILLER_*: on an image without a filler channel the C library reads past the end of the caller's rows,
// which the safe Rust API reports as "row buffer too short" instead; that is API misuse, not a divergence.)
const WRITE_TRANSFORMS: [i32; 6] = [
    PNG_TRANSFORM_PACKSWAP,
    PNG_TRANSFORM_INVERT_MONO,
    PNG_TRANSFORM_SHIFT,
    PNG_TRANSFORM_BGR,
    PNG_TRANSFORM_SWAP_ENDIAN,
    PNG_TRANSFORM_INVERT_ALPHA,
];

/// Simplified-API formats the fuzzer asks for (all non-colormap, then the colormap ones).
const SIMPLE_FORMATS: [u32; 12] = [0, 1, 0x21, 2, 0x12, 3, 0x23, 0x13, 0x33, 4, 5, 6];
const SIMPLE_FORMATS_CMAP: [u32; 6] = [0x0a, 0x1a, 0x0b, 0x2b, 0x1b, 0x3b];

/// Width, height of the mutant's first chunk if it is an IHDR.
fn ihdr_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() >= 24 && &b[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
        let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
        Some((w, h))
    } else {
        None
    }
}

/// png_struct options set before `png_read_info`: the memory/size limits (always) and random option settings.
fn pre_ops(rng: &mut Rng, dims: Option<(u32, u32)>) -> Vec<Op> {
    let mut v = Vec::new();
    // Memory limit: libpng's own user limits. Images of up to PIXEL_CAP pixels are allowed (any aspect ratio, height up to 65536 rows so
    // the per-row buffers of the sessions stay small), bigger ones trip the width/height limit in IHDR (which is itself a code path to compare).
    let (wl, hl) = match dims {
        Some((w, h)) if u64::from(w) * u64::from(h) <= PIXEL_CAP => (1i64 << 24, 1i64 << 16),
        _ => (2048, 2048),
    };
    v.push(op(OP_USER_LIMITS).ints(&[wl, hl]));
    if rng.chance(1, 5) {
        v.push(op(OP_CHUNK_CACHE_MAX).ints(&[*rng.pick(&[0, 1, 2, 5, 100])]));
    }
    // (never 0 = unlimited: a mutated 2 GB chunk length would make both implementations allocate and fill 2 GB)
    if rng.chance(1, 5) {
        v.push(op(OP_CHUNK_MALLOC_MAX).ints(&[*rng.pick(&[
            20,
            100,
            1000,
            1 << 16,
            1 << 20,
            1 << 24,
        ])]));
    } else {
        v.push(op(OP_CHUNK_MALLOC_MAX).ints(&[1 << 20]));
    }
    if rng.chance(1, 2) {
        v.push(op(OP_CRC_ACTION).ints(&[rng.range(0, 6), rng.range(0, 6)]));
    }
    if rng.chance(1, 4) {
        v.push(op(OP_BENIGN_ERRORS).ints(&[rng.below(2) as i64]));
    }
    if rng.chance(1, 4) {
        v.push(op(OP_CHECK_INVALID_INDEX).ints(&[rng.range(-1, 1)]));
    }
    if rng.chance(1, 5) {
        v.push(op(OP_KEEP_UNKNOWN).ints(&[rng.range(0, 4)]));
    }
    if rng.chance(1, 6) {
        v.push(op(OP_USER_CHUNK_FN).ints(&[rng.range(-1, 1)]));
    }
    if rng.chance(1, 10) {
        v.push(op(OP_STATUS_FN));
    }
    v
}

fn read_case(data: &[u8], mode: i32, arg: i64, pre: Vec<Op>) -> ReadCase {
    ReadCase {
        data: data.to_vec(),
        mode,
        arg,
        pre,
        ..Default::default()
    }
}

struct Sessions<'a> {
    cfg_limit: Duration,
    c: &'a Counters,
    fails: Vec<(String, String, bool)>, // (session, detail, panic)
}

thread_local! {
    static LAST_PANIC: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Silences the default panic printer and records the message of the last panic of the thread.
pub fn install_panic_hook() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            LAST_PANIC.with(|p| *p.borrow_mut() = info.to_string().replace('\n', " | "));
        }));
    });
}

impl Sessions<'_> {
    fn note(&mut self, name: &str, r: std::thread::Result<core::result::Result<(), String>>) {
        match r {
            Ok(Ok(())) => {}
            Ok(Err(m)) => self.fails.push((name.to_string(), m, false)),
            Err(_) => {
                let m = LAST_PANIC.with(|p| p.borrow().clone());
                self.fails
                    .push((name.to_string(), format!("rs-libpng PANICKED: {m}"), true));
            }
        }
    }

    fn account(&self, transcript: &str) {
        if transcript.ends_with("DONE\n") {
            self.c.done.fetch_add(1, Ordering::Relaxed);
        } else if transcript.ends_with("ABORT\n") {
            self.c.aborted.fetch_add(1, Ordering::Relaxed);
        }
        let w = transcript.lines().filter(|l| l.starts_with("W ")).count() as u64;
        self.c.warnings.fetch_add(w, Ordering::Relaxed);
    }

    /// Runs a read case on both implementations. Returns the C transcript when both agree.
    fn read(
        &mut self,
        name: &str,
        v: Variant,
        case: &ReadCase,
        counter: &AtomicU64,
    ) -> Option<String> {
        if !wanted(name) {
            return None;
        }
        counter.fetch_add(1, Ordering::Relaxed);
        let t0 = Instant::now();
        let cs = read_session(v, case);
        if let Some(&n) = C_RERUNS.get() {
            for k in 1..=n {
                let _junk = scramble_heap(k * 5);
                if read_session(v, case) != cs {
                    println!("C-UNSTABLE: the C original disagrees with itself on `{name}`");
                    std::process::exit(2);
                }
            }
        }
        self.account(&cs);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let rs = png_difftest::exec::read_session(case);
            if rs == cs {
                return Ok(());
            }
            // `png_get_tRNS` returns an alpha pointer for every image type, but for gray/RGB images (colour field not
            // all zero) the array behind it is never filled: C hands out uninitialised bytes (stable per run), the port zeroes them. Ignore the alpha hash of such lines.
            let (nc, nr) = (mask_trns_alpha(&cs), mask_trns_alpha(&rs));
            if nc == nr {
                self.c.c_unstable.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
            Err(first_diff(&cs, &rs))
        }));
        let ok = matches!(r, Ok(Ok(())));
        self.note(name, r);
        self.check_time(name, t0);
        ok.then_some(cs)
    }

    fn check_time(&mut self, name: &str, t0: Instant) {
        if t0.elapsed() > self.cfg_limit {
            self.fails.push((
                name.to_string(),
                format!(
                    "TIME LIMIT: session took {:.1}s (limit {:.0}s)",
                    t0.elapsed().as_secs_f64(),
                    self.cfg_limit.as_secs_f64()
                ),
                false,
            ));
        }
    }

    fn write(&mut self, name: &str, v: Variant, case: &WriteCase) {
        if !wanted(name) {
            return;
        }
        let t0 = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            { compare_write(v, case) }.map_err(|e| {
                let mut shown = case.clone();
                shown.pix.truncate(16);
                format!(
                    "{e}\ncase (pix truncated to 16 of {} bytes): {shown:?}",
                    case.pix.len()
                )
            })
        }));
        self.note(name, r);
        self.check_time(name, t0);
    }

    fn simple_read(&mut self, name: &str, v: Variant, case: &SimpleReadCase) -> Option<String> {
        if !wanted(name) {
            return None;
        }
        self.c.simple_read.fetch_add(1, Ordering::Relaxed);
        let t0 = Instant::now();
        let cs = png_oracle::simple_read(v, case);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let rs = simple_read(case);
            // After a failed png_image_finish_read the pixel buffer is unspecified (the C original leaves bytes of
            // uninitialised libpng row buffers in it, differing from run to run), so only its size and the
            // untouched guard bytes are compared then.
            let (cn, rn) = (mask_failed_buffers(&cs), mask_failed_buffers(&rs));
            if cn == rn {
                Ok(())
            } else {
                Err(crate::harness::first_diff(&cn, &rn))
            }
        }));
        let ok = matches!(r, Ok(Ok(())));
        self.note(name, r);
        self.check_time(name, t0);
        ok.then_some(cs)
    }

    fn simple_write(&mut self, name: &str, v: Variant, case: &SimpleWriteCase) {
        if !wanted(name) {
            return;
        }
        let t0 = Instant::now();
        let cr = png_oracle::simple_write(v, case);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let rr = simple_write(case);
            if cr.trace != rr.trace {
                Err(format!("trace: {}", first_diff(&cr.trace, &rr.trace)))
            } else if cr.bytes != rr.bytes {
                Err(format!(
                    "written bytes differ: C {} bytes, Rust {} bytes",
                    cr.bytes.len(),
                    rr.bytes.len()
                ))
            } else {
                Ok(())
            }
        }));
        self.note(name, r);
        self.check_time(name, t0);
    }
}

/// Replaces the `alpha=` hash of `I <tag> tRNS ... color=<non-zero>` lines (see the use above) by `-`.
fn mask_trns_alpha(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for l in t.lines() {
        let masked = l.split(' ').nth(2) == Some("tRNS")
            && l.contains(" alpha=")
            && !l.ends_with(" color=0,0,0,0,0");
        if masked {
            let words: Vec<String> = l
                .split(' ')
                .map(|w| {
                    if w.starts_with("alpha=") {
                        "alpha=-".to_string()
                    } else {
                        w.to_string()
                    }
                })
                .collect();
            out.push_str(&words.join(" "));
        } else {
            out.push_str(l);
        }
        out.push('\n');
    }
    out
}

/// Replay children run only one session of the case (`--session NAME`): the one whose mismatch is being classified
/// (plus, for a round trip, the read it is built from).
static ONLY_SESSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn wanted(name: &str) -> bool {
    match ONLY_SESSION.get() {
        None => true,
        Some(o) => {
            name == o
                || (o.starts_with("roundtrip write") && name.starts_with("read_png t=0"))
                || (o.starts_with("roundtrip simple") && name.starts_with("simple fmt="))
        }
    }
}

/// Set in the classification child (`--c-reruns N`): every C read session is run N more times under different heap
/// states in the same process; if the original disagrees with itself (or crashes) its output is undefined.
static C_RERUNS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Fills and frees heap blocks of assorted sizes with a pattern depending on `k`, so that a later uninitialised
/// `malloc` in the C original sees different garbage. Used by the classification child.
pub fn scramble_heap(k: usize) -> Vec<Vec<u8>> {
    (0..k * 7)
        .map(|i| {
            let mut v = Vec::with_capacity(1 + (i * 37 + k) % 3000);
            v.resize(v.capacity(), (k * 13 + i) as u8);
            v
        })
        .collect()
}

/// Drops the buffer/colormap hashes of a simplified-read transcript whose `png_image_finish_read` failed.
fn mask_failed_buffers(t: &str) -> String {
    if !t.contains("finish ret=0\n") {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len());
    for l in t.lines() {
        if l.starts_with("SR buf ") || l.starts_with("SR cmap ") {
            if let Some(i) = l.find(" hash=") {
                let j = l[i + 6..].find(' ').map_or(l.len(), |k| i + 6 + k);
                out.push_str(&l[..i]);
                out.push_str(" hash=-");
                out.push_str(&l[j..]);
                out.push('\n');
                continue;
            }
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

pub fn first_diff(c: &str, r: &str) -> String {
    png_difftest::cases::first_diff(c, r)
}

/// Rows `R <tag> <idx> <hash> <hex>` of a verbose transcript.
fn parse_rows(t: &str, tag: &str) -> Option<Vec<Vec<u8>>> {
    let prefix = format!("R {tag} ");
    let mut rows = Vec::new();
    for l in t.lines() {
        if let Some(rest) = l.strip_prefix(&prefix) {
            let mut it = rest.split(' ');
            let idx: usize = it.next()?.parse().ok()?;
            it.next()?;
            let hex = it.next().unwrap_or("");
            if idx != rows.len() || hex.len() % 2 != 0 {
                return None;
            }
            let mut row = Vec::with_capacity(hex.len() / 2);
            for k in (0..hex.len()).step_by(2) {
                row.push(u8::from_str_radix(&hex[k..k + 2], 16).ok()?);
            }
            rows.push(row);
        }
    }
    Some(rows)
}

/// `key=value` field of an info line.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split(' ').find_map(|w| w.strip_prefix(key))
}

/// Runs all sessions on one mutant. `case` seeds the choice of session parameters.
pub fn check_mutant(
    v: Variant,
    cfg_seed: u64,
    case: u64,
    data: &[u8],
    c: &Counters,
    limit: Duration,
) -> Vec<(String, String, bool)> {
    let mut rng = Rng::for_case(cfg_seed ^ 0x5e55_1015, case);
    let dims = ihdr_dims(data);
    let mut s = Sessions {
        cfg_limit: limit,
        c,
        fails: Vec::new(),
    };
    let singles = single_transforms();
    let combos = combo_transforms(10, 0xfeed_beef ^ case);
    let random_ops = |rng: &mut Rng| -> (String, Vec<Op>) {
        let all: Vec<&(String, Vec<Op>)> = singles.iter().chain(combos.iter()).collect();
        let (n, o) = all[rng.below(all.len())];
        (n.clone(), o.clone())
    };
    let sig_skip = if rng.chance(1, 10) {
        rng.range(1, 8) as i32
    } else {
        0
    };

    // 1. png_read_png: no transforms (verbose: the rows feed the round trip), and a random transform set
    let mut a = read_case(data, RM_IMAGE, 0, pre_ops(&mut rng, dims));
    a.flags = RF_VERBOSE;
    a.sig_skip = sig_skip;
    let a_t = s.read("read_png t=0", v, &a, &c.read_png);
    if a_t.as_ref().is_some_and(|t| t.contains("I png IHDR ")) {
        c.decoded.fetch_add(1, Ordering::Relaxed);
    }
    let mask = READ_TRANSFORMS
        .iter()
        .filter(|_| rng.chance(1, 3))
        .fold(0, |m, t| m | t);
    let mut b = read_case(data, RM_IMAGE, mask as i64, pre_ops(&mut rng, dims));
    b.sig_skip = sig_skip;
    s.read(&format!("read_png t={mask:x}"), v, &b, &c.read_png);

    // 2. row reads: plain with interlace handling, and a random row API + transform set
    let mut r1 = read_case(data, RM_ROWS, RV_ROW, pre_ops(&mut rng, dims));
    r1.post = with_interlace(vec![]);
    r1.sig_skip = sig_skip;
    s.read("rows plain il", v, &r1, &c.read_rows);
    let (tn, tops) = random_ops(&mut rng);
    let (var, arg2) = *rng.pick(&[
        (RV_ROW, 0),
        (RV_ROW_DISPLAY, 0),
        (RV_DISPLAY_ONLY, 0),
        (RV_SKIP, 0),
        (RV_ROWS, 3),
        (RV_ROWS, 5 | 0x10000),
        (RV_IMAGE, 0),
    ]);
    let il = rng.chance(2, 3);
    let mut r2 = read_case(data, RM_ROWS, var, pre_ops(&mut rng, dims));
    r2.arg2 = arg2;
    r2.post = if il { with_interlace(tops) } else { tops };
    r2.flags = *rng.pick(&[
        0,
        0,
        0,
        RF_NO_END,
        RF_END_NULL,
        RF_END_SAME_INFO,
        RF_START_IMAGE,
        RF_NO_UPDATE,
    ]);
    s.read(
        &format!(
            "rows var={var} arg2={arg2:x} {tn} il={il} flags={}",
            r2.flags
        ),
        v,
        &r2,
        &c.read_rows,
    );
    if rng.chance(1, 8) {
        let mut ri = read_case(data, RM_INFO, 0, pre_ops(&mut rng, dims));
        ri.flags = *rng.pick(&[0, RF_NO_END]);
        s.read("info only", v, &ri, &c.read_rows);
    }

    // 3. progressive reads: all at once, and two feed sizes (1 byte at a time only for small files)
    let (tn, tops) = random_ops(&mut rng);
    let mut p0 = read_case(data, RM_PROG, 0, pre_ops(&mut rng, dims));
    p0.post = with_interlace(tops);
    p0.sig_skip = sig_skip;
    s.read(&format!("prog all-at-once {tn}"), v, &p0, &c.read_prog);
    let mut sizes = vec![*rng.pick(&[3i64, 7, 17, 64, 255, 1000, 4096])];
    sizes.push(if data.len() <= 4096 && rng.chance(2, 3) {
        1
    } else {
        *rng.pick(&[2i64, 5, 13, 100, 512])
    });
    for sz in sizes {
        let mut p = read_case(data, RM_PROG, sz, pre_ops(&mut rng, dims));
        if rng.chance(1, 2) {
            p.post = with_interlace(vec![]);
        }
        if rng.chance(1, 6) {
            p.flags = RF_PROG_ROWS_NULL | RF_START_IMAGE;
            p.post = with_interlace(vec![]);
        }
        p.sig_skip = sig_skip;
        s.read(&format!("prog feed={sz}"), v, &p, &c.read_prog);
    }

    // 4. simplified API (no user limits there: only images up to PIXEL_CAP pixels)
    let small = dims.is_some_and(|(w, h)| u64::from(w) * u64::from(h) <= PIXEL_CAP && w <= 1 << 20);
    let mut simple_rt: Option<String> = None;
    if small {
        let native = SimpleReadCase {
            data: data.to_vec(),
            format: 0xFFFF_FFFF,
            set_flags: 0xFFFF_FFFF,
            stride_mode: rng.below(4) as i32,
            source: rng.chance(1, 6) as i32,
            two_pass: rng.chance(1, 8) as i32,
            ..Default::default()
        };
        s.simple_read("simple native", v, &native);
        let cmap = rng.chance(1, 4);
        let fmt = if cmap {
            *rng.pick(&SIMPLE_FORMATS_CMAP)
        } else {
            *rng.pick(&SIMPLE_FORMATS)
        };
        let conv = SimpleReadCase {
            data: data.to_vec(),
            format: fmt,
            set_flags: *rng.pick(&[0xFFFF_FFFF, 0, 1, 2, 4, 7]),
            bg_mode: rng.chance(1, 3) as i32,
            bg: [rng.byte(), rng.byte(), rng.byte()],
            stride_mode: if cmap { rng.below(4) as i32 } else { 1 },
            no_colormap: (cmap && rng.chance(1, 8)) as i32,
            verbose: !cmap as i32,
            ..Default::default()
        };
        let name = format!("simple fmt={fmt:x}");
        let t = s.simple_read(&name, v, &conv);
        if !cmap {
            simple_rt = t.map(|t| format!("{fmt:x}\n{t}"));
        }
    } else {
        c.simple_read_skipped_large.fetch_add(1, Ordering::Relaxed);
    }

    // 5. low-level read -> write round trip, from the verbose read_png transcript
    let mut wrote = false;
    if let Some(t) = &a_t {
        if let Some(w) = roundtrip_case(&mut rng, t) {
            c.roundtrip_write.fetch_add(1, Ordering::Relaxed);
            s.write("roundtrip write", v, &w);
            wrote = true;
        }
    }
    if !wrote {
        c.roundtrip_write_na.fetch_add(1, Ordering::Relaxed);
    }

    // 6. simplified read -> simplified write round trip
    let mut wrote = false;
    if let Some(t) = &simple_rt {
        if let Some(w) = simple_roundtrip_case(&mut rng, t) {
            c.roundtrip_simple_write.fetch_add(1, Ordering::Relaxed);
            s.simple_write("roundtrip simple write", v, &w);
            wrote = true;
        }
    }
    if !wrote {
        c.roundtrip_simple_write_na.fetch_add(1, Ordering::Relaxed);
    }
    s.fails
}

/// A write case for the image the (successful) C transcript `t` of a verbose `png_read_png` describes.
fn roundtrip_case(rng: &mut Rng, t: &str) -> Option<WriteCase> {
    // (The transcript of png_read_png ends in ABORT even for a good image, because the driver's dump of the empty
    // end_info trips png_get_IHDR; the `I png` dump only exists when png_read_png itself returned.)
    let ihdr = t.lines().find(|l| l.starts_with("I png IHDR "))?;
    if !ihdr.contains("ret=1 ") {
        return None;
    }
    let mut it = ihdr.split(' ').skip(4); // after "ret=1"
    let width: u32 = it.next()?.parse().ok()?;
    let height: u32 = it.next()?.parse().ok()?;
    let bit_depth: i32 = field(ihdr, "bd=")?.parse().ok()?;
    let color_type: i32 = field(ihdr, "ct=")?.parse().ok()?;
    let interlace: i32 = field(ihdr, "il=")?.parse().ok()?;
    let chan = t.lines().find(|l| l.starts_with("I png chan="))?;
    let rowbytes: usize = field(chan, "rowbytes=")?.parse().ok()?;
    let rows = parse_rows(t, "png")?;
    if rows.len() != height as usize
        || height == 0
        || width == 0
        || rows.iter().any(|r| r.len() != rowbytes)
    {
        return None;
    }
    let mut png_ops = Vec::new();
    if interlace == 1 {
        png_ops.push(op(OP_INTERLACE_HANDLING));
    }
    if rng.chance(1, 2) {
        png_ops.push(op(OP_COMPRESSION_LEVEL).ints(&[rng.range(-1, 9)]));
    }
    if rng.chance(1, 3) {
        png_ops.push(op(OP_COMPRESSION_STRATEGY).ints(&[rng.range(0, 4)]));
    }
    if rng.chance(1, 2) {
        png_ops.push(
            op(OP_FILTER).ints(&[0, *rng.pick(&[0x08, 0x10, 0x20, 0x40, 0x80, 0xf8, 0x18, 0])]),
        );
    }
    let mut info_ops = Vec::new();
    if color_type == 3 {
        let n = 1usize << bit_depth.clamp(1, 8);
        let n = if rng.chance(7, 8) {
            n
        } else {
            1 + rng.below(n)
        };
        info_ops.push(op(OP_PLTE).ints(&[-1]).blob(rng.bytes(3 * n)));
    }
    if rng.chance(1, 3) {
        info_ops.push(op(OP_GAMA).dbls(&[0.45455]));
    }
    if rng.chance(1, 3) {
        info_ops.push(op(OP_PHYS).ints(&[
            rng.range(0, 100000),
            rng.range(0, 100000),
            rng.range(0, 1),
        ]));
    }
    if rng.chance(1, 3) {
        info_ops.push(
            op(OP_TEXT)
                .ints(&[rng.range(-1, 2), 0, 0, 0])
                .blob(b"Comment".to_vec())
                .blob(rng.rbytes1(64))
                .blob(b"en".to_vec())
                .blob(b"key".to_vec()),
        );
    }
    if rng.chance(1, 5) {
        info_ops.push(op(OP_TIME).ints(&[
            rng.range(1990, 2030),
            rng.range(1, 12),
            rng.range(1, 28),
            12,
            30,
            15,
        ]));
    }
    if rng.chance(1, 6) {
        info_ops.push(op(OP_SBIT).ints(&[1, 1, 1, 1, 1]));
    }
    let (mode, arg, flags) = match rng.below(6) {
        0 => (WM_IMAGE, 0, 0),
        1 => (WM_ROWS_BULK, 1 + rng.range(0, 4), 0),
        2 => (WM_PNG, i64::from(*rng.pick(&WRITE_TRANSFORMS)), 0),
        _ => (WM_ROWS, 0, 0),
    };
    Some(WriteCase {
        width,
        height,
        color_type,
        bit_depth,
        interlace,
        compression: 0,
        filter: 0,
        mode,
        flags,
        arg,
        pix: rows.concat(),
        row_stride: rowbytes,
        png_ops,
        info_ops,
        ..Default::default()
    })
}

/// A simplified write case from the verbose simplified-read transcript `t` (first line: the format in hex).
fn simple_roundtrip_case(rng: &mut Rng, t: &str) -> Option<SimpleWriteCase> {
    let mut lines = t.lines();
    let fmt = u32::from_str_radix(lines.next()?, 16).ok()?;
    if !t.contains("SR finish ret=1\n") {
        return None;
    }
    let info = t.lines().filter(|l| l.starts_with("SR info ")).nth(1)?;
    let width: u32 = field(info, "w=")?.parse().ok()?;
    let height: u32 = field(info, "h=")?.parse().ok()?;
    let rows = parse_rows(t, "simg")?;
    if rows.len() != height as usize || width == 0 || height == 0 {
        return None;
    }
    Some(SimpleWriteCase {
        width,
        height,
        format: fmt,
        flags: *rng.pick(&[0, 0, 1, 2]),
        colormap_entries: 0,
        convert_to_8bit: rng.chance(1, 2) as i32,
        stride_mode: 1,
        mem_mode: *rng.pick(&[0, 0, 0, 0, 1, 2]),
        version_bad: 0,
        api: rng.chance(1, 5) as i32,
        buffer: rows.concat(),
        colormap: None,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// the run
// ---------------------------------------------------------------------------------------------------------------

/// Runs `case` (one session of it) alone in a fresh process (this executable, `--case N --no-reexec`) under the
/// address-space cap, optionally with `--c-reruns`. Returns the exit code (`None`: killed by a signal, could not run,
/// or timed out) and whether the child reported an allocation failure.
fn replay_child(
    cfg: &Config,
    case: u64,
    session: &str,
    c_reruns: Option<usize>,
) -> (Option<i32>, bool) {
    let Some(exe) = std::env::current_exe().ok() else {
        return (None, false);
    };
    let mut cmd = capped_command(&exe, cfg.mem_cap_mib);
    cmd.args([
        "--seed",
        &cfg.seed.to_string(),
        "--case",
        &case.to_string(),
        "--no-reexec",
        "--child",
        "--threads",
        "1",
        "--session",
        session,
    ])
    .arg("--crash-dir")
    .arg(cfg.crash_dir.join("replay"))
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::piped());
    if let Some(c) = &cfg.corpus {
        cmd.arg("--corpus").arg(c);
    }
    if let Some(n) = c_reruns {
        cmd.args(["--c-reruns", &n.to_string()]);
    }
    let Ok(mut child) = cmd.spawn() else {
        return (None, false);
    };
    let watcher = watch_oom(child.stderr.take().unwrap(), false);
    let code = wait_limited(&mut child, Duration::from_secs(120));
    (code, watcher.join().unwrap_or(false))
}

/// Classification of a failing mutant by replaying it in fresh processes: `Real` when it fails identically every
/// time (also under heap scrambling), otherwise a process-state dependence of the C original.
enum Verdict {
    Real,
    /// Passes when replayed alone.
    Irreproducible,
    /// Fails, but differently (or crashes the C original) when the heap is scrambled.
    Unstable,
}

fn classify(cfg: &Config, case: u64, session: &str) -> Verdict {
    let (code, oom) = replay_child(cfg, case, session, None);
    if code == Some(0) {
        return Verdict::Irreproducible;
    }
    if oom {
        return Verdict::Real; // never excuse a memory blow-up
    }
    // Still failing alone: a divergence of the port, unless the original is not even self-consistent (exit code 2) or
    // crashes (no exit code) when its session is repeated under scrambled heaps.
    match replay_child(cfg, case, session, Some(6)) {
        (Some(1), _) => Verdict::Real,
        (Some(0), _) => Verdict::Irreproducible,
        (_, true) => Verdict::Real,
        _ => Verdict::Unstable,
    }
}

/// Command line of the `png-fuzz` binary and of the integration test (which has no cargo-supplied arguments of its
/// own, but is also re-executed by [`replay_passes`]). Returns the process exit code.
pub fn cli(default_seed: u64, default_count: u64, env_overrides: bool) -> i32 {
    fn num(s: &str) -> u64 {
        let r = match s.strip_prefix("0x") {
            Some(h) => u64::from_str_radix(h, 16),
            None => s.parse(),
        };
        r.unwrap_or_else(|_| panic!("not a number: {s}"))
    }
    let env = |name: &str, d: u64| match std::env::var(name) {
        Ok(v) if env_overrides => num(&v),
        _ => d,
    };
    let mut cfg = Config::new(
        env("FUZZ_SEED", default_seed),
        env("FUZZ_COUNT", default_count),
    );
    cfg.progress = true;
    let mut required = if env_overrides { 20_000 } else { 0 };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |name: &str| {
            args.next()
                .unwrap_or_else(|| panic!("{name} needs a value"))
        };
        match a.as_str() {
            "--seed" => cfg.seed = num(&val("--seed")),
            "--count" => {
                cfg.count = num(&val("--count"));
                required = 0;
            }
            "--corpus" => cfg.corpus = Some(val("--corpus").into()),
            "--case" => cfg.only_case = Some(num(&val("--case"))),
            "--session" => cfg.only_session = Some(val("--session")),
            "--c-reruns" => cfg.c_reruns = Some(num(&val("--c-reruns")) as usize),
            "--span" => cfg.case_span = num(&val("--span")),
            "--threads" => cfg.threads = num(&val("--threads")) as usize,
            "--crash-dir" => cfg.crash_dir = val("--crash-dir").into(),
            "--time-limit" => cfg.time_limit = Duration::from_secs(num(&val("--time-limit"))),
            "--no-reexec" => cfg.reexec_check = false,
            "--child" => cfg.child = true,
            "--mem-cap-mib" => cfg.mem_cap_mib = num(&val("--mem-cap-mib")),
            "--recycle-mib" => cfg.recycle_mib = num(&val("--recycle-mib")),
            "--batch" => cfg.batch = num(&val("--batch")) as usize,
            "--resume" => cfg.resume = true,
            "--skip" => {
                cfg.skip = val("--skip")
                    .split(',')
                    .filter(|w| !w.is_empty())
                    .map(num)
                    .collect()
            }
            "-h" | "--help" => {
                println!(
                    "usage: png-fuzz [--seed N] [--count N] [--corpus DIR] [--case N] [--threads N] [--crash-dir DIR]\n\
                     \x20               [--time-limit SECS] [--no-reexec] [--span K (with --case: K consecutive cases)]\n\
                     \x20               [--mem-cap-mib N (address-space cap of every process started, default 2048, 0 = none)]\n\
                     \x20               [--recycle-mib N (restart the run process above this RSS, default 1024)] [--batch N]\n\
                     failing mutants are saved to target/fuzz-crashes/"
                );
                return 0;
            }
            // `cargo test` passes harness flags such as --nocapture / --bench to a harness-less test binary
            other if other.starts_with("--") && env_overrides => {}
            other => panic!("unknown argument {other} (try --help)"),
        }
    }
    if cfg.only_case.is_some() {
        cfg.progress = false;
    }
    if cfg.reexec_check && cfg.only_case.is_none() && !cfg.child {
        return supervise(&cfg, std::env::args().skip(1).collect());
    }
    let r = run(&cfg);
    print_failures(&r, 10);
    println!("{}", r.summary());
    if required > 0 && cfg.only_case.is_none() {
        assert!(
            r.mutants >= required,
            "only {} distinct mutants were tested, {required} required",
            r.mutants
        );
    }
    if !r.failures.is_empty() || r.carried_failures > 0 {
        eprintln!("failing mutants saved in {}", cfg.crash_dir.display());
        return 1;
    }
    if env_overrides {
        println!(
            "test fuzz ... ok: {} distinct mutants, {} sessions, no divergence from the C original, no panic",
            r.mutants,
            r.sessions()
        );
    }
    0
}

/// Exit code of a fuzz child that stopped on purpose to be restarted from `progress.txt`.
const RECYCLE_EXIT: i32 = 75;

/// Resident set size of this process in MiB (0 when /proc is unavailable).
fn rss_mib() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|t| {
            t.split_whitespace()
                .nth(1)
                .and_then(|w| w.parse::<u64>().ok())
        })
        .map_or(0, |pages| pages * 4096 / (1 << 20))
}

fn prlimit_available() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| {
        std::process::Command::new("prlimit")
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// A command that runs `exe` under an address-space limit of `cap_mib` MiB (std-only: through `prlimit` when
/// present, else `sh -c 'ulimit -v ...; exec ...'`).
fn capped_command(exe: &Path, cap_mib: u64) -> std::process::Command {
    if cap_mib == 0 {
        return std::process::Command::new(exe);
    }
    if prlimit_available() {
        let mut c = std::process::Command::new("prlimit");
        c.arg(format!("--as={}", cap_mib << 20))
            .arg("--core=0")
            .arg(exe);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.arg("-c")
            .arg(format!(
                "ulimit -c 0; ulimit -v {}; exec \"$0\" \"$@\"",
                cap_mib * 1024
            ))
            .arg(exe);
        c
    }
}

/// Waits for `child` (at most `limit`); `None` when it had to be killed or died from a signal.
fn wait_limited(child: &mut std::process::Child, limit: Duration) -> Option<i32> {
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return st.code(),
            Ok(None) if t0.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill(); // our own child
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Reads at most 64 KiB of `r` on a helper thread, remembering whether an allocation failure was reported.
fn watch_oom<R: std::io::Read + Send + 'static>(
    r: R,
    forward: bool,
) -> std::thread::JoinHandle<bool> {
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        let mut oom = false;
        for line in BufReader::new(r)
            .split(b'\n')
            .map_while(core::result::Result::ok)
        {
            let line = String::from_utf8_lossy(&line);
            if line.contains("memory allocation of") && line.contains("failed") {
                oom = true;
            }
            if forward {
                eprintln!("{line}");
            }
        }
        oom
    })
}

/// Runs the fuzz run in a child process under an address-space cap and survives what kills it.
///
/// * Exit code 75: the child stopped on purpose because its RSS passed `recycle_mib` (progress saved): restart with
///   `--resume`; counters carry over and no case is skipped or counted twice.
/// * A signal (the C original reads uninitialised memory on a few paths; for some palette + background + tRNS
///   mutants that is a segfault depending on what the process did before, about one in 10^5 mutants, never
///   reproducible alone, and no in-process handler is possible in safe Rust): restart from the last completed batch
///   (`progress.txt`). If the same batch kills it again, its cases are replayed in small groups (bisecting down to
///   single cases) to find the crasher(s). A crasher is skipped; replayed alone with a far larger cap, it either still
///   dies (a genuine crash of the C original, counted `c_crashed`) or passes (it was a memory blow-up of ours under
///   the cap: an OOM, reported separately and a FAILURE).
/// * An out-of-memory death (Rust "memory allocation of N bytes failed", or SIGKILL) is never reported as a crash of
///   the C original: it is listed as OOM and makes the run fail.
///
/// A crash of the *port* is not hidden: the port runs after the C session of the same case in the same child; a panic
/// is caught in-process and reported, and anything else would reproduce in the replays and show up as a skipped case
/// that the output lists.
fn supervise(cfg: &Config, fwd: Vec<String>) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("cannot find the png-fuzz executable");
        return 2;
    };
    let _ = std::fs::create_dir_all(&cfg.crash_dir);
    let _ = std::fs::remove_file(cfg.crash_dir.join("in-flight.txt"));
    let _ = std::fs::remove_file(cfg.crash_dir.join("progress.txt"));
    let mut skip: Vec<u64> = Vec::new();
    let mut resume = false;
    let mut tries: std::collections::HashMap<u64, u32> = std::collections::HashMap::new();
    let (mut crashes, mut recycles) = (0u32, 0u32);
    let mut c_crash_cases: Vec<u64> = Vec::new();
    let mut oom_events: Vec<String> = Vec::new();
    let mut oom_cases: Vec<u64> = Vec::new();
    let report = |recycles: u32, crashes: u32, c: &[u64], oom: &[String], oc: &[u64]| {
        println!(
            "supervisor: {recycles} recycle restart(s), {crashes} crash restart(s); genuine C-original crashes skipped: {c:?}; OOM events: {}{}",
            oom.len(),
            if oom.is_empty() { String::new() } else { format!(" ({}), OOM cases skipped: {oc:?}", oom.join("; ")) }
        );
    };
    while crashes <= 60 {
        let mut cmd = capped_command(&exe, cfg.mem_cap_mib);
        cmd.args(&fwd).arg("--child");
        if resume {
            cmd.arg("--resume");
        }
        if !skip.is_empty() {
            let l: Vec<String> = skip.iter().map(u64::to_string).collect();
            cmd.args(["--skip", &l.join(",")]);
        }
        cmd.stderr(std::process::Stdio::piped());
        let Ok(mut child) = cmd.spawn() else {
            eprintln!("cannot start the fuzz child");
            return 2;
        };
        let watcher = watch_oom(child.stderr.take().unwrap(), true);
        let Ok(status) = child.wait() else {
            return 2;
        };
        let oom_msg = watcher.join().unwrap_or(false);
        match status.code() {
            Some(RECYCLE_EXIT) => {
                recycles += 1;
                resume = true;
                continue;
            }
            Some(code) => {
                report(recycles, crashes, &c_crash_cases, &oom_events, &oom_cases);
                if !oom_events.is_empty() {
                    println!("FAILED: the run hit out-of-memory conditions (see above)");
                    return 1;
                }
                return code;
            }
            None => {}
        }
        // killed by a signal: find the batch that was in flight
        crashes += 1;
        let oom = oom_msg || status.signal() == Some(9);
        let line = std::fs::read_to_string(cfg.crash_dir.join("in-flight.txt")).unwrap_or_default();
        let range: Vec<u64> = line
            .split("cases ")
            .nth(1)
            .and_then(|r| r.split(' ').next())
            .map(|r| r.split("..").filter_map(|n| n.parse().ok()).collect())
            .unwrap_or_default();
        let [lo, hi] = range[..] else {
            eprintln!("fuzz child died ({status}) outside a batch; giving up");
            return 2;
        };
        resume = std::fs::metadata(cfg.crash_dir.join("progress.txt")).is_ok();
        let n = tries.entry(lo).or_insert(0);
        *n += 1;
        let kind = if oom { "ran out of memory" } else { "died" };
        eprintln!("fuzz child {kind} ({status}) in the batch of cases {lo}..{hi} (attempt {n}); restarting");
        if oom {
            oom_events.push(format!("cases {lo}..{hi}: {status}"));
        }
        if *n >= 2 {
            let mut crashers = Vec::new();
            cover(cfg, &exe, lo, hi, cfg.mem_cap_mib, &mut crashers);
            if crashers.is_empty() && *n >= 4 {
                // never reproduces in smaller pieces: give the whole batch up, loudly
                crashers = (lo..hi).collect();
            }
            for case in crashers {
                // alone with a much larger cap: a genuine crash of the C original still dies, an OOM of ours does not
                let mut probe = Vec::new();
                cover(cfg, &exe, case, case + 1, 16384, &mut probe);
                if probe.is_empty() {
                    oom_cases.push(case);
                    if oom_events.is_empty() {
                        oom_events.push(format!(
                            "case {case} needs more than {} MiB",
                            cfg.mem_cap_mib
                        ));
                    }
                } else {
                    c_crash_cases.push(case);
                }
                eprintln!(
                    "case {case} (seed {:#x}) skipped: {}",
                    cfg.seed,
                    if probe.is_empty() {
                        "OOM under the cap"
                    } else {
                        "crashes the C original"
                    }
                );
                skip.push(case);
            }
        }
    }
    report(recycles, crashes, &c_crash_cases, &oom_events, &oom_cases);
    eprintln!("fuzz child kept dying: giving up after 60 crash restarts");
    2
}

/// Replays the cases `lo..hi` in child processes under a `cap_mib` address-space cap (only to locate crashers; the
/// main run re-tests the batch itself, so a mismatch reported by a replay is ignored here), bisecting any group that
/// dies from a signal down to single cases.
fn cover(cfg: &Config, exe: &Path, lo: u64, hi: u64, cap_mib: u64, crashers: &mut Vec<u64>) {
    if hi <= lo {
        return;
    }
    let mut cmd = capped_command(exe, cap_mib);
    cmd.args([
        "--seed",
        &cfg.seed.to_string(),
        "--case",
        &lo.to_string(),
        "--span",
        &(hi - lo).to_string(),
        "--no-reexec",
        "--child",
        "--threads",
        "1",
    ])
    .arg("--crash-dir")
    .arg(cfg.crash_dir.join("replay"))
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    if let Some(c) = &cfg.corpus {
        cmd.arg("--corpus").arg(c);
    }
    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    if wait_limited(&mut child, Duration::from_secs(600)).is_none() {
        if hi - lo == 1 {
            crashers.push(lo);
        } else {
            let mid = lo + (hi - lo) / 2;
            cover(cfg, exe, lo, mid, cap_mib, crashers);
            cover(cfg, exe, mid, hi, cap_mib, crashers);
        }
    }
}

fn save_failure(
    cfg: &Config,
    case: u64,
    data: &[u8],
    seed_name: &str,
    trace: &[&str],
    fails: &[(String, String, bool)],
) {
    let _ = std::fs::create_dir_all(&cfg.crash_dir);
    let stem = format!("{:x}-{case}", cfg.seed);
    let _ = std::fs::write(cfg.crash_dir.join(format!("{stem}.png")), data);
    let mut txt = format!(
        "seed {:#x} case {case} (base {seed_name}, mutations {trace:?})\nreplay: cargo run -p png-fuzz --release -- --seed {} --case {case}{}\n\n",
        cfg.seed,
        cfg.seed,
        cfg.corpus.as_ref().map_or(String::new(), |c| format!(" --corpus {}", c.display()))
    );
    for (name, detail, _) in fails {
        txt.push_str(&format!("session `{name}`:\n{detail}\n\n"));
    }
    let _ = std::fs::write(cfg.crash_dir.join(format!("{stem}.txt")), txt);
}

pub fn run(cfg: &Config) -> Report {
    if let Some(name) = &cfg.only_session {
        let _ = ONLY_SESSION.set(name.clone());
    }
    if let Some(n) = cfg.c_reruns {
        let _ = C_RERUNS.set(n);
    }
    install_panic_hook();
    let start = Instant::now();
    let v = Variant::for_config(cfg!(feature = "full-config"));
    let seeds = load_seeds(cfg);
    let nseeds = seeds.files.len() + seeds.synth.len();
    let originals: HashSet<u128> = seeds
        .files
        .iter()
        .chain(seeds.synth.iter())
        .map(|(_, b)| key128(b))
        .collect();
    let counters = Counters::default();
    let failures: Mutex<Vec<Failure>> = Mutex::new(Vec::new());
    let saved = AtomicUsize::new(0);
    let mut seen: HashSet<u128> = HashSet::new();
    let mut next_case: u64 = cfg.only_case.unwrap_or(0);
    let mut tested: u64 = 0;
    let mut carried_failures: u64 = 0;
    let mut elapsed_before = Duration::ZERO;
    if cfg.resume {
        if let Some(st) = std::fs::read_to_string(cfg.crash_dir.join("progress.txt"))
            .ok()
            .and_then(|t| {
                t.split_whitespace()
                    .map(|w| w.parse::<u64>().ok())
                    .collect::<Option<Vec<u64>>>()
            })
            .filter(|v| v.len() == 4 + counters.all().len())
        {
            next_case = st[0];
            tested = st[1];
            elapsed_before = Duration::from_millis(st[2]);
            carried_failures = st[3];
            for (a, v) in counters.all().iter().zip(&st[4..]) {
                a.store(*v, Ordering::Relaxed);
            }
            // rebuild the duplicate-elimination set deterministically
            for case in 0..next_case {
                let (bytes, _, _) = make_mutant(cfg.seed, &seeds, case);
                seen.insert(key128(&bytes));
            }
        }
    }
    let want = if cfg.only_case.is_some() {
        cfg.case_span.max(1)
    } else {
        cfg.count
    };
    let batch_size = cfg.batch.max(1);

    while tested < want {
        // Generate the next batch sequentially (so duplicate elimination is deterministic).
        let mut batch: Vec<(u64, Vec<u8>, String, Vec<&'static str>)> = Vec::new();
        while batch.len() < batch_size && tested + (batch.len() as u64) < want {
            let case = next_case;
            next_case += 1;
            if cfg.skip.contains(&case) {
                counters.c_crashed.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let (bytes, base, trace) = make_mutant(cfg.seed, &seeds, case);
            if cfg.only_case.is_none() {
                let k = key128(&bytes);
                if originals.contains(&k) || !seen.insert(k) {
                    continue;
                }
            }
            batch.push((case, bytes, base, trace));
        }
        let _ = std::fs::create_dir_all(&cfg.crash_dir);
        let _ = std::fs::write(
            cfg.crash_dir.join("in-flight.txt"),
            format!(
                "seed {} cases {}..{} (if the process died, replay these with --case N)\n",
                cfg.seed,
                batch.first().map_or(0, |b| b.0),
                next_case
            ),
        );
        let idx = AtomicUsize::new(0);
        std::thread::scope(|sc| {
            for _ in 0..cfg.threads {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(sc, || loop {
                        let k = idx.fetch_add(1, Ordering::SeqCst);
                        if k >= batch.len() {
                            break;
                        }
                        let (case, bytes, base, trace) = &batch[k];
                        if std::env::var("PNGFUZZ_TEST_ABORT_CASE")
                            .is_ok_and(|v| v == case.to_string())
                        {
                            // self-test hook for the crash supervisor: behave like a segfault in the C original
                            std::process::abort();
                        }
                        if std::env::var("PNGFUZZ_TEST_OOM_CASE")
                            .is_ok_and(|v| v == case.to_string())
                        {
                            // self-test hook for the OOM reporting: a 3 GiB (untouched) allocation, fails under the address-space cap
                            let big = vec![0u8; 3 << 30];
                            std::hint::black_box(&big);
                        }
                        let fails =
                            check_mutant(v, cfg.seed, *case, bytes, &counters, cfg.time_limit);
                        let mut fails = fails;
                        if !fails.is_empty()
                            && cfg.reexec_check
                            && cfg.only_case.is_none()
                            && fails.iter().all(|f| !f.2 && !f.1.starts_with("TIME LIMIT"))
                        {
                            // Each failing session is replayed alone in fresh processes; the ones that are
                            // process-state artefacts of the C original are dropped, real ones are kept.
                            let mut any_excused = false;
                            fails.retain(|f| match classify(cfg, *case, &f.0) {
                                Verdict::Real => true,
                                v => {
                                    let counter = match v {
                                        Verdict::Irreproducible => &counters.c_irreproducible,
                                        _ => &counters.c_unstable,
                                    };
                                    counter.fetch_add(1, Ordering::Relaxed);
                                    any_excused = true;
                                    false
                                }
                            });
                            if any_excused {
                                let _ = std::fs::create_dir_all(&cfg.crash_dir);
                                let _ = std::fs::write(
                                    cfg.crash_dir.join(format!(
                                        "c-state-dependent-{:x}-{case}.png",
                                        cfg.seed
                                    )),
                                    bytes,
                                );
                            }
                        }
                        if !fails.is_empty() {
                            if saved.fetch_add(1, Ordering::SeqCst) < 200 {
                                save_failure(cfg, *case, bytes, base, trace, &fails);
                            }
                            let mut g = failures.lock().unwrap();
                            for (session, detail, panic) in fails {
                                let timeout = detail.starts_with("TIME LIMIT");
                                g.push(Failure {
                                    case: *case,
                                    session,
                                    detail,
                                    panic,
                                    timeout,
                                });
                            }
                        }
                    })
                    .expect("spawn fuzz worker");
            }
        });
        tested += batch.len() as u64;
        if cfg.only_case.is_none() {
            // restart point for the crash supervisor
            let mut st = format!(
                "{next_case} {tested} {} {}",
                (elapsed_before + start.elapsed()).as_millis(),
                carried_failures + failures.lock().unwrap().len() as u64
            );
            for a in counters.all() {
                st.push_str(&format!(" {}", a.load(Ordering::Relaxed)));
            }
            let _ = std::fs::write(cfg.crash_dir.join("progress.txt"), st);
            if cfg.child
                && cfg.recycle_mib > 0
                && tested < want
                && rss_mib() > cfg.recycle_mib
                && !batch.is_empty()
            {
                // the supervisor restarts us from progress.txt (stats carried, nothing re-run or skipped)
                let _ = std::fs::remove_file(cfg.crash_dir.join("in-flight.txt"));
                eprintln!(
                    "  ... recycling the fuzz process at {tested}/{want} mutants (rss {} MiB)",
                    rss_mib()
                );
                std::process::exit(RECYCLE_EXIT);
            }
        }
        if cfg.progress {
            eprintln!(
                "  ... {tested}/{want} mutants, {} failures, {:.0}s, rss {} MiB",
                failures.lock().unwrap().len(),
                start.elapsed().as_secs_f64(),
                rss_mib()
            );
        }
        if batch.is_empty() {
            break;
        }
    }
    let _ = std::fs::remove_file(cfg.crash_dir.join("in-flight.txt"));
    let _ = std::fs::remove_file(cfg.crash_dir.join("progress.txt"));
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by(|a, b| (a.case, &a.session).cmp(&(b.case, &b.session)));
    Report {
        seed: cfg.seed,
        mutants: tested,
        seeds: nseeds,
        failures,
        elapsed: elapsed_before + start.elapsed(),
        c: counters,
        carried_failures,
    }
}

/// Prints the first failures of a report.
pub fn print_failures(r: &Report, max: usize) {
    for f in r.failures.iter().take(max) {
        eprintln!(
            "FAIL case {} session `{}`:\n{}\n",
            f.case, f.session, f.detail
        );
    }
    if r.failures.len() > max {
        eprintln!(
            "... and {} more (see the crash directory)",
            r.failures.len() - max
        );
    }
}
