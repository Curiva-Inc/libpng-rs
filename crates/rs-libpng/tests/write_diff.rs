//! Differential tests for the write side (pngwrite.c and its callees): the same script of API calls is run against the
//! original C libpng (a small harness, `tests/write_c/write_harness.c`, compiled with gcc against `oracle/`) and
//! against this port; the PNG bytes, the warning/error texts, the flush/write-call counts and the status/user-transform
//! callbacks must be identical.
//!
//! The oracle is located through `$LIBPNG_RS_ORACLE`, `<workspace>/oracle`, or `~/curiva/libpng-rs/oracle`.
#![allow(clippy::too_many_arguments)]

use rs_libpng::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::OnceLock;

// -------------------------------------------------------------------------------------------------------------------
// C harness
// -------------------------------------------------------------------------------------------------------------------

fn oracle_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ws = manifest.parent().unwrap().parent().unwrap();
    let cand = ws.join("oracle");
    if cand.join("libpng").join("png.c").exists() {
        return cand;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let cand = PathBuf::from(home).join("curiva/libpng-rs/oracle");
    assert!(
        cand.join("libpng").join("png.c").exists(),
        "oracle not found: set LIBPNG_RS_ORACLE"
    );
    cand
}

fn harness() -> &'static PathBuf {
    static H: OnceLock<PathBuf> = OnceLock::new();
    H.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("write_diff_c");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("write_harness");
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/write_c/write_harness.c");
        let stamp_ok = exe.exists()
            && std::fs::metadata(&exe).unwrap().modified().unwrap()
                > std::fs::metadata(&src).unwrap().modified().unwrap();
        if !stamp_ok {
            let o = oracle_dir();
            std::fs::copy(
                o.join("libpng/scripts/pnglibconf.h.prebuilt"),
                dir.join("pnglibconf.h"),
            )
            .unwrap();
            let mut cmd = Command::new("gcc");
            cmd.arg("-O1")
                .arg("-w")
                .arg("-DPNG_ARM_NEON_OPT=0")
                .arg("-DPNG_INTEL_SSE_OPT=0");
            cmd.arg(format!("-I{}", dir.display()))
                .arg(format!("-I{}", o.join("libpng").display()));
            cmd.arg(format!("-I{}", o.join("zlib").display()));
            for f in [
                "png", "pngerror", "pngget", "pngmem", "pngread", "pngrio", "pngrtran", "pngrutil",
                "pngset", "pngtrans", "pngwio", "pngwrite", "pngwtran", "pngwutil",
            ] {
                cmd.arg(o.join("libpng").join(format!("{f}.c")));
            }
            for f in [
                "adler32", "compress", "crc32", "deflate", "infback", "inffast", "inflate",
                "inftrees", "trees", "uncompr", "zutil",
            ] {
                cmd.arg(o.join("zlib").join(format!("{f}.c")));
            }
            cmd.arg(&src).arg("-lm").arg("-o").arg(&exe);
            let st = cmd.status().expect("gcc");
            assert!(st.success(), "compiling the C harness failed");
        }
        exe
    })
}

static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Run `script` through the C harness: (png bytes, log).
fn run_c(script: &str) -> (Vec<u8>, String) {
    let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("write_diff_run");
    std::fs::create_dir_all(&dir).unwrap();
    let base = format!("{}_{}", std::process::id(), id);
    let (s, o, l) = (
        dir.join(format!("{base}.txt")),
        dir.join(format!("{base}.png")),
        dir.join(format!("{base}.log")),
    );
    std::fs::write(&s, script).unwrap();
    let st = Command::new(harness())
        .arg(&s)
        .arg(&o)
        .arg(&l)
        .status()
        .unwrap();
    assert!(st.success(), "C harness crashed on script:\n{script}");
    let out = std::fs::read(&o).unwrap_or_default();
    let log = std::fs::read_to_string(&l).unwrap();
    for p in [&s, &o, &l] {
        let _ = std::fs::remove_file(p);
    }
    (out, log)
}

// -------------------------------------------------------------------------------------------------------------------
// Rust interpreter of the same script
// -------------------------------------------------------------------------------------------------------------------

fn rowbytes(pd: u32, w: u32) -> usize {
    if pd >= 8 {
        w as usize * (pd as usize >> 3)
    } else {
        (w as usize * pd as usize + 7) >> 3
    }
}

/// Same generator as the C harness (rows get `2*rb+64` bytes).
fn gen_rows(h: u32, w: u32, seed: u32, mode: i32, uch: u32, ud: u32, palmod: u32) -> Vec<Vec<u8>> {
    let rb = rowbytes(uch * ud, w);
    let mut st = if seed != 0 { seed } else { 1 };
    let mut rng = move || {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        st
    };
    let mut rows = Vec::new();
    for y in 0..h {
        let mut r = vec![0u8; 2 * rb + 64];
        for (j, slot) in r.iter_mut().enumerate() {
            let v: u32 = match mode {
                0 => rng() >> 7,
                1 => (y.wrapping_mul(3))
                    .wrapping_add((j as u32).wrapping_mul(5))
                    .wrapping_add((rng() >> 9) & 3),
                2 => 0x55,
                3 => (((j as u32 / 7) + y / 3).wrapping_mul(40)) & 255,
                _ => (y ^ j as u32).wrapping_mul(17),
            };
            let mut v = v & 255;
            if palmod != 0 && ud == 8 {
                v %= palmod;
            }
            *slot = v as u8;
        }
        rows.push(r);
    }
    rows
}

fn hexval(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() && v.len() < 256 {
        v.push(u8::from_str_radix(std::str::from_utf8(&b[i..i + 2]).unwrap(), 16).unwrap());
        i += 2;
    }
    v
}

