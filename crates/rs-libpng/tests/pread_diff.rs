//! Differential tests of the progressive reader (pngpread.c): the Rust port against the ORIGINAL C libpng 1.6.59.
//!
//! `pread_harness.c` is compiled with gcc together with the pinned C sources (oracle/libpng, oracle/zlib) and prints an
//! event log (info / row / end callbacks, warnings, errors, final info state) for every file of
//! contrib/{pngsuite,testpngs} fed in chunks of 1, 2, 7, 64, 1000 bytes and in one piece. The same log is produced
//! with `rs_libpng` and compared byte for byte. Corrupt and truncated variants check the error texts.

use rs_libpng::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::OnceLock;

const CHUNK_SIZES: [usize; 6] = [1, 2, 7, 64, 1000, 0];

fn oracle_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut cands = vec![manifest.join("../../oracle")];
    if let Ok(home) = std::env::var("HOME") {
        cands.push(PathBuf::from(home).join("curiva/libpng-rs/oracle"));
    }
    for c in cands {
        if c.join("libpng/png.c").exists() {
            return c;
        }
    }
    panic!("oracle/libpng not found: run `cargo xtask fetch-oracle` or set LIBPNG_RS_ORACLE");
}

fn scratch_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pread_diff");
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Compile the C harness (once per test process; the binary is reused while newer than its source).
fn harness() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let oracle = oracle_dir();
        let png = oracle.join("libpng");
        let zlib = oracle.join("zlib");
        let dir = scratch_dir();
        let bin = dir.join("pread_harness");
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pread_harness.c");
        let newest_src = std::fs::metadata(&src).unwrap().modified().unwrap();
        if let Ok(m) = std::fs::metadata(&bin) {
            if m.modified().unwrap() > newest_src {
                return bin;
            }
        }
        let inc = dir.join("inc");
        std::fs::create_dir_all(&inc).unwrap();
        std::fs::copy(
            png.join("scripts/pnglibconf.h.prebuilt"),
            inc.join("pnglibconf.h"),
        )
        .unwrap();
        let mut srcs: Vec<PathBuf> = [
            "png.c",
            "pngerror.c",
            "pngget.c",
            "pngmem.c",
            "pngpread.c",
            "pngread.c",
            "pngrio.c",
            "pngrtran.c",
            "pngrutil.c",
            "pngset.c",
            "pngtrans.c",
            "pngwio.c",
            "pngwrite.c",
            "pngwtran.c",
            "pngwutil.c",
        ]
        .iter()
        .map(|f| png.join(f))
        .collect();
        for f in [
            "adler32.c",
            "crc32.c",
            "deflate.c",
            "inffast.c",
            "inflate.c",
            "inftrees.c",
            "trees.c",
            "zutil.c",
            "compress.c",
            "uncompr.c",
        ] {
            srcs.push(zlib.join(f));
        }
        let out = Command::new("gcc")
            .arg("-O1")
            .arg("-w")
            .arg("-DPNG_ARM_NEON_OPT=0")
            .arg("-DPNG_INTEL_SSE_OPT=0")
            .arg(format!("-I{}", inc.display()))
            .arg(format!("-I{}", png.display()))
            .arg(format!("-I{}", zlib.display()))
            .arg("-o")
            .arg(&bin)
            .arg(&src)
            .args(&srcs)
            .arg("-lm")
            .output()
            .expect("gcc not runnable");
        assert!(
            out.status.success(),
            "harness compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin
    })
}

fn collect_pngs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut ents: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    ents.sort();
    for p in ents {
        if p.is_dir() {
            collect_pngs(&p, out);
        } else if p.extension().map(|e| e == "png").unwrap_or(false) {
            out.push(p);
        }
    }
}

fn suite_files() -> Vec<PathBuf> {
    let c = oracle_dir().join("libpng/contrib");
    let mut v = Vec::new();
    collect_pngs(&c.join("pngsuite"), &mut v);
    collect_pngs(&c.join("testpngs"), &mut v);
    v.push(oracle_dir().join("libpng/pngtest.png"));
    v
}

