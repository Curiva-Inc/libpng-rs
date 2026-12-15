//! Differential test of the read path (pngread.c non-simplified + pngrutil.c row side, with the chunk side and the
//! transforms it drives): the C original (oracle, built with `cc`) and the Rust port read every PNG of
//! `contrib/pngsuite`, `contrib/testpngs` (incl. crashers, badpal), `pngtest.png`... through `png_read_png` and
//! `png_read_row` loops with many transform combinations, and also through truncated / bit-flipped copies. The
//! traces (messages, info fields, per-row hashes) must be identical.
//!
//! Oracle location: `$LIBPNG_ORACLE` or `$HOME/curiva/libpng-rs/oracle` (needs `libpng/` and `zlib/`).
//! Set `READ_DIFF_FILTER=<substring>` to run only the cases whose line contains it, `READ_DIFF_VERBOSE=1` for
//! more mismatches in the output.

use rs_libpng::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

fn oracle_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LIBPNG_ORACLE") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").expect("HOME");
    PathBuf::from(home).join("curiva/libpng-rs/oracle")
}

fn build_harness(oracle: &Path, name: &str) -> PathBuf {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("read-harness");
    std::fs::create_dir_all(&out).unwrap();
    let exe = out.join(name);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/read_harness/{name}.c"));
    if let (Ok(e), Ok(s)) = (std::fs::metadata(&exe), std::fs::metadata(&src)) {
        if e.modified().unwrap() > s.modified().unwrap() {
            return exe;
        }
    }
    let lp = oracle.join("libpng");
    let zl = oracle.join("zlib");
    std::fs::copy(
        lp.join("scripts/pnglibconf.h.prebuilt"),
        out.join("pnglibconf.h"),
    )
    .unwrap();
    let mut cmd = Command::new("cc");
    cmd.arg("-O1")
        .arg("-w")
        .arg("-DPNG_ARM_NEON_OPT=0")
        .arg(format!("-I{}", out.display()))
        .arg(format!("-I{}", lp.display()))
        .arg(format!("-I{}", zl.display()));
    for f in [
        "png", "pngerror", "pngget", "pngmem", "pngpread", "pngread", "pngrio", "pngrtran",
        "pngrutil", "pngset", "pngtrans", "pngwio", "pngwrite", "pngwtran", "pngwutil",
    ] {
        cmd.arg(lp.join(format!("{f}.c")));
    }
    for f in [
        "adler32", "crc32", "deflate", "inffast", "inflate", "inftrees", "trees", "zutil",
        "compress", "uncompr",
    ] {
        cmd.arg(zl.join(format!("{f}.c")));
    }
    cmd.arg(&src).arg("-lm").arg("-o").arg(&exe);
    let st = cmd.status().expect("cc");
    assert!(st.success(), "building the C harness failed");
    exe
}

fn collect_pngs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut ents: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    ents.sort();
    for p in ents {
        if p.is_dir() {
            collect_pngs(&p, out);
        } else if p.extension().map(|e| e == "png").unwrap_or(false) {
            out.push(p);
        }
    }
}

// ------------------------------------------------------------------------------------------------------------
// The Rust side of the harness (mirrors read_harness.c)
// ------------------------------------------------------------------------------------------------------------

fn fnv(b: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &x in b {
        h ^= u64::from(x);
        h = h.wrapping_mul(1099511628211);
    }
    h
}

type Log = Rc<RefCell<String>>;

fn dump_info(log: &Log, info: &Info, tag: &str) {
    let _ = writeln!(
        log.borrow_mut(),
        "I {} {} {} bd={} ct={} il={} cm={} ft={} ch={} rb={} valid={:x}",
        tag,
        info.width,
        info.height,
        info.bit_depth,
        info.color_type,
        info.interlace_type,
        info.compression_type,
        info.filter_type,
        info.channels,
        info.rowbytes,
        info.valid
    );
    if info.valid & PNG_INFO_PLTE != 0 && !info.palette.is_empty() {
        let n = usize::from(info.num_palette);
        let mut bytes = Vec::new();
        for c in info.palette.iter().take(n) {
            bytes.extend_from_slice(&[c.red, c.green, c.blue]);
        }
        let _ = writeln!(
            log.borrow_mut(),
            "I PLTE {} {:x}",
            info.num_palette,
            fnv(&bytes)
        );
    }
    if info.valid & PNG_INFO_tRNS != 0 {
        let _ = writeln!(log.borrow_mut(), "I tRNS {}", info.num_trans);
    }
}

