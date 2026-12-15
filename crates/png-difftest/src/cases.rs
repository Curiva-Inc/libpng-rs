//! Case generators and the comparison harness shared by the difftest integration tests.
use crate::exec;
use png_oracle::ops::*;
use png_oracle::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Oracle variant paired with this build's `full-config` feature.
pub fn oracle_variant() -> Variant {
    Variant::for_config(cfg!(feature = "full-config"))
}

/// Deterministic xorshift for reproducible "random" combinations.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

pub fn op(code: i32) -> Op {
    Op::new(code)
}

/// First difference of two transcripts, with a little context.
pub fn first_diff(c: &str, r: &str) -> String {
    let (cl, rl): (Vec<&str>, Vec<&str>) = (c.lines().collect(), r.lines().collect());
    for k in 0..cl.len().max(rl.len()) {
        let (a, b) = (cl.get(k), rl.get(k));
        if a != b {
            let ctx: Vec<&str> = cl[k.saturating_sub(3)..k.min(cl.len())].to_vec();
            return format!(
                "line {k}:\n  C   : {}\n  Rust: {}\n  context before:\n    {}",
                a.map_or("<end>", |s| &s[..s.len().min(300)]),
                b.map_or("<end>", |s| &s[..s.len().min(300)]),
                ctx.join("\n    ")
            );
        }
    }
    "identical".to_string()
}

/// With `DIFFTEST_DUMP=<dir>`, writes both transcripts of a mismatching case there (`N.c.txt`, `N.rust.txt`).
fn dump_pair(c: &str, r: &str) {
    if let Ok(d) = std::env::var("DIFFTEST_DUMP") {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(format!("{d}/{n}.c.txt"), c);
        let _ = std::fs::write(format!("{d}/{n}.rust.txt"), r);
    }
}

pub fn compare_read(v: Variant, c: &ReadCase) -> Result<(), String> {
    let cs = read_session(v, c);
    let rs = exec::read_session(c);
    if cs == rs {
        Ok(())
    } else {
        dump_pair(&cs, &rs);
        Err(first_diff(&cs, &rs))
    }
}

pub fn compare_write(v: Variant, c: &WriteCase) -> Result<(), String> {
    let cr = write_session(v, c);
    let rr = exec::write_session(c);
    if cr.trace != rr.trace {
        return Err(format!("trace: {}", first_diff(&cr.trace, &rr.trace)));
    }
    if cr.bytes != rr.bytes {
        let at = cr
            .bytes
            .iter()
            .zip(rr.bytes.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(cr.bytes.len().min(rr.bytes.len()));
        return Err(format!(
            "bytes differ: C {} bytes, Rust {} bytes, first difference at {}",
            cr.bytes.len(),
            rr.bytes.len(),
            at
        ));
    }
    Ok(())
}

/// Runs `f` over all items on up to 4 threads; returns the failures `(name, message)`.
pub fn run_parallel<T: Sync>(
    items: &[(String, T)],
    f: impl Fn(&T) -> Result<(), String> + Sync,
) -> Vec<(String, String)> {
    let filter = std::env::var("DIFFTEST_FILTER").ok();
    let next = AtomicUsize::new(0);
    let fails = Mutex::new(Vec::new());
    let nthreads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 4);
    std::thread::scope(|s| {
        for _ in 0..nthreads {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                if k >= items.len() {
                    break;
                }
                let (name, item) = &items[k];
                if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
                    continue;
                }
                // A panic of the port is a failure of that case, not of the run.
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(item)));
                match r {
                    Ok(Ok(())) => {}
                    Ok(Err(m)) => fails.lock().unwrap().push((name.clone(), m)),
                    Err(_) => fails
                        .lock()
                        .unwrap()
                        .push((name.clone(), "rs-libpng PANICKED".to_string())),
                }
            });
        }
    });
    let mut v = fails.into_inner().unwrap();
    v.sort();
    v
}