fn run_rust(script: &str) -> (Vec<u8>, String) {
    let out = Rc::new(RefCell::new(Vec::<u8>::new()));
    let log = Rc::new(RefCell::new(String::new()));
    let flushes = Rc::new(Cell::new(0i32));
    let nwrites = Rc::new(Cell::new(0i32));

    let (l1, l2) = (log.clone(), log.clone());
    let mut png = Png::create_write_struct(
        "1.6.59",
        0,
        Some(Box::new(move |_p, m| {
            l1.borrow_mut()
                .push_str(&format!("E:{}\n", String::from_utf8_lossy(m)));
            Some(1)
        })),
        Some(Box::new(move |_p, m| {
            l2.borrow_mut()
                .push_str(&format!("W:{}\n", String::from_utf8_lossy(m)));
            None
        })),
    )
    .expect("create_write_struct");
    let mut info = Info::new();
    {
        let (o, n) = (out.clone(), nwrites.clone());
        let f = flushes.clone();
        png.set_write_fn(
            0,
            Some(Box::new(move |_p, d| {
                o.borrow_mut().extend_from_slice(d);
                n.set(n.get() + 1);
                Ok(())
            })),
            Some(Box::new(move |_p| {
                f.set(f.get() + 1);
                Ok(())
            })),
        );
    }

    let mut status = 0;
    let r = interp(&mut png, &mut info, script, &log, &out);
    if r.is_err() {
        status = 1;
    }
    let mut l = log.borrow().clone();
    l.push_str(&format!(
        "R:{}\nL:{}\nF:{}\nN:{}\n",
        status,
        out.borrow().len(),
        flushes.get(),
        nwrites.get()
    ));
    let bytes = out.borrow().clone();
    (bytes, l)
}

