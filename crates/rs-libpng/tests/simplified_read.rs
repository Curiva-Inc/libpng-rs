//! Differential tests of the simplified read API (`png_image_*` read side) against the original C libpng 1.6.59:
//! `tests/support/simpread_ref.c` is compiled with gcc against the oracle sources and run over the same
//! (file, format, background, stride, flags) matrix as the Rust port; one result line per case (return values,
//! `png_image` fields, the full 64-byte message buffer, and a hash of the whole output buffer incl. padding and a guard
//! byte, and of the colour-map) must be identical.
#![allow(clippy::too_many_arguments)]

use rs_libpng::simplified::*;
use rs_libpng::*;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn oracle_root() -> PathBuf {
    if let Ok(p) = std::env::var("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    for up in ["../../oracle", "../../../libpng-rs/oracle"] {
        let p = here.join(up);
        if p.join("libpng/png.h").exists() {
            return p;
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap()).join("curiva/libpng-rs/oracle")
}

fn tmp_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("simpread");
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Build the C reference harness (once; re-built when the C source is newer).
fn build_ref() -> PathBuf {
    let oracle = oracle_root();
    let lp = oracle.join("libpng");
    let zl = oracle.join("zlib");
    let out = tmp_dir();
    let exe = out.join("simpread_ref");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/simpread_ref.c");
    if let (Ok(a), Ok(b)) = (std::fs::metadata(&exe), std::fs::metadata(&src)) {
        if a.modified().unwrap() > b.modified().unwrap() {
            return exe;
        }
    }
    std::fs::copy(
        lp.join("scripts/pnglibconf.h.prebuilt"),
        out.join("pnglibconf.h"),
    )
    .unwrap();
    let mut cmd = Command::new("gcc");
    cmd.arg("-O1")
        .arg("-w")
        .arg("-DPNG_ARM_NEON_OPT=0")
        .arg("-DZ_SOLO=0");
    cmd.arg(format!("-I{}", out.display()))
        .arg(format!("-I{}", lp.display()))
        .arg(format!("-I{}", zl.display()));
    cmd.arg(&src);
    for f in [
        "png", "pngerror", "pngget", "pngmem", "pngpread", "pngread", "pngrio", "pngrtran",
        "pngrutil", "pngset", "pngtrans", "pngwio", "pngwrite", "pngwtran", "pngwutil",
    ] {
        cmd.arg(lp.join(format!("{f}.c")));
    }
    for f in [
        "adler32", "compress", "crc32", "deflate", "inffast", "inflate", "inftrees", "trees",
        "uncompr", "zutil",
    ] {
        cmd.arg(zl.join(format!("{f}.c")));
    }
    cmd.arg("-lm").arg("-o").arg(&exe);
    let st = cmd.status().expect("gcc");
    assert!(st.success(), "building the C reference harness failed");
    exe
}

fn png_files() -> Vec<PathBuf> {
    fn walk(d: &Path, v: &mut Vec<PathBuf>) {
        let mut ents: Vec<_> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        ents.sort();
        for p in ents {
            if p.is_dir() {
                walk(&p, v);
            } else if p.extension().map_or(false, |e| e == "png") {
                v.push(p);
            }
        }
    }
    let mut v = Vec::new();
    walk(&oracle_root().join("libpng"), &mut v);
    v
}

fn hex(m: &[u8; 64]) -> String {
    let mut s = String::new();
    for b in m {
        write!(s, "{b:02x}").unwrap();
    }
    s
}

fn show(tag: &str, im: &Image, ret: bool) -> String {
    format!(
        "{tag}={} w={} h={} fmt={} fl={} cme={} woe={} op={} msg={}",
        ret as i32,
        im.width,
        im.height,
        im.format,
        im.flags,
        im.colormap_entries,
        im.warning_or_error,
        im.opaque.is_some() as i32,
        hex(&im.message)
    )
}

fn fnv(p: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &b in p {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn begin(im: &mut Image, method: i32, name: &str, mem: &[u8]) -> bool {
    *im = Image::default();
    im.version = PNG_IMAGE_VERSION as u32;
    match method {
        0 | 3 | 4 => im.begin_read_from_memory(mem),
        1 => im.begin_read_from_file(Path::new(name)),
        5 => match std::fs::File::open(name) {
            Ok(f) => im.begin_read_from_reader(OneByteReader(f)),
            Err(_) => panic!("open"),
        },
        _ => match std::fs::File::open(name) {
            Ok(f) => im.begin_read_from_reader(f),
            Err(_) => panic!("open"),
        },
    }
}

/// A reader that never returns more than one byte per `read` (the C side uses a plain `FILE*`; results must agree).
struct OneByteReader(std::fs::File);

impl std::io::Read for OneByteReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(1);
        self.0.read(&mut buf[..n])
    }
}

const BGS: [Color; 4] = [
    Color {
        red: 0,
        green: 0,
        blue: 0,
    },
    Color {
        red: 48,
        green: 144,
        blue: 208,
    },
    Color {
        red: 119,
        green: 119,
        blue: 119,
    },
    Color {
        red: 255,
        green: 255,
        blue: 255,
    },
];

fn rust_lines(files: &[PathBuf], method: i32, level: i32) -> Vec<String> {
    let qcombos: Vec<[i32; 3]> = vec![[0, 0, 0]];
    let fcombos: Vec<[i32; 3]> = vec![
        [0, 0, 0],
        [1, 0, 0],
        [2, 0, 0],
        [3, 0, 0],
        [0, 1, 0],
        [0, 2, 0],
        [0, 3, 0],
        [1, 3, 0],
        [0, 0, 1],
        [1, 0, 1],
        [2, 0, 1],
        [0, 3, 1],
    ];
    // Level 2 ("mid"): background / negative and padded strides / 16-bit sRGB flag, but fewer combinations.
    let mcombos: Vec<[i32; 3]> = vec![[0, 0, 0], [1, 0, 0], [2, 1, 1], [3, 2, 0], [0, 3, 1]];
    let combos = match level {
        1 => fcombos,
        2 => mcombos,
        _ => qcombos,
    };
    let mut out = Vec::new();
    for f in files {
        let name = f.to_str().unwrap();
        let mem = std::fs::read(f).unwrap();
        let mem_size = match method {
            3 => mem.len() / 2,
            4 => mem.len().saturating_sub(1),
            _ => mem.len(),
        };
        let mem = &mem[..mem_size];
        let mut im = Image::default();
        let ret = begin(&mut im, method, name, mem);
        out.push(format!("{name} B {}", show("begin", &im, ret)));
        if !ret {
            continue;
        }
        im.free();
        for fmt in 0..128i32 {
            for c in &combos {
                let (bg, sm, fl) = (c[0], c[1], c[2]);
                let mut im2 = Image::default();
                assert!(
                    begin(&mut im2, method, name, mem),
                    "UNEXPECTED begin failure"
                );
                im2.format = fmt as u32;
                if fl != 0 {
                    im2.flags |= PNG_IMAGE_FLAG_16BIT_sRGB as u32;
                }
                let rs = image_row_stride(&im2);
                let stride: i32 = match sm {
                    0 => 0,
                    1 => (rs + 3) as i32,
                    2 => -(rs as i32),
                    _ => -((rs + 5) as i32),
                };
                let sz = if stride < 0 {
                    -stride
                } else if stride == 0 {
                    rs as i32
                } else {
                    stride
                };
                let bufsize = image_buffer_size(&im2, sz as u32) as usize;
                let mut buf = vec![0xA5u8; bufsize + 1];
                let mut cmap: Option<Vec<u8>> = None;
                let mut cmapsize = 0usize;
                if fmt & PNG_FORMAT_FLAG_COLORMAP != 0 {
                    cmapsize = image_colormap_size(&im2) as usize;
                    cmap = Some(vec![0xA5u8; cmapsize + 1]);
                }
                let hdr = format!("{name} F fmt={fmt} bg={bg} sm={sm} fl={fl}");
                let bgc = if bg != 0 {
                    Some(BGS[bg as usize])
                } else {
                    None
                };
                let r3 = im2.finish_read_with_background(
                    bgc,
                    &mut buf[..bufsize],
                    stride,
                    cmap.as_deref_mut().map(|c| &mut c[..cmapsize]),
                );
                out.push(format!(
                    "{hdr} {} buf={:016x} cm={:016x}",
                    show("fin", &im2, r3),
                    fnv(&buf),
                    cmap.as_ref().map_or(0, |c| fnv(c))
                ));
            }
        }
    }
    out
}

fn run(method: i32, level: i32) {
    let exe = build_ref();
    let files = png_files();
    assert!(files.len() > 100, "oracle PNG files not found");
    let list = tmp_dir().join(format!("list{method}.txt"));
    std::fs::write(
        &list,
        files
            .iter()
            .map(|p| p.to_str().unwrap().to_string() + "\n")
            .collect::<String>(),
    )
    .unwrap();
    let o = Command::new(&exe)
        .arg(&list)
        .arg(method.to_string())
        .arg(level.to_string())
        .output()
        .unwrap();
    assert!(o.status.success(), "C harness failed: {:?}", o.status);
    let c_out = String::from_utf8(o.stdout).unwrap();
    let c_lines: Vec<&str> = c_out.lines().collect();
    let r_lines = rust_lines(&files, method, level);
    let mut bad = 0;
    for i in 0..c_lines.len().max(r_lines.len()) {
        let (a, b) = (
            c_lines.get(i).copied().unwrap_or("<missing>"),
            r_lines.get(i).map(|s| s.as_str()).unwrap_or("<missing>"),
        );
        if a != b {
            if bad < 8 {
                eprintln!("MISMATCH line {i}\n  C   : {a}\n  Rust: {b}");
            }
            bad += 1;
        }
    }
    assert_eq!(
        bad,
        0,
        "{bad} of {} cases differ (method {method})",
        c_lines.len()
    );
    eprintln!("method {method}: {} cases identical", c_lines.len());
}

/// Matrix level for the memory method: full unless `SIMPREAD_QUICK` is set.
fn full_level() -> i32 {
    if std::env::var("SIMPREAD_QUICK").is_ok() {
        0
    } else {
        1
    }
}

/// Matrix level for the other methods: mid unless `SIMPREAD_QUICK` is set.
fn mid_level() -> i32 {
    if std::env::var("SIMPREAD_QUICK").is_ok() {
        0
    } else {
        2
    }
}

#[test]
fn read_from_memory_matches_c() {
    run(0, full_level());
}

#[test]
fn read_from_file_matches_c() {
    run(1, mid_level());
}

#[test]
fn read_from_reader_matches_c() {
    run(2, mid_level());
}

#[test]
fn read_from_truncated_memory_matches_c() {
    run(3, mid_level());
}

#[test]
fn read_from_memory_missing_last_byte_matches_c() {
    run(4, mid_level());
}

#[test]
fn read_from_one_byte_reader_matches_c() {
    run(5, 0);
}

/// Fixed error-path / API-misuse cases (see `edge_cases` in the C harness).
fn edge_lines(files: &[PathBuf]) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    // The Rust API checks the buffer length before the colour-map argument (the C library trusts the caller), so the
    // cases that must reach the colour-map check get a buffer that is large enough for every test image.
    let mut big = vec![0u8; 4 << 20];
    let bgc = Color {
        red: 10,
        green: 20,
        blue: 30,
    };
    let fresh = |v: u32| {
        let mut im = Image::default();
        im.version = v;
        im
    };
    let ver = PNG_IMAGE_VERSION as u32;
    for f in files {
        let name = f.to_str().unwrap();
        let mem = std::fs::read(f).unwrap();
        let size = mem.len();
        let line = |out: &mut Vec<String>, id: &str, parts: Vec<String>| {
            out.push(format!("{id} {}", parts.join(" ")))
        };
        let mut im = fresh(ver + 1);
        let r = im.begin_read_from_memory(&mem);
        line(&mut out, "E1", vec![show("m", &im, r)]);
        let mut im = fresh(0);
        let r = im.begin_read_from_file(Path::new(name));
        line(&mut out, "E2", vec![show("f", &im, r)]);
        let mut im = fresh(ver - 1);
        let r = im.begin_read_from_reader(std::fs::File::open(name).unwrap());
        line(&mut out, "E3", vec![show("s", &im, r)]);
        let mut im = fresh(ver);
        let r = im.begin_read_from_file(Path::new("/nonexistent/dir/x.png"));
        line(&mut out, "E4", vec![show("f", &im, r)]);
        let mut im = fresh(ver);
        let r = im.begin_read_from_memory(&mem[..0]);
        line(&mut out, "E5", vec![show("m", &im, r)]);
        let mut im = fresh(ver);
        let r = im.begin_read_from_memory(b"not a png at all, really not");
        line(&mut out, "E6", vec![show("m", &im, r)]);
        let mut im = fresh(ver);
        let r = im.begin_read_from_memory(&mem[..size.min(8)]);
        line(&mut out, "E7", vec![show("m", &im, r)]);
        let mut im = fresh(ver);
        let r = im.begin_read_from_memory(&mem[..size.min(20)]);
        line(&mut out, "E8", vec![show("m", &im, r)]);
        // Second begin on an image that already has an opaque pointer.
        let mut im = fresh(ver);
        let r = im.begin_read_from_memory(&mem);
        let a = show("m", &im, r);
        let r = im.begin_read_from_memory(&mem);
        let b = show("m2", &im, r);
        im.free();
        im.free();
        line(&mut out, "E9", vec![a, b]);
        let mut im = fresh(ver);
        im.begin_read_from_memory(&mem);
        im.format = 0xff;
        let r = im.finish_read_with_background(None, &mut big, 0, None);
        line(&mut out, "E10", vec![show("fin", &im, r)]);
        let mut im = fresh(ver);
        im.begin_read_from_memory(&mem);
        im.format = PNG_FORMAT_RGB_COLORMAP as u32;
        im.flags = 0;
        let r = im.finish_read_with_background(None, &mut big, 0, None);
        line(&mut out, "E11", vec![show("fin", &im, r)]);
        let mut im = fresh(ver);
        let r = im.finish_read_with_background(None, &mut buf, 0, None);
        line(&mut out, "E12", vec![show("fin", &im, r)]);
        let mut im = fresh(ver);
        im.begin_read_from_memory(&mem);
        im.format = PNG_FORMAT_GRAY as u32;
        if im.width.wrapping_mul(im.height) as usize <= buf.len() {
            let r = im.finish_read_with_background(Some(bgc), &mut buf, 0, None);
            let a = show("fin", &im, r);
            let r = im.finish_read_with_background(Some(bgc), &mut buf, 0, None);
            let b = show("fin2", &im, r);
            line(&mut out, "E13", vec![a, b]);
        } else {
            im.free();
            out.push("E13 skip".to_string());
        }
        let mut im = fresh(ver);
        im.begin_read_from_memory(&mem);
        im.version = 7;
        let r = im.finish_read_with_background(None, &mut buf, 0, None);
        line(&mut out, "E14", vec![show("fin", &im, r)]);
        im.free();
        let mut im = fresh(ver);
        im.begin_read_from_memory(&mem);
        im.format = PNG_FORMAT_RGBA as u32;
        im.width = 0x7fff_ffff / 4 + 1;
        let r = im.finish_read_with_background(None, &mut buf, 0, None);
        line(&mut out, "E15", vec![show("fin", &im, r)]);
        im.free();
    }
    out
}

#[test]
fn error_paths_match_c() {
    let exe = build_ref();
    let files = png_files();
    let list = tmp_dir().join("list9.txt");
    std::fs::write(
        &list,
        files
            .iter()
            .map(|p| p.to_str().unwrap().to_string() + "\n")
            .collect::<String>(),
    )
    .unwrap();
    let o = Command::new(&exe)
        .arg(&list)
        .arg("9")
        .arg("0")
        .output()
        .unwrap();
    assert!(o.status.success(), "C harness failed: {:?}", o.status);
    let c_out = String::from_utf8(o.stdout).unwrap();
    let c_lines: Vec<&str> = c_out.lines().collect();
    let r_lines = edge_lines(&files);
    let mut bad = 0;
    for i in 0..c_lines.len().max(r_lines.len()) {
        let (a, b) = (
            c_lines.get(i).copied().unwrap_or("<missing>"),
            r_lines.get(i).map(|s| s.as_str()).unwrap_or("<missing>"),
        );
        if a != b {
            if bad < 8 {
                eprintln!("MISMATCH line {i}\n  C   : {a}\n  Rust: {b}");
            }
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "{bad} of {} edge cases differ", c_lines.len());
    eprintln!("edge cases: {} lines identical", c_lines.len());
}
