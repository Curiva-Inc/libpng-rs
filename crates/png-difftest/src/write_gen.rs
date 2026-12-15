//! Write-side differential test support: source images (PngSuite / testpngs pixels decoded by the C original,
//! plus seeded synthetic images), builders for [`WriteCase`]s and the C-vs-Rust comparison harness with statistics.
//! Used by `tests/write_*.rs`.
use crate::cases::{first_diff, op, oracle_variant, Rng};
use crate::corpus::all_pngs;
use crate::exec;
use png_oracle::ops::*;
use png_oracle::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

pub type NamedW = Vec<(String, WriteCase)>;

pub const COLOR_GRAY: i32 = 0;
pub const COLOR_RGB: i32 = 2;
pub const COLOR_PALETTE: i32 = 3;
pub const COLOR_GRAY_ALPHA: i32 = 4;
pub const COLOR_RGBA: i32 = 6;

/// Every valid (colour type, bit depth) pair of the PNG specification.
pub const VALID_COMBOS: [(i32, i32); 15] = [
    (0, 1),
    (0, 2),
    (0, 4),
    (0, 8),
    (0, 16),
    (2, 8),
    (2, 16),
    (3, 1),
    (3, 2),
    (3, 4),
    (3, 8),
    (4, 8),
    (4, 16),
    (6, 8),
    (6, 16),
];

pub fn channels(ct: i32) -> usize {
    match ct {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    }
}

pub fn rowbytes(w: u32, ct: i32, bd: i32) -> usize {
    (w as usize * channels(ct) * bd as usize).div_ceil(8)
}

/// A source image: raw (packed, big-endian) rows plus the ops that set its palette and a few chunks.
#[derive(Clone)]
pub struct Src {
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub ct: i32,
    pub bd: i32,
    pub stride: usize,
    pub pix: Vec<u8>,
    /// PLTE ops (for palette images) the write needs.
    pub plte_ops: Vec<Op>,
    /// Ancillary chunk ops taken from the source file (tRNS, bKGD, sBIT, gAMA, cHRM, sRGB, hIST, pHYs, tIME).
    pub meta: Vec<Op>,
}