fn interp(
    png: &mut Png,
    info: &mut Info,
    script: &str,
    log: &Rc<RefCell<String>>,
    out: &Rc<RefCell<Vec<u8>>>,
) -> Result<()> {
    let (mut w, mut h, mut _ctype, mut _depth) = (0u32, 0u32, 0i32, 8i32);
    let mut rows: Vec<Vec<u8>> = Vec::new();
    for line in script.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let tok: Vec<&str> = line.split(' ').filter(|s| !s.is_empty()).collect();
        if tok.is_empty() {
            continue;
        }
        let nt = tok.len();
        let i = |n: usize| -> i32 { tok[n].parse::<i64>().unwrap() as i32 };
        let u = |n: usize| -> u32 { tok[n].parse::<i64>().unwrap() as u32 };
        match tok[0] {
            "ihdr" => {
                w = u(1);
                h = u(2);
                _depth = i(3);
                _ctype = i(4);
                png.set_IHDR(
                    info,
                    w,
                    h,
                    _depth,
                    _ctype,
                    i(5),
                    if nt > 6 { i(6) } else { 0 },
                    if nt > 7 { i(7) } else { 0 },
                )?;
            }
            "palette" => {
                let n = i(1);
                let pal: Vec<Color> = (0..n)
                    .map(|k| Color {
                        red: ((k * 37 + 11) & 255) as u8,
                        green: ((k * 91 + 5) & 255) as u8,
                        blue: ((k * 13 + 200) & 255) as u8,
                    })
                    .collect();
                png.set_PLTE(info, &pal, n)?;
            }
            "trns_pal" => {
                let n = i(1);
                let a: Vec<u8> = (0..n).map(|k| ((k * 53 + 7) & 255) as u8).collect();
                png.set_tRNS(info, Some(&a), n, None)?;
            }
            "trns_color" => {
                let c = Color16 {
                    index: 0,
                    red: u(1) as u16,
                    green: u(2) as u16,
                    blue: u(3) as u16,
                    gray: u(4) as u16,
                };
                png.set_tRNS(info, None, 0, Some(&c))?;
            }
            "bkgd" => {
                let c = Color16 {
                    index: u(1) as u8,
                    red: u(2) as u16,
                    green: u(3) as u16,
                    blue: u(4) as u16,
                    gray: u(5) as u16,
                };
                png.set_bKGD(info, &c);
            }
            "sbit" => {
                let c = Color8 {
                    red: u(1) as u8,
                    green: u(2) as u8,
                    blue: u(3) as u8,
                    gray: u(4) as u8,
                    alpha: u(5) as u8,
                };
                png.set_sBIT(info, &c);
            }
            "gama" => png.set_gAMA_fixed(info, i(1)),
            "srgb" => png.set_sRGB(info, i(1)),
            "chrm" => png.set_cHRM_fixed(info, i(1), i(2), i(3), i(4), i(5), i(6), i(7), i(8)),
            "iccp" => {
                let n = u(2) as usize;
                let mut prof: Vec<u8> = (0..n).map(|k| ((k * 7 + 3) & 255) as u8).collect();
                if n >= 4 {
                    prof[0] = (n >> 24) as u8;
                    prof[1] = (n >> 16) as u8;
                    prof[2] = (n >> 8) as u8;
                    prof[3] = n as u8;
                }
                png.set_iCCP(info, tok[1].as_bytes(), 0, &prof)?;
            }
            "cicp" => png.set_cICP(info, u(1) as u8, u(2) as u8, u(3) as u8, u(4) as u8),
            "clli" => png.set_cLLI_fixed(info, u(1), u(2))?,
            "mdcv" => png.set_mDCV_fixed(
                info,
                i(1),
                i(2),
                i(3),
                i(4),
                i(5),
                i(6),
                i(7),
                i(8),
                u(9),
                u(10),
            )?,
            "exif" => {
                let n = u(1) as usize;
                let e: Vec<u8> = (0..n).map(|k| ((k * 11 + 1) & 255) as u8).collect();
                png.set_eXIf_1(info, &e);
            }
            "hist" => {
                let hh: Vec<u16> = (0..256u32)
                    .map(|k| ((k * 257 + 3) & 0xffff) as u16)
                    .collect();
                png.set_hIST(info, &hh);
            }
            "offs" => png.set_oFFs(info, i(1), i(2), i(3)),
            "pcal" => {
                let n = i(5);
                let params: Vec<Vec<u8>> = (0..n.min(8))
                    .map(|k| format!("{}.5", k * 3 + 1).into_bytes())
                    .collect();
                let prefs: Vec<&[u8]> = params.iter().map(|v| v.as_slice()).collect();
                png.set_pCAL(
                    info,
                    tok[1].as_bytes(),
                    i(2),
                    i(3),
                    i(4),
                    n,
                    tok[6].as_bytes(),
                    &prefs,
                )?;
            }
            "scal" => png.set_sCAL_s(info, i(1), tok[2].as_bytes(), tok[3].as_bytes())?,
            "phys" => png.set_pHYs(info, u(1), u(2), i(3)),
            "time" => {
                let t = Time {
                    year: u(1) as u16,
                    month: u(2) as u8,
                    day: u(3) as u8,
                    hour: u(4) as u8,
                    minute: u(5) as u8,
                    second: u(6) as u8,
                };
                png.set_tIME(info, &t);
            }
            "time_t" => {
                let mut t = Time::default();
                write::convert_from_time_t(&mut t, tok[1].parse::<i64>().unwrap());
                log.borrow_mut().push_str(&format!(
                    "T:{},{},{},{},{},{}\n",
                    t.year, t.month, t.day, t.hour, t.minute, t.second
                ));
                png.set_tIME(info, &t);
            }
            "splt" => {
                let n = i(3);
                let entries: Vec<SPltEntry> = (0..n.min(16) as u16)
                    .map(|k| SPltEntry {
                        red: k * 13,
                        green: k * 7 + 1,
                        blue: k * 3 + 2,
                        alpha: k * 5,
                        frequency: k * 100,
                    })
                    .collect();
                let sp = SPlt {
                    name: tok[1].as_bytes().to_vec(),
                    depth: i(2) as u8,
                    entries,
                };
                png.set_sPLT(info, &[sp])?;
            }
            "text" => {
                let text = if nt > 3 { tok[3] } else { "" };
                let mut t = Text {
                    compression: i(1),
                    key: tok[2].as_bytes().to_vec(),
                    text: Some(text.as_bytes().to_vec()),
                    text_length: text.len(),
                    itxt_length: 0,
                    lang: None,
                    lang_key: None,
                };
                if nt > 5 {
                    t.lang = Some(tok[4].as_bytes().to_vec());
                    t.lang_key = Some(tok[5].as_bytes().to_vec());
                    t.itxt_length = text.len();
                }
                png.set_text(info, &[t])?;
            }
            "unknown" => {
                let mut name = [0u8; 5];
                name[..4].copy_from_slice(&tok[1].as_bytes()[..4]);
                let data = hexval(if nt > 3 { tok[3] } else { "" });
                let uc = UnknownChunk {
                    name,
                    data,
                    location: i(2) as u8,
                };
                png.set_unknown_chunks(info, &[uc])?;
                png.set_unknown_chunk_location(info, 0, i(2))?;
            }
            "keep" => {
                if tok[1] == "ALL" {
                    png.set_keep_unknown_chunks(i(2), None, 0)?;
                } else {
                    let mut cl = tok[1].as_bytes().to_vec();
                    cl.push(0);
                    png.set_keep_unknown_chunks(i(2), Some(&cl), 1)?;
                }
            }
            "filter" => png.set_filter(i(1), i(2))?,
            "clevel" => png.set_compression_level(i(1)),
            "cmem" => png.set_compression_mem_level(i(1)),
            "cstrategy" => png.set_compression_strategy(i(1)),
            "cwbits" => png.set_compression_window_bits(i(1)),
            "cmethod" => png.set_compression_method(i(1)),
            "cbuf" => png.set_compression_buffer_size(u(1) as usize)?,
            "tlevel" => png.set_text_compression_level(i(1)),
            "tmem" => png.set_text_compression_mem_level(i(1)),
            "tstrategy" => png.set_text_compression_strategy(i(1)),
            "twbits" => png.set_text_compression_window_bits(i(1)),
            "tmethod" => png.set_text_compression_method(i(1)),
            "heur" => png.set_filter_heuristics(i(1), 2, &[1.0, 2.0], &[1.0, 2.0]),
            "heur_fixed" => {
                png.set_filter_heuristics_fixed(i(1), 2, &[100000, 200000], &[100000, 200000])
            }
            "set_flush" => png.set_flush(i(1)),
            "status" => {
                let l = log.clone();
                png.set_write_status_fn(Some(Box::new(move |_p, row, pass| {
                    l.borrow_mut().push_str(&format!("S:{},{}\n", row, pass));
                    Ok(())
                })));
            }
            "user_tr" => {
                let l = log.clone();
                png.set_write_user_transform_fn(Some(Box::new(move |_p, ri, row| {
                    l.borrow_mut().push_str(&format!(
                        "U:{},{},{},{},{},{}\n",
                        ri.width,
                        ri.rowbytes,
                        ri.color_type,
                        ri.bit_depth,
                        ri.channels,
                        ri.pixel_depth
                    ));
                    for b in row.iter_mut().take(ri.rowbytes.min(3)) {
                        *b ^= 0x5a;
                    }
                    Ok(())
                })));
            }
            "sig" => png.set_sig_bytes(i(1))?,
            "mng" => {
                png.permit_mng_features(u(1));
            }
            "invert_mono" => png.set_invert_mono(),
            "shift" => {
                let c = Color8 {
                    red: u(1) as u8,
                    green: u(2) as u8,
                    blue: u(3) as u8,
                    gray: u(4) as u8,
                    alpha: u(5) as u8,
                };
                png.set_shift(Some(&c))?;
            }
            "packing" => png.set_packing(),
            "packswap" => png.set_packswap(),
            "bgr" => png.set_bgr(),
            "swap" => png.set_swap(),
            "swap_alpha" => png.set_swap_alpha(),
            "invert_alpha" => png.set_invert_alpha(),
            "filler" => png.set_filler(u(1), i(2))?,
            "add_alpha" => png.set_add_alpha(u(1), i(2))?,
            "interlace_handling" => {
                let n = png.set_interlace_handling();
                log.borrow_mut().push_str(&format!("P:{}\n", n));
            }
            "rows" => rows = gen_rows(h, w, u(1), i(2), u(3), u(4), u(5)),
            "set_rows" => png.set_rows(info, Some(rows.clone())),
            "write_info_before_plte" => png.write_info_before_plte(info)?,
            "write_info" => png.write_info(info)?,
            "write_rows" => {
                let r: Vec<&[u8]> = rows.iter().map(|v| v.as_slice()).collect();
                png.write_rows(&r)?;
            }
            "write_row" => {
                for k in 0..u(1) as usize {
                    let idx = if k < rows.len() { k } else { 0 };
                    png.write_row(&rows[idx])?;
                }
            }
            "write_range" => {
                // an inverted range must stay an empty loop and an out-of-range one must panic, so keep the index loop
                #[allow(clippy::needless_range_loop)]
                for k in u(1) as usize..u(2) as usize {
                    png.write_row(&rows[k])?;
                }
            }
            "write_image" => {
                let r: Vec<&[u8]> = rows.iter().map(|v| v.as_slice()).collect();
                png.write_image(&r)?;
            }
            "write_passes" => {
                let n = png.set_interlace_handling();
                for _ in 0..n {
                    for r in &rows {
                        png.write_row(r)?;
                    }
                }
            }
            "write_end" => png.write_end(Some(info))?,
            "write_end_null" => png.write_end(None)?,
            "write_png" => png.write_png(info, i(1))?,
            "flush" => png.write_flush()?,
            "probe" => log
                .borrow_mut()
                .push_str(&format!("O:{}\n", out.borrow().len())),
            other => log.borrow_mut().push_str(&format!("?:{}\n", other)),
        }
    }
    Ok(())
}