/// Deterministic corrupt / truncated variants of every 3rd suite file.
fn corrupt_files() -> Vec<PathBuf> {
    let dir = scratch_dir().join("corrupt");
    std::fs::create_dir_all(&dir).unwrap();
    let mut seed: u64 = 0x1234_5678_9abc_def1;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize
    };
    let mut out = Vec::new();
    for (i, f) in suite_files().iter().enumerate() {
        if i % 3 != 0 {
            continue;
        }
        let data = std::fs::read(f).unwrap();
        let stem = f.file_stem().unwrap().to_string_lossy().to_string();
        let mut variants: Vec<(String, Vec<u8>)> = Vec::new();
        variants.push(("trunc3".into(), data[..data.len() / 3].to_vec()));
        variants.push(("trunc1".into(), data[..data.len() - 1].to_vec()));
        variants.push((
            "trunc12".into(),
            data[..data.len().saturating_sub(12)].to_vec(),
        ));
        for k in 0..4 {
            let mut d = data.clone();
            let pos = if k == 0 {
                4 + next() % 20
            } else {
                8 + next() % (d.len() - 8)
            };
            let pos = pos.min(d.len() - 1);
            d[pos] ^= 1 << (next() % 8);
            variants.push((format!("flip{k}"), d));
        }
        // two corrupted bytes in the middle (IDAT data / chunk lengths)
        let mut d = data.clone();
        let mid = d.len() / 2;
        d[mid] = d[mid].wrapping_add(77);
        d[mid + 1] ^= 0xff;
        variants.push(("mid".into(), d));
        for (tag, d) in variants {
            let p = dir.join(format!("{i:03}-{stem}-{tag}.png"));
            std::fs::write(&p, d).unwrap();
            out.push(p);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The Rust side of the harness (same log format as pread_harness.c)
// ---------------------------------------------------------------------------------------------------------------

fn fnv(p: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &b in p {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

#[derive(Default)]
struct St {
    flags: u32,
    passes: i32,
    rowbytes: usize,
    height: u32,
    interlaced: bool,
    full: Vec<u8>,
}

fn apply(png: &mut Png, flags: u32) -> Result<()> {
    if flags & 0x002 != 0 {
        png.set_expand()?;
    }
    if flags & 0x004 != 0 {
        png.set_strip_16()?;
    }
    if flags & 0x008 != 0 {
        png.set_packing();
    }
    if flags & 0x010 != 0 {
        png.set_bgr();
    }
    if flags & 0x020 != 0 {
        png.set_gray_to_rgb()?;
    }
    if flags & 0x040 != 0 {
        png.set_filler(0xff, PNG_FILLER_AFTER)?;
    }
    if flags & 0x080 != 0 {
        png.set_swap();
    }
    if flags & 0x100 != 0 {
        png.set_packswap();
    }
    if flags & 0x200 != 0 {
        png.set_scale_16()?;
    }
    if flags & 0x400 != 0 {
        png.set_invert_alpha();
    }
    Ok(())
}

fn run_rust(flags: u32, name: &str, data: &[u8], chunk: usize) -> Vec<u8> {
    let log: Rc<RefCell<Vec<u8>>> = Rc::new(RefCell::new(Vec::new()));
    let st = Rc::new(RefCell::new(St {
        flags,
        ..Default::default()
    }));
    let l =
        |log: &Rc<RefCell<Vec<u8>>>, s: String| log.borrow_mut().extend_from_slice(s.as_bytes());
    l(&log, format!("CASE {} {} {:x}\n", name, chunk, flags));

    let (el, wl) = (log.clone(), log.clone());
    let error_fn: ErrorFn = Box::new(move |_p, msg| {
        let mut b = el.borrow_mut();
        b.extend_from_slice(b"E ");
        b.extend_from_slice(msg);
        b.push(b'\n');
        Some(1)
    });
    let warn_fn: WarnFn = Box::new(move |_p, msg| {
        let mut b = wl.borrow_mut();
        b.extend_from_slice(b"W ");
        b.extend_from_slice(msg);
        b.push(b'\n');
        None
    });
    let mut png = Png::create_read_struct("1.6.59", 0, Some(error_fn), Some(warn_fn))
        .expect("create_read_struct");
    let mut info = png.create_info_struct().expect("create_info_struct");

    let (ilog, ist) = (log.clone(), st.clone());
    let info_cb: ProgInfoFn = Box::new(move |png, info| {
        let mut s = ist.borrow_mut();
        l(
            &ilog,
            format!(
                "I {} {} {} {} {} {} {} {}\n",
                info.width,
                info.height,
                info.bit_depth,
                info.color_type,
                info.interlace_type,
                info.compression_type,
                info.filter_type,
                info.valid
            ),
        );
        s.passes = 1;
        if s.flags & 1 != 0 {
            s.passes = png.set_interlace_handling();
        }
        apply(png, s.flags)?;
        png.read_update_info(info)?;
        s.rowbytes = png.get_rowbytes(info);
        s.height = info.height;
        s.interlaced = info.interlace_type != 0;
        l(
            &ilog,
            format!(
                "U {} {} {} {} {}\n",
                s.rowbytes, info.channels, info.bit_depth, info.color_type, s.passes
            ),
        );
        s.full = vec![0u8; s.rowbytes * info.height as usize + 16];
        Ok(())
    });
    let (rlog, rst) = (log.clone(), st.clone());
    let row_cb: ProgRowFn = Box::new(move |png, new_row, row_num, pass| {
        let mut s = rst.borrow_mut();
        let Some(row) = new_row else {
            l(&rlog, format!("R {} {} NULL\n", row_num, pass));
            return Ok(());
        };
        let rb = s.rowbytes;
        l(
            &rlog,
            format!("R {} {} {} {:016x}\n", row_num, pass, rb, fnv(&row[..rb])),
        );
        if (!s.interlaced || s.flags & 1 != 0) && row_num < s.height {
            let off = row_num as usize * rb;
            png.progressive_combine_row(&mut s.full[off..], Some(&*row))?;
        }
        Ok(())
    });
    let (elog, est) = (log.clone(), st.clone());
    let end_cb: ProgInfoFn = Box::new(move |_png, _info| {
        let s = est.borrow();
        l(
            &elog,
            format!(
                "END {:016x}\n",
                fnv(&s.full[..s.rowbytes * s.height as usize])
            ),
        );
        Ok(())
    });
    if flags & 0x800 != 0 {
        png.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0)
            .unwrap();
    }
    if flags & 0x1000 != 0 {
        png.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_IF_SAFE, None, 0)
            .unwrap();
    }
    png.set_progressive_read_fn(0, Some(info_cb), Some(row_cb), Some(end_cb));

    let mut pos = 0;
    let mut ok = true;
    while pos < data.len() {
        let n = if chunk == 0 {
            data.len() - pos
        } else {
            chunk.min(data.len() - pos)
        };
        if png.process_data(&mut info, &data[pos..pos + n]).is_err() {
            ok = false;
            break;
        }
        pos += n;
    }
    if ok {
        l(&log, format!("FED {}\n", pos));
    }
    let valid = info.valid;
    let ntext = info.text.len();
    let npal = if valid & PNG_INFO_PLTE != 0 {
        info.num_palette as usize
    } else {
        0
    };
    let ntrans = if valid & PNG_INFO_tRNS != 0 {
        info.num_trans as usize
    } else {
        0
    };
    l(
        &log,
        format!(
            "F {} {} {} {} {} {}\n",
            valid,
            ntext,
            npal,
            ntrans,
            info.unknown_chunks.len(),
            info.width
        ),
    );
    let out = log.borrow().clone();
    out
}

// ---------------------------------------------------------------------------------------------------------------

fn split_cases(out: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut m = BTreeMap::new();
    let mut cur_key = String::new();
    let mut cur: Vec<u8> = Vec::new();
    for line in out.split_inclusive(|&b| b == b'\n') {
        if line.starts_with(b"CASE ") {
            if !cur_key.is_empty() {
                m.insert(cur_key.clone(), std::mem::take(&mut cur));
            }
            cur_key = String::from_utf8_lossy(&line[5..line.len() - 1]).to_string();
        }
        cur.extend_from_slice(line);
    }
    if !cur_key.is_empty() {
        m.insert(cur_key, cur);
    }
    m
}

struct Totals {
    cases: usize,
    with_end: usize,
    with_error: usize,
    with_warning: usize,
    rows: usize,
}

fn compare_set(files: &[PathBuf], flags: u32, tot: &mut Totals) {
    let mut cmd = Command::new(harness());
    cmd.arg(format!("{flags:x}"));
    for f in files {
        cmd.arg(f);
    }
    let out = cmd.output().expect("run harness");
    assert!(
        out.status.success(),
        "C harness failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let expected = split_cases(&out.stdout);
    let mut fails: Vec<String> = Vec::new();
    for f in files {
        let data = std::fs::read(f).unwrap();
        let name = f.to_string_lossy().to_string();
        for &chunk in &CHUNK_SIZES {
            let key = format!("{} {} {:x}", name, chunk, flags);
            let want = expected
                .get(&key)
                .unwrap_or_else(|| panic!("C harness produced no case {key}"));
            let got = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_rust(flags, &name, &data, chunk)
            })) {
                Ok(g) => g,
                Err(_) => b"PANIC\n".to_vec(),
            };
            tot.cases += 1;
            let ws = String::from_utf8_lossy(want);
            tot.rows += ws.lines().filter(|l| l.starts_with("R ")).count();
            if ws.lines().any(|l| l.starts_with("END")) {
                tot.with_end += 1;
            }
            if ws.lines().any(|l| l.starts_with("E ")) {
                tot.with_error += 1;
            }
            if ws.lines().any(|l| l.starts_with("W ")) {
                tot.with_warning += 1;
            }
            if &got != want {
                let gs = String::from_utf8_lossy(&got).to_string();
                let first = ws
                    .lines()
                    .zip(gs.lines())
                    .enumerate()
                    .find(|(_, (a, b))| a != b)
                    .map(|(i, (a, b))| format!("line {i}: C `{a}` vs Rust `{b}`"))
                    .unwrap_or_else(|| {
                        format!(
                            "length differs: C {} lines, Rust {} lines",
                            ws.lines().count(),
                            gs.lines().count()
                        )
                    });
                fails.push(format!("{key}: {first}"));
            }
        }
    }
    if !fails.is_empty() {
        let n = fails.len();
        let shown: Vec<_> = fails.into_iter().take(12).collect();
        panic!(
            "{n} progressive-read mismatches (flags {flags:#x}):\n{}",
            shown.join("\n")
        );
    }
}