impl Src {
    /// A write case with default settings, mode `WM_ROWS`, the PLTE of the source set.
    pub fn case(&self) -> WriteCase {
        WriteCase {
            width: self.w,
            height: self.h,
            color_type: self.ct,
            bit_depth: self.bd,
            interlace: 0,
            compression: 0,
            filter: 0,
            mode: WM_ROWS,
            pix: self.pix.clone(),
            row_stride: self.stride,
            info_ops: self.plte_ops.clone(),
            ..Default::default()
        }
    }
    /// Like [`Src::case`] with the ancillary chunks of the source file added.
    pub fn case_meta(&self) -> WriteCase {
        let mut c = self.case();
        c.info_ops.extend(self.meta.iter().cloned());
        c
    }
    pub fn pixels_hash(&self) -> u64 {
        exec::fnv(&self.pix)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// sources
// ---------------------------------------------------------------------------------------------------------------

fn chunks_of(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut v = Vec::new();
    let mut p = 8;
    while p + 12 <= data.len() {
        let len = u32::from_be_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) as usize;
        let name = [data[p + 4], data[p + 5], data[p + 6], data[p + 7]];
        if p + 8 + len > data.len() {
            break;
        }
        v.push((name, &data[p + 8..p + 8 + len]));
        p += 12 + len;
    }
    v
}

fn be16(b: &[u8], k: usize) -> i64 {
    i64::from(u16::from_be_bytes([b[2 * k], b[2 * k + 1]]))
}
fn be32(b: &[u8], k: usize) -> i64 {
    i64::from(u32::from_be_bytes([
        b[4 * k],
        b[4 * k + 1],
        b[4 * k + 2],
        b[4 * k + 3],
    ]))
}

pub fn plte_op(rgb: &[u8]) -> Op {
    op(OP_PLTE).ints(&[-1]).blob(rgb.to_vec())
}

pub fn trns_palette_op(alpha: &[u8]) -> Op {
    let mut o = op(OP_TRNS).ints(&[0, 0, 0, 0, 0, 0, -1, 1]);
    o.blobs.push(alpha.to_vec());
    o
}

/// tRNS colour key (`gray` for grey images, r/g/b for RGB).
pub fn trns_color_op(r: i64, g: i64, b: i64, gray: i64) -> Op {
    op(OP_TRNS).ints(&[0, r, g, b, gray, 1, 1, 0])
}

pub fn bkgd_op(index: i64, r: i64, g: i64, b: i64, gray: i64) -> Op {
    op(OP_BKGD).ints(&[index, r, g, b, gray])
}

fn meta_from_file(data: &[u8], ct: i32, plte: &mut Vec<u8>) -> Vec<Op> {
    let mut meta = Vec::new();
    for (name, d) in chunks_of(data) {
        match &name {
            b"PLTE" => *plte = d.to_vec(),
            b"tRNS" => {
                if ct == 3 {
                    meta.push(trns_palette_op(d));
                } else if ct == 0 && d.len() >= 2 {
                    meta.push(trns_color_op(0, 0, 0, be16(d, 0)));
                } else if ct == 2 && d.len() >= 6 {
                    meta.push(trns_color_op(be16(d, 0), be16(d, 1), be16(d, 2), 0));
                }
            }
            b"bKGD" => {
                if ct == 3 && !d.is_empty() {
                    meta.push(bkgd_op(i64::from(d[0]), 0, 0, 0, 0));
                } else if (ct == 0 || ct == 4) && d.len() >= 2 {
                    meta.push(bkgd_op(0, 0, 0, 0, be16(d, 0)));
                } else if (ct == 2 || ct == 6) && d.len() >= 6 {
                    meta.push(bkgd_op(0, be16(d, 0), be16(d, 1), be16(d, 2), 0));
                }
            }
            b"sBIT" => {
                let g = |k: usize| d.get(k).map_or(0, |&v| i64::from(v));
                match ct {
                    0 => meta.push(op(OP_SBIT).ints(&[0, 0, 0, g(0), 0])),
                    2 | 3 => meta.push(op(OP_SBIT).ints(&[g(0), g(1), g(2), 0, 0])),
                    4 => meta.push(op(OP_SBIT).ints(&[0, 0, 0, g(0), g(1)])),
                    _ => meta.push(op(OP_SBIT).ints(&[g(0), g(1), g(2), 0, g(3)])),
                }
            }
            b"gAMA" if d.len() == 4 => meta.push(op(OP_GAMA_FIXED).ints(&[be32(d, 0)])),
            b"cHRM" if d.len() == 32 => {
                let v: Vec<i64> = (0..8).map(|k| be32(d, k)).collect();
                meta.push(op(OP_CHRM_FIXED).ints(&v));
            }
            b"sRGB" if d.len() == 1 => meta.push(op(OP_SRGB).ints(&[i64::from(d[0])])),
            b"hIST" => meta.push(
                op(OP_HIST).blob(
                    (0..d.len() / 2)
                        .flat_map(|k| [d[2 * k + 1], d[2 * k]])
                        .collect::<Vec<u8>>(),
                ),
            ),
            b"pHYs" if d.len() == 9 => {
                meta.push(op(OP_PHYS).ints(&[
                    be32(d, 0),
                    be32(d, 1) & 0xffff_ffff,
                    i64::from(d[8]),
                ]));
            }
            b"tIME" if d.len() == 7 => meta.push(op(OP_TIME).ints(&[
                be16(d, 0),
                i64::from(d[2]),
                i64::from(d[3]),
                i64::from(d[4]),
                i64::from(d[5]),
                i64::from(d[6]),
            ])),
            _ => {}
        }
    }
    // pHYs ints: x, y, unit — be32 reads at word indexes 0 and 1.
    meta
}

fn parse_hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|k| u8::from_str_radix(&s[2 * k..2 * k + 2], 16).unwrap())
        .collect()
}