fn apply_transforms(png: &mut Png, info: &Info, t: i32, extra: u32) -> Result<()> {
    if t & PNG_TRANSFORM_SCALE_16 != 0 {
        png.set_scale_16()?;
    }
    if t & PNG_TRANSFORM_STRIP_16 != 0 {
        png.set_strip_16()?;
    }
    if t & PNG_TRANSFORM_STRIP_ALPHA != 0 {
        png.set_strip_alpha()?;
    }
    if t & PNG_TRANSFORM_PACKING != 0 {
        png.set_packing();
    }
    if t & PNG_TRANSFORM_PACKSWAP != 0 {
        png.set_packswap();
    }
    if t & PNG_TRANSFORM_EXPAND != 0 {
        png.set_expand()?;
    }
    if t & PNG_TRANSFORM_INVERT_MONO != 0 {
        png.set_invert_mono();
    }
    if t & PNG_TRANSFORM_SHIFT != 0 && info.valid & PNG_INFO_sBIT != 0 {
        let sb = info.sig_bit;
        png.set_shift(Some(&sb))?;
    }
    if t & PNG_TRANSFORM_BGR != 0 {
        png.set_bgr();
    }
    if t & PNG_TRANSFORM_SWAP_ALPHA != 0 {
        png.set_swap_alpha();
    }
    if t & PNG_TRANSFORM_SWAP_ENDIAN != 0 {
        png.set_swap();
    }
    if t & PNG_TRANSFORM_INVERT_ALPHA != 0 {
        png.set_invert_alpha();
    }
    if t & PNG_TRANSFORM_GRAY_TO_RGB != 0 {
        png.set_gray_to_rgb()?;
    }
    if t & PNG_TRANSFORM_EXPAND_16 != 0 {
        png.set_expand_16()?;
    }
    if extra & 1 != 0 {
        png.set_filler(0xab, PNG_FILLER_AFTER)?;
    }
    if extra & 2 != 0 {
        png.set_filler(0xcd, PNG_FILLER_BEFORE)?;
    }
    if extra & 4 != 0 {
        png.set_rgb_to_gray(1, -1.0, -1.0)?;
    }
    if extra & 8 != 0 {
        let bg = Color16 {
            index: 0,
            red: 0x8080,
            green: 0x8080,
            blue: 0x8080,
            gray: 0x8080,
        };
        png.set_gamma(2.2, 0.45455)?;
        png.set_background(Some(&bg), PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0)?;
    }
    if extra & 16 != 0 {
        png.set_gamma(2.2, 0.45455)?;
    }
    if extra & 32 != 0 {
        png.set_add_alpha(0x7fff, PNG_FILLER_AFTER)?;
    }
    Ok(())
}

fn pass_rows(h: u32, w: u32, pass: usize) -> i32 {
    const YSTART: [u32; 7] = [0, 0, 4, 0, 2, 0, 1];
    const YINC: [u32; 7] = [8, 8, 8, 4, 4, 2, 2];
    const XSTART: [u32; 7] = [0, 4, 0, 2, 0, 1, 0];
    const XINC: [u32; 7] = [8, 8, 4, 4, 2, 2, 1];
    let rows = (h + YINC[pass] - 1 - YSTART[pass]) / YINC[pass];
    let cols = (w + XINC[pass] - 1 - XSTART[pass]) / XINC[pass];
    if cols > 0 {
        rows as i32
    } else {
        0
    }
}