pub fn report(what: &str, total: usize, fails: &[(String, String)]) {
    eprintln!("{what}: {total} cases, {} mismatches", fails.len());
    let mut groups: std::collections::BTreeMap<String, usize> = Default::default();
    for (n, _) in fails {
        let mut w = n.split(' ');
        let key = format!("{} {}", w.next().unwrap_or(""), w.next().unwrap_or(""));
        *groups.entry(key).or_default() += 1;
    }
    for (k, c) in &groups {
        eprintln!("  group {k}: {c}");
    }
    for (n, m) in fails.iter().take(12) {
        eprintln!("MISMATCH {n}\n{m}\n");
    }
    assert!(
        fails.is_empty(),
        "{what}: {} of {total} cases differ from the C original (first 25 printed above)",
        fails.len()
    );
}

// ---------------------------------------------------------------------------------------------------------------
// transform sets
// ---------------------------------------------------------------------------------------------------------------

const GAMMA_FILE: i64 = 2;

fn color16(gray: i64) -> [i64; 5] {
    [0, gray, gray, gray, gray]
}

fn bg(code: i64, need_expand: i64, gamma: f64, file_bkgd: bool, c: [i64; 5]) -> Op {
    let mut o = op(OP_BACKGROUND)
        .ints(&[
            c[0],
            c[1],
            c[2],
            c[3],
            c[4],
            code,
            need_expand,
            file_bkgd as i64,
        ])
        .dbls(&[gamma]);
    o.i[7] = file_bkgd as i64;
    o
}