/// Decodes `data` with the C original (`png_read_png`, no transforms): (w, h, ct, bd, packed rows).
fn decode_c(data: &[u8]) -> Option<(u32, u32, i32, i32, Vec<u8>, usize)> {
    let t = read_session(
        Variant::Default,
        &ReadCase {
            data: data.to_vec(),
            mode: RM_IMAGE,
            arg: 0,
            flags: RF_VERBOSE,
            ..Default::default()
        },
    );
    // The driver always dumps an empty end_info last, which ends in an (expected) error: judge only what precedes
    // (and includes) the last pixel row.
    let all: Vec<&str> = t.lines().collect();
    let last_row = all.iter().rposition(|l| l.starts_with("R png "))?;
    let lines = &all[..=last_row];
    if lines.iter().any(|l| l.starts_with("E ")) {
        return None;
    }
    let mut hdr = None;
    let mut rows: Vec<(usize, Vec<u8>)> = Vec::new();
    for &l in lines {
        if let Some(r) = l
            .strip_prefix("I ")
            .and_then(|x| x.split_once(" IHDR ret=1 "))
            .map(|x| x.1)
        {
            let f: Vec<&str> = r.split(' ').collect();
            let num = |s: &str| s.rsplit('=').next().unwrap().parse::<i32>().unwrap();
            hdr = Some((
                f[0].parse::<u32>().unwrap(),
                f[1].parse::<u32>().unwrap(),
                num(f[3]),
                num(f[2]),
            ));
        } else if let Some(r) = l.strip_prefix("R png ") {
            let f: Vec<&str> = r.split(' ').collect();
            if f.len() == 3 {
                rows.push((f[0].parse().unwrap(), parse_hex(f[2])));
            }
        }
    }
    let (w, h, ct, bd) = hdr?;
    if rows.len() != h as usize || h == 0 || w == 0 {
        return None;
    }
    rows.sort_by_key(|r| r.0);
    let stride = rowbytes(w, ct, bd);
    let mut pix = Vec::with_capacity(stride * h as usize);
    for (_, r) in &rows {
        if r.len() != stride {
            return None;
        }
        pix.extend_from_slice(r);
    }
    Some((w, h, ct, bd, pix, stride))
}

/// PngSuite + testpngs images (decoded by the C original), small enough for many write configurations.
pub fn corpus_sources() -> &'static Vec<Src> {
    static S: OnceLock<Vec<Src>> = OnceLock::new();
    S.get_or_init(|| {
        let mut v = Vec::new();
        for (name, data) in all_pngs() {
            if data.len() > 40_000 {
                continue;
            }
            let Some((w, h, ct, bd, pix, stride)) = decode_c(&data) else {
                continue;
            };
            if w as usize * h as usize > 70_000 {
                continue;
            }
            let mut plte = Vec::new();
            let meta = meta_from_file(&data, ct, &mut plte);
            let plte_ops = if ct == 3 {
                vec![plte_op(&plte)]
            } else {
                vec![]
            };
            if ct == 3 && plte.is_empty() {
                continue;
            }
            v.push(Src {
                name,
                w,
                h,
                ct,
                bd,
                stride,
                pix,
                plte_ops,
                meta,
            });
        }
        v
    })
}

/// Pixel content classes of the synthetic generator.
pub const KINDS: [&str; 6] = [
    "noise",
    "gradient",
    "flat",
    "pattern",
    "sparse",
    "smooth-noise",
];

pub fn synth_pixels(
    w: u32,
    h: u32,
    ct: i32,
    bd: i32,
    kind: usize,
    rng: &mut Rng,
    pal_n: usize,
) -> Vec<u8> {
    let stride = rowbytes(w, ct, bd);
    let mut pix = vec![0u8; stride * h as usize];
    for y in 0..h as usize {
        for i in 0..stride {
            let b: u8 = match kind {
                0 => rng.next() as u8,
                1 => ((i * 3 + y * 5) & 255) as u8,
                2 => 0x6b,
                3 => (((i % 7) * 37 + (y % 3) * 11) & 255) as u8,
                4 => {
                    if rng.below(16) == 0 {
                        rng.next() as u8
                    } else {
                        0
                    }
                }
                _ => (((i * 2 + y * 3) as u64 + rng.below(5)) & 255) as u8,
            };
            pix[y * stride + i] = b;
        }
    }
    if ct == 3 {
        // keep palette indexes inside the palette, so that valid images stay valid
        let n = pal_n.max(1);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let idx = match kind {
                    0 | 4 | 5 => rng.below(n as u64) as usize,
                    1 => (x + y) % n,
                    2 => 0,
                    _ => (x % 3 + y) % n,
                };
                let bit = x * bd as usize;
                let (byte, shift) = (y * stride + bit / 8, 8 - bd as usize - (bit % 8));
                let mask = ((1u16 << bd) - 1) as u8;
                pix[byte] = (pix[byte] & !(mask << shift)) | ((idx as u8 & mask) << shift);
            }
        }
    }
    pix
}