// -------------------------------------------------------------------------------------------------------------------
// comparison
// -------------------------------------------------------------------------------------------------------------------

/// Run both implementations; on mismatch panic with a description.
fn check(name: &str, script: &str) {
    let (cb, cl) = run_c(script);
    let rust = std::panic::catch_unwind(|| run_rust(script));
    let (rb, rl) = match rust {
        Ok(v) => v,
        Err(_) => panic!("[{name}] Rust port panicked on script:\n{script}"),
    };
    if cl != rl {
        panic!("[{name}] log mismatch\n--- C\n{cl}--- Rust\n{rl}--- script\n{script}");
    }
    if cb != rb {
        let first = cb.iter().zip(rb.iter()).position(|(a, b)| a != b);
        panic!(
            "[{name}] PNG bytes differ (C {} bytes, Rust {} bytes, first diff at {:?})\n--- script\n{script}",
            cb.len(),
            rb.len(),
            first
        );
    }
}

// -------------------------------------------------------------------------------------------------------------------
// script builders
// -------------------------------------------------------------------------------------------------------------------

fn channels(ctype: i32) -> u32 {
    match ctype {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 0,
    }
}

const COMBOS: [(i32, i32); 15] = [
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

/// A plain image: `ihdr`, (palette), rows, write_info, write_image / write_end.
fn basic(
    w: u32,
    h: u32,
    depth: i32,
    ctype: i32,
    interlace: i32,
    pre: &str,
    mode: i32,
    seed: u32,
) -> String {
    let ch = channels(ctype);
    let mut s = format!("ihdr {w} {h} {depth} {ctype} {interlace}\n");
    if ctype == 3 {
        s.push_str(&format!("palette {}\n", 1 << depth.min(8)));
    }
    s.push_str(pre);
    s.push_str(&format!(
        "rows {seed} {mode} {ch} {depth} 0\nwrite_info\nwrite_image\nwrite_end\n"
    ));
    s
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.next() as usize % v.len()]
    }
}

// -------------------------------------------------------------------------------------------------------------------
// tests
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn basic_all_formats() {
    for &(ct, d) in COMBOS.iter() {
        for &il in &[0, 1] {
            for &(w, h) in &[(1u32, 1u32), (1, 7), (5, 1), (8, 8), (13, 9), (33, 17)] {
                for &mode in &[0, 1] {
                    check(
                        &format!("basic {ct}/{d} il{il} {w}x{h} m{mode}"),
                        &basic(w, h, d, ct, il, "", mode, 7 + w + h),
                    );
                }
            }
        }
    }
}