fn dump_row(log: &Log, idx: u32, r: &[u8]) {
    let _ = writeln!(log.borrow_mut(), "R {} {:016x}", idx, fnv(r));
}

/// Body of one case; `Err` = the C `setjmp` branch.
#[allow(clippy::too_many_arguments)]
fn run_case_inner(
    log: &Log,
    png: &mut Png,
    info: &mut Info,
    end_info: &mut Info,
    mode: &str,
    flags: u32,
    transforms: i32,
    extra: u32,
) -> Result<()> {
    if mode == "png" {
        png.read_png(info, transforms)?;
        dump_info(log, info, "end");
        let rowbytes = info.rowbytes;
        let height = info.height;
        if let Some(rows) = info.row_pointers.as_ref() {
            for (i, r) in rows.iter().enumerate().take(height as usize) {
                dump_row(log, i as u32, &r[..rowbytes]);
            }
        }
    } else {
        png.read_info(info)?;
        dump_info(log, info, "info");
        let (w, h) = (info.width, info.height);
        apply_transforms(png, info, transforms, extra)?;
        let mut passes = 1;
        if flags & 1 != 0 {
            passes = png.set_interlace_handling();
        }
        if flags & 8 != 0 {
            png.start_read_image()?;
        } else {
            png.read_update_info(info)?;
        }
        dump_info(log, info, "upd");
        let rowbytes = info.rowbytes;
        let total: i32 = if flags & 1 != 0 {
            h as i32 * passes
        } else if info.interlace_type == PNG_INTERLACE_ADAM7 as u8 {
            (0..7).map(|p| pass_rows(h, w, p)).sum()
        } else {
            h as i32
        };
        let mut rowbuf = vec![0u8; rowbytes + 8];
        let mut dspbuf = vec![0u8; rowbytes + 8];
        for i in 0..total {
            rowbuf.iter_mut().for_each(|b| *b = 0xaa);
            dspbuf.iter_mut().for_each(|b| *b = 0x55);
            if flags & 2 != 0 {
                png.read_row(Some(&mut rowbuf), Some(&mut dspbuf))?;
            } else if flags & 4 != 0 {
                png.read_row(None, Some(&mut dspbuf))?;
            } else if flags & 0x200 != 0 {
                png.read_row(None, None)?;
            } else {
                png.read_row(Some(&mut rowbuf), None)?;
            }
            if flags & 0x200 == 0 && flags & 4 == 0 {
                dump_row(log, i as u32, &rowbuf);
            }
            if flags & (2 | 4) != 0 {
                dump_row(log, i as u32 + 100000, &dspbuf);
            }
        }
        if flags & 0x40 != 0 {
        } else if flags & 0x80 != 0 {
            png.read_end(Some(end_info))?;
        } else if flags & 0x20 != 0 {
            png.read_end(None)?;
        } else {
            png.read_end(Some(info))?;
        }
        dump_info(log, info, "fin");
    }
    Ok(())
}

fn run_case(mode: &str, flags: u32, transforms: u32, extra: u32, data: Vec<u8>) -> String {
    let log: Log = Rc::new(RefCell::new(String::new()));
    let elog = log.clone();
    let wlog = log.clone();
    let error_fn: ErrorFn = Box::new(move |_p, m| {
        let _ = writeln!(elog.borrow_mut(), "E {}", String::from_utf8_lossy(m));
        Some(1)
    });
    let warn_fn: WarnFn = Box::new(move |_p, m| {
        let _ = writeln!(wlog.borrow_mut(), "W {}", String::from_utf8_lossy(m));
        None
    });
    let mut png = Png::create_read_struct("1.6.59", 0, Some(error_fn), Some(warn_fn))
        .expect("create_read_struct");
    let mut info = Box::new(Info::new());
    let mut end_info = Box::new(Info::new());
    let mut pos = 0usize;
    let read_fn: ReadFn = Box::new(move |p, out| {
        if data.len() - pos < out.len() {
            return Err(p.error("Read Error"));
        }
        out.copy_from_slice(&data[pos..pos + out.len()]);
        pos += out.len();
        Ok(())
    });
    png.set_read_fn(0, Some(read_fn));
    if flags & 0x100 != 0 {
        let slog = log.clone();
        png.set_read_status_fn(Some(Box::new(move |_p, row, pass| {
            let _ = writeln!(slog.borrow_mut(), "S {} {}", row, pass);
            Ok(())
        })));
    }
    let r = run_case_inner(
        &log,
        &mut png,
        &mut info,
        &mut end_info,
        mode,
        flags,
        transforms as i32,
        extra,
    );
    match r {
        Ok(()) => {
            log.borrow_mut().push_str("OK\n");
        }
        Err(_) => {
            log.borrow_mut().push_str("X\n");
        }
    }
    Png::destroy_read_struct(png, Some(info), Some(end_info));
    let s = log.borrow().clone();
    s
}