pub fn synth_palette(n: usize, rng: &mut Rng) -> Vec<u8> {
    (0..n * 3).map(|_| rng.next() as u8).collect()
}

/// A seeded synthetic source image of the given format and content class.
pub fn synth(w: u32, h: u32, ct: i32, bd: i32, kind: usize, seed: u64) -> Src {
    let mut rng = Rng(seed
        ^ 0x9e37_79b9_7f4a_7c15
        ^ ((w as u64) << 40)
        ^ ((h as u64) << 20)
        ^ (ct as u64) << 8
        ^ bd as u64);
    for _ in 0..4 {
        rng.next();
    }
    let pal_n = if ct == 3 { 1usize << bd.min(8) } else { 0 };
    let pal_n = if ct == 3 && bd == 8 {
        37 + rng.below(200) as usize
    } else {
        pal_n
    };
    let pix = synth_pixels(w, h, ct, bd, kind, &mut rng, pal_n);
    let plte_ops = if ct == 3 {
        vec![plte_op(&synth_palette(pal_n, &mut rng))]
    } else {
        vec![]
    };
    Src {
        name: format!(
            "syn-{}x{}-ct{}bd{}-{}-{:x}",
            w,
            h,
            ct,
            bd,
            KINDS[kind],
            seed & 0xffff
        ),
        w,
        h,
        ct,
        bd,
        stride: rowbytes(w, ct, bd),
        pix,
        plte_ops,
        meta: vec![],
    }
}

/// Synthetic images: every valid format x several sizes/content classes.
pub fn synth_sources(sizes: &[(u32, u32)], kinds: &[usize], seed: u64) -> Vec<Src> {
    let mut v = Vec::new();
    for (k, &(ct, bd)) in VALID_COMBOS.iter().enumerate() {
        for (j, &(w, h)) in sizes.iter().enumerate() {
            for &kind in kinds {
                v.push(synth(
                    w,
                    h,
                    ct,
                    bd,
                    kind,
                    seed + (k * 131 + j * 17 + kind) as u64,
                ));
            }
        }
    }
    v
}

// ---------------------------------------------------------------------------------------------------------------
// harness
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct Stats {
    pub done: AtomicUsize,
    pub abort: AtomicUsize,
    pub nbytes: AtomicUsize,
    /// first error message of each aborted case -> count
    pub reasons: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
}

/// C vs Rust for one write case: trace and bytes must be identical.
pub fn compare_write_stats(c: &WriteCase, st: &Stats) -> Result<(), String> {
    compare_write_with(oracle_variant(), c, st)
}