#[test]
fn filters_and_compression_matrix() {
    let mut rng = Lcg(12345);
    let filters = [
        -2, 0, 8, 16, 32, 64, 128, 248, 24, 40, 80, 120, 200, 0xff, 1, 2, 3, 4, 5, 6, 7, 0x0f,
    ];
    let levels = [-1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    let strategies = [-99, 0, 1, 2, 3, 4];
    for n in 0..1500 {
        let (ct, d) = rng.pick(&COMBOS);
        let il = rng.pick(&[0, 1]);
        let (w, h) = rng.pick(&[
            (1u32, 1u32),
            (2, 9),
            (9, 2),
            (16, 16),
            (31, 29),
            (64, 5),
            (3, 40),
        ]);
        let mut pre = String::new();
        let f = rng.pick(&filters);
        if f != -2 {
            pre.push_str(&format!("filter 0 {f}\n"));
        }
        let lv = rng.pick(&levels);
        pre.push_str(&format!("clevel {lv}\n"));
        let st = rng.pick(&strategies);
        if st != -99 {
            pre.push_str(&format!("cstrategy {st}\n"));
        }
        if rng.next().is_multiple_of(4) {
            pre.push_str(&format!(
                "cwbits {}\n",
                rng.pick(&[7, 8, 9, 10, 12, 15, 16])
            ));
        }
        if rng.next().is_multiple_of(4) {
            pre.push_str(&format!("cmem {}\n", rng.pick(&[1, 2, 5, 8, 9])));
        }
        if rng.next().is_multiple_of(6) {
            pre.push_str(&format!(
                "cbuf {}\n",
                rng.pick(&[1, 7, 64, 500, 8192, 100000])
            ));
        }
        if rng.next().is_multiple_of(8) {
            pre.push_str("cmethod 9\n");
        }
        let mode = rng.pick(&[0, 1, 2, 3, 4]);
        check(
            &format!("fc#{n}"),
            &basic(w, h, d, ct, il, &pre, mode, 100 + n),
        );
    }
}

#[test]
fn filter_change_mid_image() {
    let mut rng = Lcg(777);
    for n in 0..200 {
        let (ct, d) = rng.pick(&COMBOS);
        let (w, h) = rng.pick(&[(1u32, 4u32), (4, 1), (12, 12), (1, 1)]);
        let f1 = rng.pick(&[8, 16, 32, 64, 128, 248]);
        let f2 = rng.pick(&[8, 16, 32, 64, 128, 248, 0, 7]);
        let ch = channels(ct);
        let mut s = format!("ihdr {w} {h} {d} {ct} 0\n");
        if ct == 3 {
            s.push_str(&format!("palette {}\n", 1 << d.min(8)));
        }
        let split = h / 2;
        s.push_str(&format!(
            "filter 0 {f1}\nrows {n} 1 {ch} {d} 0\nwrite_info\nwrite_range 0 {split}\nfilter 0 {f2}\nwrite_range {split} {h}\nwrite_end\n"
        ));
        check(&format!("fmid#{n}"), &s);
    }
}

#[test]
fn error_paths() {
    // no write_info before write_row
    check("no-info", "ihdr 4 4 8 0 0\nrows 1 0 1 8 0\nwrite_row 1\n");
    // palette image without PLTE
    check("no-plte", "ihdr 4 4 8 3 0\nwrite_info\n");
    // write_end before IDAT
    check("end-no-idat", "ihdr 4 4 8 0 0\nwrite_info\nwrite_end\n");
    // unknown filter method
    check("bad-filter-method", "ihdr 4 4 8 0 0\nfilter 1 8\n");
    check("bad-filter-method2", "ihdr 4 4 8 0 0\nfilter 5 0\n");
    check(
        "filter-5",
        "ihdr 4 4 8 0 0\nfilter 0 5\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "filter-6",
        "ihdr 4 4 8 0 0\nfilter 0 6\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "filter-7",
        "ihdr 4 4 8 0 0\nfilter 0 7\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    // window bits / method warnings
    check("cwbits-hi", "ihdr 4 4 8 0 0\ncwbits 16\ncwbits 3\ntwbits 17\ntwbits 2\ncmethod 7\ntmethod 3\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n");
    // too many rows
    check(
        "too-many-rows",
        "ihdr 2 2 8 0 0\nrows 1 0 1 8 0\nwrite_info\nwrite_row 2\nwrite_row 1\nwrite_end\n",
    );
    // palette index out of range
    check(
        "bad-index",
        "ihdr 8 8 8 3 0\npalette 4\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "good-index",
        "ihdr 8 8 8 3 0\npalette 4\nrows 1 0 1 8 4\nwrite_info\nwrite_image\nwrite_end\n",
    );
    // write_png without rows
    check("png-no-rows", "ihdr 8 8 8 0 0\nwrite_png 0\n");
    // double write_info
    check(
        "double-info",
        "ihdr 3 3 8 0 0\nrows 1 0 1 8 0\nwrite_info\nwrite_info\nwrite_image\nwrite_end\n",
    );
    // MNG
    check(
        "mng-warn",
        "ihdr 3 3 8 2 0\nmng 4\nrows 1 0 3 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "mng-filter64-no-permit",
        "ihdr 5 4 8 2 0 0 64\nrows 1 0 3 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "mng-filter64-signature",
        "mng 4\nihdr 5 4 8 2 0 0 64\nrows 1 0 3 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "hdr-after-end",
        "ihdr 3 3 8 0 0\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\nwrite_end\n",
    );
}

#[test]
fn ancillary_chunks_all() {
    // every ancillary chunk, per colour type
    for &(ct, d) in COMBOS.iter() {
        for &il in &[0, 1] {
            let mut pre = String::new();
            pre.push_str("sbit 5 5 5 5 5\n");
            pre.push_str("gama 45455\n");
            pre.push_str("chrm 31270 32900 64000 33000 30000 60000 15000 6000\n");
            pre.push_str("srgb 0\n");
            pre.push_str("iccp profile 1036\n");
            pre.push_str("cicp 1 13 0 1\n");
            pre.push_str("clli 1000 400\n");
            pre.push_str("mdcv 15635 16450 34000 16000 13250 34500 7500 3000 10000000 1\n");
            match ct {
                3 => pre.push_str("trns_pal 3\nbkgd 2 0 0 0 0\nhist\n"),
                0 | 4 => pre.push_str("trns_color 0 0 0 1\nbkgd 0 0 0 0 1\n"),
                _ => pre.push_str("trns_color 1 2 3 0\nbkgd 0 7 8 9 0\n"),
            }
            pre.push_str("exif 24\noffs 10 -20 1\npcal purpose 0 100 0 2 unitname\nscal 1 1.5 2.5\nphys 2835 2835 1\ntime 2024 2 29 23 59 58\n");
            pre.push_str("splt pal8 8 5\nsplt pal16 16 3\n");
            pre.push_str("text -1 Author Someone\ntext 0 Comment compressed_text_here\ntext 1 Intl itext en-US rotulo\ntext 2 IntlC citext\n");
            pre.push_str("unknown teSt 1 0102030405\nunknown prVt 2 aabbcc\nunknown ruNk 8 99\n");
            check(
                &format!("anc {ct}/{d} il{il}"),
                &basic(9, 6, d, ct, il, &pre, 1, 5),
            );
        }
    }
}

#[test]
fn chunk_subsets() {
    // each chunk alone and in text-after-IDAT positions
    let singles = [
        "gama 100000\n",
        "gama 0\n",
        "srgb 3\n",
        "srgb 9\n",
        "chrm 31270 32900 64000 33000 30000 60000 15000 6000\n",
        "iccp x 132\n",
        "iccp bad 131\n",
        "cicp 9 16 0 1\n",
        "clli 0 0\n",
        "clli 10000 5000\n",
        "mdcv 15635 16450 34000 16000 13250 34500 7500 3000 1000 1\n",
        "exif 4\n",
        "offs 0 0 0\n",
        "offs -1 2147483647 1\n",
        "phys 0 0 0\n",
        "phys 4294967295 1 1\n",
        "time 1995 12 31 23 59 60\n",
        "time 0 0 0 0 0 0\n",
        "time 65535 13 32 24 60 61\n",
        "scal 2 0.001 1e3\n",
        "scal 1 1 1\n",
        "scal 3 1 1\n",
        "scal 1 -1 1\n",
        "pcal p 0 100 0 2 u\n",
        "pcal p 0 100 1 3 u\n",
        "pcal p 0 100 2 3 u\n",
        "pcal p 0 100 3 4 u\n",
        "pcal p 0 100 4 3 u\n",
        "pcal p 5 5 0 2 u\n",
        "pcal p 1 2 3 4 u\n",
        "text -1 k v\n",
        "text 0 k vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv\n",
        "text 1 k v en k2\n",
        "text 2 k v en k2\n",
        "text -1 k\n",
        "unknown aBcD 1 00\n",
        "unknown aBcd 1\n",
        "unknown ABCD 1 ff\n",
        "unknown aBcd 8 ff\n",
        "unknown aBcd 2 ff\n",
        "unknown zzzz 8 ff\nkeep zzzz 3\n",
        "unknown aBCd 2 ff\nkeep aBCd 1\n",
        "keep ALL 3\nunknown aBCd 2 ff\n",
        "unknown aBCd 8 ff\nkeep ALL 3\n",
        "unknown aBCd 8 ff\nkeep ALL 1\n",
        "unknown aBCd 8 ff\nkeep aBCd 3\nkeep ALL 1\n",
    ];
    for (n, s) in singles.iter().enumerate() {
        for &(ct, d) in &[(0, 8), (2, 8), (3, 4), (6, 16)] {
            check(
                &format!("single#{n} {ct}/{d}"),
                &basic(4, 4, d, ct, 0, s, 0, 3),
            );
        }
    }
}

#[test]
fn write_end_variants() {
    for &(ct, d) in &[(0, 8), (3, 2), (6, 8)] {
        for variant in 0..4 {
            let ch = channels(ct);
            let mut s = format!("ihdr 6 6 {d} {ct} 0\n");
            if ct == 3 {
                s.push_str("palette 4\n");
            }
            match variant {
                0 => s.push_str("time 2000 1 1 0 0 0\ntext -1 a b\ntext 0 c dddd\n"),
                1 => s.push_str("exif 8\nunknown teSt 8 01\n"),
                2 => s.push_str("text 1 a b en k\ntime 2000 1 1 0 0 0\n"),
                _ => {}
            }
            s.push_str(&format!("rows 1 0 {ch} {d} 3\nwrite_info\nwrite_image\n"));
            s.push_str(if variant == 3 {
                "write_end_null\n"
            } else {
                "write_end\n"
            });
            check(&format!("end#{ct}/{d}/{variant}"), &s);
        }
    }
}

#[test]
fn row_apis_and_status() {
    for &il in &[0, 1] {
        for &(ct, d) in &[(0, 8), (2, 16), (3, 4), (6, 8)] {
            let ch = channels(ct);
            let pal = if ct == 3 { "palette 16\n" } else { "" };
            // rows one at a time with passes
            check(
                &format!("passes il{il} {ct}/{d}"),
                &format!("ihdr 11 10 {d} {ct} {il}\n{pal}status\ninterlace_handling\nrows 3 1 {ch} {d} 0\nwrite_info\nwrite_passes\nwrite_end\n"),
            );
            check(
                &format!("rows-api il{il} {ct}/{d}"),
                &format!("ihdr 11 10 {d} {ct} {il}\n{pal}rows 3 1 {ch} {d} 0\ninterlace_handling\nwrite_info\nwrite_rows\nwrite_end\n"),
            );
            // flush
            check(
                &format!("flush il{il} {ct}/{d}"),
                &format!("ihdr 11 10 {d} {ct} {il}\n{pal}rows 3 1 {ch} {d} 0\nset_flush 3\nwrite_info\nwrite_row 4\nprobe\nflush\nprobe\nwrite_row 4\nflush\nwrite_row 2\nwrite_end\n"),
            );
            check(
                &format!("flush-neg il{il} {ct}/{d}"),
                &format!("ihdr 11 10 {d} {ct} {il}\n{pal}rows 3 1 {ch} {d} 0\nset_flush -5\nwrite_info\nwrite_image\nwrite_end\n"),
            );
            check(
                &format!("flush-1 il{il} {ct}/{d}"),
                &format!("ihdr 11 10 {d} {ct} {il}\n{pal}rows 3 1 {ch} {d} 0\nset_flush 1\nwrite_info\nwrite_image\nwrite_end\n"),
            );
            // user transform
            check(
                &format!("usertr il{il} {ct}/{d}"),
                &format!("ihdr 5 5 {d} {ct} {il}\n{pal}rows 3 1 {ch} {d} 0\nuser_tr\nwrite_info\nwrite_image\nwrite_end\n"),
            );
        }
    }
}

#[test]
fn mng_intrapixel() {
    // filter method 64 without a PNG signature: intrapixel differencing runs on RGB / RGBA rows
    for &(ct, d) in &[(2, 8), (2, 16), (6, 8), (6, 16), (0, 8), (4, 8), (3, 8)] {
        for &il in &[0, 1] {
            let ch = channels(ct);
            let pal = if ct == 3 { "palette 8\n" } else { "" };
            check(
                &format!("intrapixel {ct}/{d} il{il}"),
                &format!(
                    "mng 4\nihdr 7 5 {d} {ct} {il} 0 64\n{pal}sig 8\nrows 2 1 {ch} {d} 0\nwrite_info\nwrite_image\nwrite_end\n"
                ),
            );
            check(
                &format!("intrapixel-filter {ct}/{d} il{il}"),
                &format!(
                    "mng 4\nihdr 7 5 {d} {ct} {il} 0 64\n{pal}sig 8\nfilter 64 248\nrows 2 1 {ch} {d} 0\nwrite_info\nwrite_image\nwrite_end\n"
                ),
            );
        }
    }
}

#[test]
fn deprecated_and_misc_setters() {
    check("heur", "ihdr 4 4 8 0 0\nheur 1\nheur_fixed 2\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n");
    // flush after everything has been written does nothing
    check(
        "flush-after-all",
        "ihdr 4 4 8 0 0\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nflush\nwrite_end\n",
    );
    check(
        "flush-before-rows",
        "ihdr 4 4 8 0 0\nrows 1 0 1 8 0\nwrite_info\nflush\nwrite_image\nwrite_end\n",
    );
    check(
        "sig-partial",
        "ihdr 4 4 8 0 0\nsig 3\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
    check(
        "sig-full",
        "ihdr 4 4 8 0 0\nsig 8\nrows 1 0 1 8 0\nwrite_info\nwrite_image\nwrite_end\n",
    );
}

#[test]
fn write_info_split() {
    // png_write_info_before_PLTE then the rest
    for &(ct, d) in &[(2, 8), (3, 8)] {
        let ch = channels(ct);
        let pal = if ct == 3 { "palette 3\n" } else { "" };
        check(
            &format!("before-plte {ct}/{d}"),
            &format!("ihdr 5 5 {d} {ct} 0\n{pal}gama 45455\nsrgb 1\ntext -1 a b\nrows 1 1 {ch} {d} 0\nwrite_info_before_plte\nwrite_info\nwrite_image\nwrite_end\n"),
        );
    }
}

#[test]
fn text_compression_settings() {
    let mut rng = Lcg(99);
    for n in 0..120 {
        let mut pre = String::new();
        pre.push_str(&format!("tlevel {}\n", rng.pick(&[-1, 0, 1, 6, 9])));
        pre.push_str(&format!("tstrategy {}\n", rng.pick(&[0, 1, 2, 3, 4])));
        pre.push_str(&format!("tmem {}\n", rng.pick(&[1, 5, 8, 9])));
        pre.push_str(&format!("twbits {}\n", rng.pick(&[8, 9, 15, 20, 3])));
        pre.push_str(&format!("tmethod {}\n", rng.pick(&[8, 5])));
        pre.push_str("text 0 a bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\ntext 2 b cccccccccccccccccccccccccccccccccccccccccccccccccccccc en k\niccp prof 4000\n");
        check(&format!("tc#{n}"), &basic(6, 6, 8, 2, 0, &pre, 1, n));
    }
}

#[test]
fn time_conversion() {
    for &t in &[
        0i64,
        1,
        -1,
        86399,
        86400,
        951782400,
        951868800,
        1700000000,
        253402300799,
        -62135596800,
        4102444800,
        i64::MAX,
        i64::MIN,
        68256000,
        -86400 * 365,
    ] {
        let script = format!("time_t {t}\n");
        check(&format!("time_t {t}"), &script);
    }
}

#[test]
fn write_png_transforms() {
    // one transform bit at a time plus combinations, on formats where the result is well defined
    let bits: [(i32, &str); 11] = [
        (32, "invert_mono"),
        (64, "shift"),
        (4, "packing"),
        (256, "swap_alpha"),
        (2048, "strip_filler_before"),
        (4096, "strip_filler_after"),
        (128, "bgr"),
        (512, "swap_endian"),
        (8, "packswap"),
        (1024, "invert_alpha"),
        (0, "none"),
    ];
    for &(ct, d) in COMBOS.iter() {
        for &(bit, name) in bits.iter() {
            // user data format for this transform
            let mut uch = channels(ct);
            let mut ud = d as u32;
            let mut pre = String::from("sbit 1 1 1 1 1\n");
            if ct == 3 {
                pre.push_str("trns_pal 3\n");
            }
            match bit {
                64 => {
                    let m = (d.min(8)) as u32;
                    pre = format!(
                        "sbit {} {} {} {} {}\n",
                        m.max(1) - (m > 1) as u32,
                        m.max(1) - (m > 1) as u32,
                        m.max(1) - (m > 1) as u32,
                        m.max(1) - (m > 1) as u32,
                        m.max(1) - (m > 1) as u32
                    );
                }
                4 => {
                    if d < 8 {
                        ud = 8;
                    }
                }
                2048 | 4096 if (ct == 0 || ct == 2) => {
                    uch += 1;
                }
                _ => {}
            }
            if bit == 64 && ct == 3 {
                pre.push_str("trns_pal 3\n");
            }
            let pal = if ct == 3 {
                format!("palette {}\n", 1 << d.min(8))
            } else {
                String::new()
            };
            for &il in &[0, 1] {
                let s = format!(
                    "ihdr 7 6 {d} {ct} {il}\n{pal}{pre}rows 4 0 {uch} {ud} 0\nset_rows\nwrite_png {bit}\n"
                );
                check(&format!("wpng {ct}/{d} il{il} {name}"), &s);
            }
        }
    }
}

#[test]
fn write_png_transform_combos() {
    let mut rng = Lcg(4242);
    for n in 0..400 {
        let (ct, d) = rng.pick(&COMBOS);
        let il = rng.pick(&[0, 1]);
        let mut bits = 0;
        for &b in &[32, 64, 4, 256, 2048, 4096, 128, 512, 8, 1024] {
            if rng.next().is_multiple_of(3) {
                bits |= b;
            }
        }
        let mut uch = channels(ct);
        let mut ud = d as u32;
        if bits & 4 != 0 && d < 8 {
            ud = 8;
        }
        if bits & (2048 | 4096) != 0 && (ct == 0 || ct == 2) {
            uch += 1;
        }
        let pal = if ct == 3 {
            format!("palette {}\ntrns_pal 2\n", 1 << d.min(8))
        } else {
            String::new()
        };
        let m = (d.min(8)) as u32;
        let sb = format!("sbit {m} {m} {m} {m} {m}\n");
        let s = format!(
            "ihdr 9 5 {d} {ct} {il}\n{pal}{sb}rows {n} {} {uch} {ud} 0\nset_rows\nwrite_png {bits}\n",
            rng.pick(&[0, 1, 4])
        );
        check(&format!("wpngc#{n} {ct}/{d} bits{bits}"), &s);
    }
}

#[test]
fn direct_transforms() {
    let mut rng = Lcg(31337);
    for n in 0..300 {
        let (ct, d) = rng.pick(&COMBOS);
        let il = rng.pick(&[0, 1]);
        let mut pre = String::new();
        let mut uch = channels(ct);
        let mut ud = d as u32;
        let ia = rng.next().is_multiple_of(3);
        if rng.next().is_multiple_of(3) {
            pre.push_str("invert_mono\n");
        }
        if rng.next().is_multiple_of(3) {
            pre.push_str("bgr\n");
        }
        if rng.next().is_multiple_of(3) {
            pre.push_str("swap\n");
        }
        if rng.next().is_multiple_of(3) {
            pre.push_str("packswap\n");
        }
        if rng.next().is_multiple_of(3) {
            pre.push_str("swap_alpha\n");
        }
        if ia {
            pre.push_str("invert_alpha\n");
        }
        if rng.next().is_multiple_of(3) && d < 8 {
            pre.push_str("packing\n");
            ud = 8;
        }
        if rng.next().is_multiple_of(3) && (ct == 0 || ct == 2) {
            let loc = rng.pick(&[0, 1]);
            pre.push_str(&format!("filler 255 {loc}\n"));
            uch += 1;
        }
        if rng.next().is_multiple_of(3) {
            pre.push_str("status\n");
        }
        let pal = if ct == 3 {
            format!("palette {}\ntrns_pal 5\n", 1 << d.min(8))
        } else {
            String::new()
        };
        let s = format!(
            "ihdr 10 7 {d} {ct} {il}\n{pal}{pre}rows {n} 1 {uch} {ud} 0\nwrite_info\nwrite_image\nwrite_end\n"
        );
        check(&format!("dt#{n} {ct}/{d}"), &s);
    }
}

#[test]
fn write_callbacks_granularity() {
    // N: number of write-callback invocations must match C (chunk writer granularity)
    check(
        "n-writes",
        &basic(40, 40, 8, 2, 1, "text -1 a b\ngama 1\ncbuf 17\n", 0, 9),
    );
}

#[test]
fn large_images() {
    for &(w, h, d, ct, il) in &[
        (300u32, 200u32, 8, 6, 0),
        (257, 129, 16, 2, 1),
        (1000, 3, 1, 0, 0),
        (3, 1000, 8, 4, 1),
    ] {
        check(
            &format!("large {w}x{h}"),
            &basic(w, h, d, ct, il, "clevel 9\n", 1, 5),
        );
        check(
            &format!("large-def {w}x{h}"),
            &basic(w, h, d, ct, il, "", 3, 5),
        );
    }
}

#[allow(dead_code)]
fn _unused(_: &Path) {}