// ------------------------------------------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

const ALL_TRANSFORMS: [i32; 15] = [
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
    PNG_TRANSFORM_IDENTITY,
];

struct Case {
    line: String,
    data: Vec<u8>,
    mode: String,
    flags: u32,
    transforms: u32,
    extra: u32,
}

#[test]
fn read_path_matches_c_original() {
    let oracle = oracle_dir();
    if !oracle.join("libpng/png.c").exists() {
        panic!(
            "oracle not found at {} (set LIBPNG_ORACLE)",
            oracle.display()
        );
    }
    let harness = build_harness(&oracle, "read_harness");
    let work = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("read-diff-cases");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();

    let mut files = Vec::new();
    collect_pngs(&oracle.join("libpng/contrib/pngsuite"), &mut files);
    collect_pngs(&oracle.join("libpng/contrib/testpngs"), &mut files);
    for f in ["pngtest.png", "pngbar.png", "pngnow.png"] {
        files.push(oracle.join("libpng").join(f));
    }
    assert!(files.len() > 100, "found only {} files", files.len());

    // Build the list of (file, bytes) inputs: originals plus deterministic damaged copies.
    let mut inputs: Vec<(String, PathBuf, Vec<u8>, bool)> = Vec::new();
    let mut rng = Rng(0x1234_5678_9abc_def0);
    for (n, f) in files.iter().enumerate() {
        let bytes = std::fs::read(f).unwrap();
        let name = f
            .strip_prefix(&oracle)
            .unwrap()
            .display()
            .to_string()
            .replace('/', "_");
        inputs.push((name.clone(), f.clone(), bytes.clone(), true));
        // damaged copies for every file (cheap: only the quick modes run on them)
        let len = bytes.len();
        let mut variants: Vec<(String, Vec<u8>)> = Vec::new();
        for (k, cut) in [
            len / 3,
            (len * 2) / 3,
            len.saturating_sub(12),
            len.saturating_sub(1),
        ]
        .iter()
        .enumerate()
        {
            variants.push((format!("trunc{k}"), bytes[..(*cut).min(len)].to_vec()));
        }
        for k in 0..3 {
            if len > 40 {
                let mut b = bytes.clone();
                let pos = 8 + (rng.next() as usize) % (len - 8);
                b[pos] ^= 1 << (rng.next() % 8);
                variants.push((format!("flip{k}"), b));
            }
        }
        // drop the IEND chunk's CRC and append junk: "extra data" behaviours
        let mut b = bytes.clone();
        b.extend_from_slice(&[0, 0, 0, 0, b'I', b'D', b'A', b'T', 1, 2, 3, 4]);
        variants.push(("tailidat".to_string(), b));
        let _ = n;
        for (vn, vb) in variants {
            let p = work.join(format!("{name}.{vn}.png"));
            std::fs::write(&p, &vb).unwrap();
            inputs.push((format!("{name}.{vn}"), p, vb, false));
        }
    }

    // The cases.
    let mut cases: Vec<Case> = Vec::new();
    let add = |cases: &mut Vec<Case>,
               mode: &str,
               flags: u32,
               transforms: u32,
               extra: u32,
               path: &Path,
               data: &[u8]| {
        let line = format!(
            "{} {:x} {:x} {:x} {}",
            mode,
            flags,
            transforms,
            extra,
            path.display()
        );
        cases.push(Case {
            line,
            data: data.to_vec(),
            mode: mode.to_string(),
            flags,
            transforms,
            extra,
        });
    };
    for (_name, path, data, original) in &inputs {
        let ti = |t: i32| t as u32;
        // png_read_png: identity + every single transform + random combos (originals), identity + a few (damaged)
        add(&mut cases, "png", 0, 0, 0, path, data);
        if *original {
            for t in ALL_TRANSFORMS {
                add(&mut cases, "png", 0, ti(t), 0, path, data);
            }
            for _ in 0..8 {
                let mut t = 0;
                for &x in &ALL_TRANSFORMS {
                    if rng.next().is_multiple_of(3) {
                        t |= x;
                    }
                }
                add(&mut cases, "png", 0, ti(t), 0, path, data);
            }
            add(
                &mut cases,
                "png",
                0,
                ti(ALL_TRANSFORMS.iter().fold(0, |a, b| a | b)),
                0,
                path,
                data,
            );
        } else {
            add(
                &mut cases,
                "png",
                0,
                ti(PNG_TRANSFORM_EXPAND | PNG_TRANSFORM_STRIP_16),
                0,
                path,
                data,
            );
        }
        // row loops
        let flag_sets: &[u32] = if *original {
            &[
                0,
                1,
                3,
                4 | 1,
                1 | 8,
                0x100 | 1,
                1 | 0x80,
                1 | 0x20,
                1 | 0x40,
                0x200 | 1,
                2 | 8,
            ]
        } else {
            &[0, 1, 3]
        };
        for &fl in flag_sets {
            add(&mut cases, "rows", fl, 0, 0, path, data);
        }
        if *original {
            for &fl in &[0u32, 1, 3] {
                for t in [
                    PNG_TRANSFORM_PACKING,
                    PNG_TRANSFORM_PACKING | PNG_TRANSFORM_PACKSWAP,
                    PNG_TRANSFORM_EXPAND,
                    PNG_TRANSFORM_EXPAND | PNG_TRANSFORM_STRIP_16,
                    PNG_TRANSFORM_EXPAND | PNG_TRANSFORM_GRAY_TO_RGB,
                    PNG_TRANSFORM_EXPAND_16 | PNG_TRANSFORM_EXPAND,
                    PNG_TRANSFORM_PACKSWAP,
                    PNG_TRANSFORM_BGR | PNG_TRANSFORM_SWAP_ENDIAN,
                ] {
                    add(&mut cases, "rows", fl, ti(t), 0, path, data);
                }
                for &ex in &[1u32, 2, 4, 8, 16, 32, 1 | 4] {
                    add(
                        &mut cases,
                        "rows",
                        fl,
                        ti(PNG_TRANSFORM_EXPAND),
                        ex,
                        path,
                        data,
                    );
                }
            }
        }
    }
    let filter = std::env::var("READ_DIFF_FILTER").ok();
    if let Some(f) = &filter {
        cases.retain(|c| c.line.contains(f.as_str()));
    }
    eprintln!(
        "read_diff: {} cases over {} inputs",
        cases.len(),
        inputs.len()
    );

    // Run the C harness.
    let list = work.join("cases.txt");
    std::fs::write(
        &list,
        cases
            .iter()
            .map(|c| format!("{}\n", c.line))
            .collect::<String>(),
    )
    .unwrap();
    let out = Command::new(&harness)
        .arg(&list)
        .output()
        .expect("run harness");
    assert!(
        out.status.success(),
        "C harness failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut c_out: BTreeMap<String, String> = BTreeMap::new();
    let mut cur: Option<String> = None;
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("CASE ") {
            cur = Some(rest.to_string());
            c_out.insert(rest.to_string(), String::new());
        } else if let Some(k) = &cur {
            let e = c_out.get_mut(k).unwrap();
            e.push_str(l);
            e.push('\n');
        }
    }

    // Run the Rust port.
    let verbose = std::env::var("READ_DIFF_VERBOSE").is_ok();
    let mut mismatches = 0usize;
    let mut shown = 0usize;
    let mut panics = 0usize;
    std::panic::set_hook(Box::new(|_| {}));
    for c in &cases {
        let (mode, flags, transforms, extra, data) = (
            c.mode.clone(),
            c.flags,
            c.transforms,
            c.extra,
            c.data.clone(),
        );
        let r = std::panic::catch_unwind(move || run_case(&mode, flags, transforms, extra, data));
        let rust = match r {
            Ok(s) => s,
            Err(e) => {
                panics += 1;
                let msg = e
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| e.downcast_ref::<String>().cloned());
                format!("PANIC {:?}\n", msg)
            }
        };
        let want = c_out
            .get(&c.line)
            .cloned()
            .unwrap_or_else(|| "<missing C output>\n".into());
        if rust != want {
            mismatches += 1;
            if shown < if verbose { 100000 } else { 8 } {
                shown += 1;
                eprintln!(
                    "MISMATCH {}\n--- C\n{}--- Rust\n{}",
                    c.line,
                    trunc(&want),
                    trunc(&rust)
                );
            }
        }
    }
    let _ = std::panic::take_hook();
    eprintln!(
        "read_diff: {} cases, {} mismatches ({} panics)",
        cases.len(),
        mismatches,
        panics
    );
    assert_eq!(
        mismatches,
        0,
        "{mismatches} of {} cases differ from the C original",
        cases.len()
    );
}