/// Like [`compare_write_stats`] against an explicit oracle variant (e.g. the SIMD builds).
pub fn compare_write_with(v: Variant, c: &WriteCase, st: &Stats) -> Result<(), String> {
    let cr = write_session(v, c);
    let rr = exec::write_session(c);
    if cr.trace.contains("\nDONE\n") {
        st.done.fetch_add(1, Ordering::Relaxed);
    } else {
        st.abort.fetch_add(1, Ordering::Relaxed);
        let why = cr
            .trace
            .lines()
            .find(|l| l.starts_with("E "))
            .unwrap_or("(no error line)")
            .to_string();
        *st.reasons.lock().unwrap().entry(why).or_insert(0) += 1;
    }
    st.nbytes.fetch_add(cr.bytes.len(), Ordering::Relaxed);
    if cr.bytes != rr.bytes {
        let at = cr
            .bytes
            .iter()
            .zip(rr.bytes.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(cr.bytes.len().min(rr.bytes.len()));
        // name of the chunk holding the first differing byte
        let mut p = 8usize;
        let mut chunk = String::from("?");
        while p + 8 <= cr.bytes.len() {
            let len = u32::from_be_bytes([
                cr.bytes[p],
                cr.bytes[p + 1],
                cr.bytes[p + 2],
                cr.bytes[p + 3],
            ]) as usize;
            if at < p + 12 + len {
                chunk = format!(
                    "{} (starts at {p}, length {len})",
                    String::from_utf8_lossy(&cr.bytes[p + 4..p + 8])
                );
                break;
            }
            p += 12 + len;
        }
        let ctx = |b: &[u8]| format!("{:02x?}", &b[at.saturating_sub(4)..(at + 12).min(b.len())]);
        return Err(format!(
            "bytes differ: C {} bytes, Rust {} bytes, first difference at {at} in chunk {chunk}\n  C   : {}\n  Rust: {}",
            cr.bytes.len(),
            rr.bytes.len(),
            ctx(&cr.bytes),
            ctx(&rr.bytes)
        ));
    }
    if cr.trace != rr.trace {
        return Err(format!("trace: {}", first_diff(&cr.trace, &rr.trace)));
    }
    Ok(())
}

/// Runs all cases; asserts no mismatch and that at least `min_done_pct` percent of the cases ran to `DONE` in C
/// (so the tests cannot silently degrade to comparing error paths only).
pub fn run_write(what: &str, cases: NamedW, min_done_pct: usize) {
    run_write_with(what, cases, min_done_pct, oracle_variant());
}

pub fn run_write_with(what: &str, cases: NamedW, min_done_pct: usize, v: Variant) {
    let total = cases.len();
    let st = Stats::default();
    let fails = crate::cases::run_parallel(&cases, |c| compare_write_with(v, c, &st));
    let (d, a) = (
        st.done.load(Ordering::Relaxed),
        st.abort.load(Ordering::Relaxed),
    );
    eprintln!(
        "{what}: {total} cases ({d} completed, {a} aborted in C), {} bytes written by C",
        st.nbytes.load(Ordering::Relaxed)
    );
    if std::env::var_os("DIFFTEST_SHOW_ABORTS").is_some() {
        for (why, n) in st.reasons.lock().unwrap().iter() {
            eprintln!("  aborted x{n}: {why}");
        }
    }
    if std::env::var_os("DIFFTEST_FAIL_NAMES").is_some() {
        for (n, m) in &fails {
            eprintln!("FAILNAME {n} :: {}", m.lines().next().unwrap_or(""));
        }
    }
    crate::cases::report(what, total, &fails);
    assert!(
        d * 100 >= (d + a) * min_done_pct,
        "{what}: only {d} of {} cases completed (< {min_done_pct}%)",
        d + a
    );
}

// ---------------------------------------------------------------------------------------------------------------
// op builders
// ---------------------------------------------------------------------------------------------------------------

pub fn filter_op(mask: i64) -> Op {
    op(OP_FILTER).ints(&[0, mask])
}

pub const F_NONE: i64 = 8;
pub const F_SUB: i64 = 16;
pub const F_UP: i64 = 32;
pub const F_AVG: i64 = 64;
pub const F_PAETH: i64 = 128;
pub const F_ALL: i64 = 0xf8;

pub fn complevel(l: i64) -> Op {
    op(OP_COMPRESSION_LEVEL).ints(&[l])
}
pub fn compstrategy(l: i64) -> Op {
    op(OP_COMPRESSION_STRATEGY).ints(&[l])
}
pub fn compwindow(l: i64) -> Op {
    op(OP_COMPRESSION_WINDOW_BITS).ints(&[l])
}
pub fn compmem(l: i64) -> Op {
    op(OP_COMPRESSION_MEM_LEVEL).ints(&[l])
}
pub fn bufsize(l: i64) -> Op {
    op(OP_COMPRESSION_BUFFER_SIZE).ints(&[l])
}

pub fn text_op(compression: i64, key: &str, text: &str, lang: &str, lang_key: &str) -> Op {
    op(OP_TEXT)
        .ints(&[compression, 0, 0, -1])
        .blob(key.as_bytes())
        .blob(text.as_bytes())
        .blob(lang.as_bytes())
        .blob(lang_key.as_bytes())
}