const FLAG_SETS: [u32; 8] = [
    0x000,
    0x001,
    0x003,
    0x001 | 0x002 | 0x004 | 0x020 | 0x040,
    0x001 | 0x008 | 0x010 | 0x080 | 0x100,
    0x001 | 0x002 | 0x200 | 0x400 | 0x040,
    0x801 | 0x002,
    0x1001 | 0x008,
];

#[test]
fn progressive_matches_c_on_suite() {
    let files = suite_files();
    assert!(
        files.len() >= 190,
        "expected the whole PngSuite + testpngs, found {}",
        files.len()
    );
    let mut tot = Totals {
        cases: 0,
        with_end: 0,
        with_error: 0,
        with_warning: 0,
        rows: 0,
    };
    for flags in FLAG_SETS {
        compare_set(&files, flags, &mut tot);
    }
    println!(
        "suite: {} cases, {} reached END, {} ended in an error, {} had warnings, {} row callbacks compared",
        tot.cases, tot.with_end, tot.with_error, tot.with_warning, tot.rows
    );
    assert!(
        tot.with_end > tot.cases / 2,
        "test is vacuous: too few complete decodes"
    );
    std::io::stdout().flush().unwrap();
}

#[test]
fn progressive_error_text_matches_c_on_corrupt_inputs() {
    let files = corrupt_files();
    assert!(files.len() > 400);
    let mut tot = Totals {
        cases: 0,
        with_end: 0,
        with_error: 0,
        with_warning: 0,
        rows: 0,
    };
    for flags in [0x000, 0x001, 0x001 | 0x002 | 0x040, 0x801, 0x1001 | 0x002] {
        compare_set(&files, flags, &mut tot);
    }
    println!(
        "corrupt: {} cases, {} reached END, {} ended in an error, {} had warnings, {} row callbacks compared",
        tot.cases, tot.with_end, tot.with_error, tot.with_warning, tot.rows
    );
    assert!(
        tot.with_error > tot.cases / 4,
        "test is vacuous: too few error cases"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Small API tests (texts and values taken from pngpread.c)
// ---------------------------------------------------------------------------------------------------------------

fn new_png() -> (Png, Box<Info>, Rc<RefCell<Vec<String>>>) {
    let msgs: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let (e, w) = (msgs.clone(), msgs.clone());
    let error_fn: ErrorFn = Box::new(move |_p, m| {
        e.borrow_mut()
            .push(format!("E {}", String::from_utf8_lossy(m)));
        Some(1)
    });
    let warn_fn: WarnFn = Box::new(move |_p, m| {
        w.borrow_mut()
            .push(format!("W {}", String::from_utf8_lossy(m)));
        None
    });
    let png = Png::create_read_struct("1.6.59", 0, Some(error_fn), Some(warn_fn)).unwrap();
    let info = png.create_info_struct().unwrap();
    (*png, info, msgs)
}

#[test]
fn progressive_ptr_roundtrip_and_skip_warning() {
    let (mut png, _info, msgs) = new_png();
    png.set_progressive_read_fn(0xdead_beef, None, None, None);
    assert_eq!(png.get_progressive_ptr(), 0xdead_beef);
    assert_eq!(png.get_io_ptr(), 0xdead_beef);
    // png_process_data_skip is only an application warning (PNG_FLAG_APP_WARNINGS_WARN is set on read structs)
    assert_eq!(png.process_data_skip().unwrap(), 0);
    assert_eq!(
        *msgs.borrow(),
        vec![
            "W png_process_data_skip is not implemented in any current version of libpng"
                .to_string()
        ]
    );
    // ... and an error once the application asked for errors
    png.flags &= !PNG_FLAG_APP_WARNINGS_WARN;
    let e = png.process_data_skip().unwrap_err();
    assert_eq!(
        e.message,
        b"png_process_data_skip is not implemented in any current version of libpng"
    );
}

#[test]
fn signature_errors_match_c_texts() {
    for (data, want) in [
        (&b"\x89PNG\r\n\x1a\n"[..], None),
        (&b"GIF89a.."[..], Some("Not a PNG file")),
        (&b"\x89PNG\r\x0a\x1a\x0a"[..], None),
        (
            &b"\x89PNG\n\x0d\x1a\x0a"[..],
            Some("PNG file corrupted by ASCII conversion"),
        ),
        (&b"\x89"[..], None),
        (&b"X"[..], Some("Not a PNG file")),
    ] {
        let (mut png, mut info, _m) = new_png();
        png.set_progressive_read_fn(0, None, None, None);
        let r = png.process_data(&mut info, data);
        match want {
            None => assert!(r.is_ok(), "{data:?}"),
            Some(m) => assert_eq!(r.unwrap_err().message, m.as_bytes(), "{data:?}"),
        }
    }
}

#[test]
fn save_buffer_allocation_failure_text() {
    let (mut png, mut info, msgs) = new_png();
    png.set_progressive_read_fn(0, None, None, None);
    png.alloc_limit = 100; // png_malloc_warn(257) fails
    let r = png.process_data(&mut info, b"\x89PNG\r\n\x1a\n\0\0\0");
    assert_eq!(
        r.unwrap_err().message,
        b"Insufficient memory for save_buffer"
    );
    assert_eq!(
        *msgs.borrow(),
        vec![
            "W Out of memory".to_string(),
            "E Insufficient memory for save_buffer".to_string()
        ]
    );
}

#[test]
fn pause_without_callbacks() {
    let (mut png, mut info, _m) = new_png();
    png.set_progressive_read_fn(0, None, None, None);
    png.process_data(&mut info, b"\x89PN").unwrap();
    // everything is saved already: nothing remains for the caller to resupply
    assert_eq!(png.process_data_pause(false).unwrap(), 0);
    assert_eq!(png.process_data_pause(true).unwrap(), 0);
}