/// Single transforms (post ops, in a read session before `png_read_update_info`).
pub fn single_transforms() -> Vec<(String, Vec<Op>)> {
    let mut v: Vec<(String, Vec<Op>)> = Vec::new();
    let mut add = |n: &str, ops: Vec<Op>| v.push((n.to_string(), ops));
    add("none", vec![]);
    for (n, c) in [
        ("expand", OP_EXPAND),
        ("palette_to_rgb", OP_PALETTE_TO_RGB),
        ("expand_gray", OP_EXPAND_GRAY_1_2_4_TO_8),
        ("trns_to_alpha", OP_TRNS_TO_ALPHA),
        ("expand_16", OP_EXPAND_16),
        ("gray_to_rgb", OP_GRAY_TO_RGB),
        ("strip_16", OP_STRIP_16),
        ("scale_16", OP_SCALE_16),
        ("strip_alpha", OP_STRIP_ALPHA),
        ("packing", OP_PACKING),
        ("packswap", OP_PACKSWAP),
        ("swap", OP_SWAP),
        ("bgr", OP_BGR),
        ("invert_mono", OP_INVERT_MONO),
        ("swap_alpha", OP_SWAP_ALPHA),
        ("invert_alpha", OP_INVERT_ALPHA),
    ] {
        add(n, vec![op(c)]);
    }
    add("shift-sbit", vec![op(OP_SHIFT).ints(&[0, 0, 0, 0, 0, 1])]);
    add("shift-5", vec![op(OP_SHIFT).ints(&[5, 5, 5, 5, 5, 0])]);
    add("filler-after", vec![op(OP_FILLER).ints(&[0xab, 1])]);
    add("filler-before", vec![op(OP_FILLER).ints(&[0xcd, 0])]);
    add("filler-16-after", vec![op(OP_FILLER).ints(&[0xabcd, 1])]);
    add("add_alpha-after", vec![op(OP_ADD_ALPHA).ints(&[0x7fff, 1])]);
    add(
        "add_alpha-before",
        vec![op(OP_ADD_ALPHA).ints(&[0x1234, 0])],
    );
    for act in 1..=3 {
        add(
            &format!("rgb_to_gray-{act}"),
            vec![op(OP_RGB_TO_GRAY).ints(&[act]).dbls(&[-1.0, -1.0])],
        );
    }
    add(
        "rgb_to_gray-709",
        vec![op(OP_RGB_TO_GRAY).ints(&[2]).dbls(&[0.2126, 0.7152])],
    );
    add(
        "rgb_to_gray-bad",
        vec![op(OP_RGB_TO_GRAY).ints(&[2]).dbls(&[0.9, 0.9])],
    );
    add(
        "rgb_to_gray-fixed",
        vec![op(OP_RGB_TO_GRAY_FIXED).ints(&[3, 21260, 71520])],
    );
    add("gamma-2.2", vec![op(OP_GAMMA).dbls(&[2.2, 0.45455])]);
    add(
        "gamma-file",
        vec![op(OP_GAMMA).ints(&[1]).dbls(&[2.2, 0.45455])],
    );
    add("gamma-linear", vec![op(OP_GAMMA).dbls(&[1.0, 0.45455])]);
    add(
        "gamma-fixed",
        vec![op(OP_GAMMA_FIXED).ints(&[0, 220000, 45455])],
    );
    add(
        "gamma-16",
        vec![op(OP_GAMMA).dbls(&[2.2, 0.45455]), op(OP_EXPAND_16)],
    );
    add(
        "bg-screen",
        vec![
            op(OP_GAMMA).dbls(&[2.2, 0.45455]),
            bg(1, 0, 1.0, false, color16(0x8080)),
        ],
    );
    add(
        "bg-screen-expand",
        vec![
            op(OP_GAMMA).dbls(&[2.2, 0.45455]),
            bg(1, 1, 1.0, false, color16(0x80)),
        ],
    );
    add(
        "bg-file",
        // libpng indexes its 256-entry gamma tables with the raw background value when the background gamma is
        // "file" on a palette image (an out-of-bounds read for values above 255): keep it in range.
        vec![bg(GAMMA_FILE, 0, 0.0, false, color16(0x00a0))],
    );
    add(
        "bg-unique",
        vec![bg(3, 0, 0.5, false, [0, 0x1111, 0x8080, 0xeeee, 0x8080])],
    );
    add(
        "bg-unique-nogamma",
        vec![bg(3, 1, 1.0, false, [2, 0xff, 0x80, 0x00, 0x80])],
    );
    add(
        "bg-fromfile",
        vec![
            op(OP_GAMMA).ints(&[1]).dbls(&[2.2, 0.45455]),
            bg(1, 0, 1.0, true, color16(0xc0c0)),
        ],
    );
    add("bg-unknown", vec![bg(0, 0, 1.0, false, color16(0x8080))]);
    add(
        "bg-fixed",
        vec![op(OP_BACKGROUND_FIXED).ints(&[0, 0xff, 0xff, 0xff, 0xff, 3, 1, 0, 100000])],
    );
    for (n, mode) in [
        ("png", 0),
        ("standard", 1),
        ("optimized", 2),
        ("broken", 3),
        ("bad", 7),
    ] {
        for (gn, g) in [("sRGB", -1.0), ("linear", 1.0), ("2.2", 2.2)] {
            let mut o = op(OP_ALPHA_MODE).ints(&[mode]).dbls(&[g]);
            if g < 0.0 {
                o = op(OP_ALPHA_MODE_FIXED).ints(&[mode, -1]);
            }
            add(&format!("alpha_mode-{n}-{gn}"), vec![o]);
        }
    }
    add(
        "alpha_mode-standard-16",
        vec![op(OP_ALPHA_MODE).ints(&[1]).dbls(&[1.0]), op(OP_EXPAND_16)],
    );
    add("quantize-file8", vec![op(OP_QUANTIZE).ints(&[8, 0, 0, 1])]);
    add(
        "quantize-file16-full",
        vec![op(OP_QUANTIZE).ints(&[16, 1, 0, 1])],
    );
    let mut pal = Vec::new();
    for k in 0..40u8 {
        pal.extend_from_slice(&[k * 6, 255 - k * 5, k.wrapping_mul(37)]);
    }
    add(
        "quantize-given-full",
        vec![op(OP_QUANTIZE).ints(&[24, 1, 0, 0]).blob(pal.clone())],
    );
    add(
        "quantize-given-nofull",
        vec![op(OP_QUANTIZE).ints(&[24, 0, 0, 0]).blob(pal.clone())],
    );
    let hist: Vec<u8> = (0..40u16).flat_map(|k| (k * 3 + 1).to_le_bytes()).collect();
    add(
        "quantize-given-hist",
        vec![op(OP_QUANTIZE).ints(&[10, 0, 1, 0]).blob(pal).blob(hist)],
    );
    add("user-log", vec![op(OP_USER_TRANSFORM).ints(&[0, 0, 0, 0])]);
    add(
        "user-xor",
        vec![op(OP_USER_TRANSFORM).ints(&[1, 0x5a, 0, 0])],
    );
    // No case that declares, via a user transform, more depth/channels than the data has: libpng then hands out
    // rows whose tail is uninitialised heap memory (png_ptr->row_buf is not zeroed), which cannot be compared.
    add(
        "user-info-same",
        vec![op(OP_USER_TRANSFORM).ints(&[1, 0xff, 0, 0])],
    );
    add("status", vec![op(OP_STATUS_FN)]);
    add(
        "expand+gray_to_rgb+strip16",
        vec![op(OP_EXPAND), op(OP_GRAY_TO_RGB), op(OP_STRIP_16)],
    );
    add(
        "packing+swap+invert_mono",
        vec![op(OP_PACKING), op(OP_SWAP), op(OP_INVERT_MONO)],
    );
    add(
        "expand+filler+bgr",
        vec![op(OP_EXPAND), op(OP_FILLER).ints(&[0x55, 1]), op(OP_BGR)],
    );
    add(
        "gray_to_rgb+add_alpha+swap_alpha",
        vec![
            op(OP_GRAY_TO_RGB),
            op(OP_ADD_ALPHA).ints(&[0x3333, 1]),
            op(OP_SWAP_ALPHA),
        ],
    );
    v
}