fn trunc(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    if lines.len() <= 24 {
        return s.to_string();
    }
    let mut o = String::new();
    for l in &lines[..12] {
        o.push_str(l);
        o.push('\n');
    }
    o.push_str("  ...\n");
    for l in &lines[lines.len() - 10..] {
        o.push_str(l);
        o.push('\n');
    }
    o
}

// ------------------------------------------------------------------------------------------------------------
// Unit level: png_read_filter_row, png_do_read_interlace, png_combine_row (tests/read_harness/unit_harness.c)
// ------------------------------------------------------------------------------------------------------------

struct Lcg(u32);
impl Lcg {
    fn rnd(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 >> 8
    }
    fn fill(&mut self, b: &mut [u8]) {
        for x in b.iter_mut() {
            *x = self.rnd() as u8;
        }
    }
}

fn unit_rust() -> String {
    use rs_libpng::rrow::{do_read_interlace, read_filter_row};
    let depths: [u32; 9] = [1, 2, 4, 8, 16, 24, 32, 48, 64];
    let mut r = Lcg(12345);
    let mut o = String::new();
    let mut png = Png::new_raw(true);
    let (mut row, mut prev, mut dp, mut sp) = (
        vec![0u8; 1024],
        vec![0u8; 1024],
        vec![0u8; 1024],
        vec![0u8; 1024],
    );
    for &d in &depths {
        let mut w = 1u32;
        while w <= 40 {
            for f in 1..=4u8 {
                for k in 0..3 {
                    let ri = RowInfo {
                        width: w,
                        rowbytes: png_rowbytes(d as usize, w as usize),
                        color_type: 0,
                        bit_depth: 0,
                        channels: 0,
                        pixel_depth: d as u8,
                    };
                    png.pixel_depth = d as u8;
                    png.rr.read_filter[0] = None;
                    r.fill(&mut row);
                    r.fill(&mut prev);
                    read_filter_row(&mut png, &ri, &mut row, &prev, f);
                    let _ = writeln!(o, "F d={} w={} f={} k={} {:016x}", d, w, f, k, fnv(&row));
                }
            }
            w += if w < 20 { 1 } else { 7 };
        }
    }
    for &d in &depths {
        for pass in 0..6u32 {
            for w in 1..=40u32 {
                for tr in 0..2u32 {
                    let pw = png_pass_cols(w, pass);
                    if pw == 0 {
                        continue;
                    }
                    let mut ri = RowInfo {
                        width: pw,
                        rowbytes: png_rowbytes(d as usize, pw as usize),
                        color_type: 0,
                        bit_depth: 0,
                        channels: 0,
                        pixel_depth: d as u8,
                    };
                    r.fill(&mut row);
                    do_read_interlace(
                        &mut ri,
                        &mut row,
                        pass as i32,
                        if tr != 0 { PNG_PACKSWAP } else { 0 },
                    );
                    let _ = writeln!(
                        o,
                        "L d={} pass={} w={} tr={} rw={} rb={} {:016x}",
                        d,
                        pass,
                        w,
                        tr,
                        ri.width,
                        ri.rowbytes,
                        fnv(&row)
                    );
                }
            }
        }
    }
    let log: Log = Rc::new(RefCell::new(String::new()));
    let elog = log.clone();
    png.error_fn = Some(Box::new(move |_p, m| {
        let _ = writeln!(elog.borrow_mut(), "E {}", String::from_utf8_lossy(m));
        Some(1)
    }));
    // dd also selects the special depths 9..12 beyond the `depths` table, so it is not a plain index loop
    #[allow(clippy::needless_range_loop)]
    for dd in 0..12usize {
        let depth: u32 = if dd < 9 {
            depths[dd]
        } else if dd == 9 {
            12
        } else if dd == 10 {
            20
        } else {
            8
        };
        for pass in 0..7u32 {
            for w in 1..=30u32 {
                for il in 0..2u32 {
                    for tr in 0..4u32 {
                        for disp in 0..3u32 {
                            let mut trf = 0u32;
                            let rb = png_rowbytes(depth as usize, w as usize);
                            let display = disp as i32 - 1;
                            if tr & 1 != 0 {
                                trf |= PNG_INTERLACE;
                            }
                            if tr & 2 != 0 {
                                trf |= PNG_PACKSWAP;
                            }
                            if dd == 11 && (w & 1) != 0 {
                                continue;
                            }
                            r.fill(&mut sp);
                            r.fill(&mut dp);
                            png.big_row_buf = vec![0u8; ROW_OFF + 1];
                            png.big_row_buf.extend_from_slice(&sp);
                            png.transformed_pixel_depth = depth as u8;
                            png.width = w;
                            png.pass = pass as u8;
                            png.interlaced = il as u8;
                            png.transformations = trf;
                            png.info_rowbytes = if dd == 11 { rb + 1 } else { 0 };
                            match png.combine_row(&mut dp, display) {
                                Ok(()) => {
                                    let mut l = log.borrow_mut();
                                    let _ = writeln!(
                                        l,
                                        "C d={} pass={} w={} il={} tr={} disp={} {:016x}",
                                        depth,
                                        pass,
                                        w,
                                        il,
                                        tr,
                                        display,
                                        fnv(&dp)
                                    );
                                }
                                Err(_) => log.borrow_mut().push_str("X\n"),
                            }
                        }
                    }
                }
            }
        }
    }
    o.push_str(&log.borrow());
    o
}

#[test]
fn read_unit_matches_c_original() {
    let oracle = oracle_dir();
    let harness = build_harness(&oracle, "unit_harness");
    let out = Command::new(&harness).output().expect("run unit harness");
    assert!(out.status.success());
    let want = String::from_utf8_lossy(&out.stdout).to_string();
    let got = unit_rust();
    let (wl, gl): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
    let mut bad = 0;
    for i in 0..wl.len().max(gl.len()) {
        let (a, b) = (
            wl.get(i).copied().unwrap_or("<none>"),
            gl.get(i).copied().unwrap_or("<none>"),
        );
        if a != b {
            bad += 1;
            if bad <= 20 {
                eprintln!("line {i}: C   {a}\n         Rust {b}");
            }
        }
    }
    assert_eq!(bad, 0, "{bad} of {} lines differ", wl.len());
    eprintln!("read_unit: {} lines identical", wl.len());
}