/// Deterministic random combinations of the singles above.
pub fn combo_transforms(n: usize, seed: u64) -> Vec<(String, Vec<Op>)> {
    let singles = single_transforms();
    let mut rng = Rng(seed);
    let mut out = Vec::new();
    for k in 0..n {
        let cnt = 2 + rng.below(4) as usize;
        let mut ops = Vec::new();
        let mut names = Vec::new();
        for _ in 0..cnt {
            let (nm, o) = &singles[1 + rng.below(singles.len() as u64 - 1) as usize];
            names.push(nm.clone());
            ops.extend(o.iter().cloned());
        }
        out.push((format!("combo{k}[{}]", names.join("+")), ops));
    }
    out
}

pub fn with_interlace(mut ops: Vec<Op>) -> Vec<Op> {
    ops.push(op(OP_INTERLACE_HANDLING));
    ops
}

/// A deterministic damaged copy: truncations, bit flips, junk tail.
pub fn damaged(name: &str, data: &[u8], rng: &mut Rng) -> Vec<(String, Vec<u8>)> {
    let len = data.len();
    let mut v = Vec::new();
    for (k, cut) in [
        len / 3,
        (len * 2) / 3,
        len.saturating_sub(12),
        len.saturating_sub(1),
    ]
    .iter()
    .enumerate()
    {
        v.push((format!("{name}.trunc{k}"), data[..(*cut).min(len)].to_vec()));
    }
    for k in 0..3 {
        if len > 40 {
            let mut b = data.to_vec();
            let pos = 8 + (rng.next() as usize) % (len - 8);
            b[pos] ^= 1 << (rng.next() % 8);
            v.push((format!("{name}.flip{k}"), b));
        }
    }
    let mut b = data.to_vec();
    b.extend_from_slice(&[0, 0, 0, 0, b'I', b'D', b'A', b'T', 1, 2, 3, 4]);
    v.push((format!("{name}.tailidat"), b));
    v
}
