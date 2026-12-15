//! Differential tests of the simplified write API against the pristine C libpng (`oracle/libpng`, built with `gcc`
//! together with `tests/c/simpwrite_harness.c`): byte-identical PNG output, identical return values, identical
//! `memory_bytes` / `warning_or_error` / `colormap_entries` / `message` for every `PNG_FORMAT_*` x
//! `convert_to_8bit` x stride x colour-map x flag combination on synthetic and decoded images.

use rs_libpng::simplified::Image;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

// --------------------------------------------------------------------------------------------------------------
// The C harness
// --------------------------------------------------------------------------------------------------------------

fn oracle_dir() -> PathBuf {
    if let Ok(d) = std::env::var("LIBPNG_RS_ORACLE") {
        return PathBuf::from(d);
    }
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle");
    if local.join("libpng/png.c").exists() {
        return local;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("curiva/libpng-rs/oracle")
}

static BUILD: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Compile the pristine C library + harness once; returns the harness executable.
fn harness() -> PathBuf {
    let mut g = BUILD.lock().unwrap();
    if let Some(p) = g.as_ref() {
        return p.clone();
    }
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("simpwrite-oracle");
    std::fs::create_dir_all(&out).unwrap();
    let exe = out.join("harness");
    let o = oracle_dir();
    assert!(
        o.join("libpng/png.c").exists(),
        "oracle sources not found at {}",
        o.display()
    );
    std::fs::copy(
        o.join("libpng/scripts/pnglibconf.h.prebuilt"),
        out.join("pnglibconf.h"),
    )
    .unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/simpwrite_harness.c");
    let mut cmd = Command::new("gcc");
    cmd.args(["-O1", "-w", "-DPNG_ARM_NEON_OPT=0"])
        .arg(format!("-I{}", out.display()))
        .arg(format!("-I{}", o.join("libpng").display()))
        .arg(format!("-I{}", o.join("zlib").display()))
        .arg("-o")
        .arg(&exe)
        .arg(&src);
    for f in [
        "png", "pngerror", "pngget", "pngmem", "pngpread", "pngread", "pngrio", "pngrtran",
        "pngrutil", "pngset", "pngtrans", "pngwio", "pngwrite", "pngwtran", "pngwutil",
    ] {
        cmd.arg(o.join("libpng").join(format!("{f}.c")));
    }
    for f in [
        "adler32", "compress", "crc32", "deflate", "infback", "inffast", "inflate", "inftrees",
        "trees", "uncompr", "zutil",
    ] {
        cmd.arg(o.join("zlib").join(format!("{f}.c")));
    }
    cmd.arg("-lm");
    let st = cmd.status().expect("gcc");
    assert!(st.success(), "building the C oracle harness failed");
    *g = Some(exe.clone());
    exe
}

#[derive(Debug, PartialEq, Eq, Clone)]
struct Outcome {
    ret: i32,
    memory_bytes: Option<usize>,
    woe: u32,
    ce: u32,
    msg: String,
}

fn parse_line(line: &str) -> Outcome {
    let mut o = Outcome {
        ret: -99,
        memory_bytes: None,
        woe: 0,
        ce: 0,
        msg: String::new(),
    };
    let (head, msg) = line.split_once(" msg=").unwrap_or((line, ""));
    o.msg = msg.trim_end_matches('\n').to_string();
    for tok in head.split_whitespace() {
        let (k, v) = tok.split_once('=').unwrap();
        match k {
            "ret" => o.ret = v.parse().unwrap(),
            "memory_bytes" | "mb" => o.memory_bytes = Some(v.parse().unwrap()),
            "woe" => o.woe = v.parse().unwrap(),
            "ce" => o.ce = v.parse().unwrap(),
            _ => panic!("bad harness line {line}"),
        }
    }
    o
}

/// One working directory per test (tests run on parallel threads).
struct Work {
    dir: PathBuf,
    exe: PathBuf,
}

impl Work {
    fn new(name: &str) -> Work {
        let exe = harness();
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("simpwrite-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Work { dir, exe }
    }
}

#[derive(Clone)]
struct Case {
    format: u32,
    flags: u32,
    entries: u32,
    width: u32,
    height: u32,
    convert: i32,
    stride: i32,
    buf: Vec<u8>,
    cmap: Option<Vec<u8>>,
}

impl Case {
    fn image(&self) -> Image {
        let mut im = Image::new();
        im.format = self.format;
        im.flags = self.flags;
        im.colormap_entries = self.entries;
        im.width = self.width;
        im.height = self.height;
        im
    }
}

impl Work {
    fn run(
        &self,
        op: &str,
        c: &Case,
        memsize: i64,
        out: Option<&str>,
        version: Option<u32>,
        preset: Option<u32>,
    ) -> (Outcome, Vec<u8>) {
        std::fs::write(self.dir.join("in.bin"), &c.buf).unwrap();
        let cm = match &c.cmap {
            Some(m) => {
                std::fs::write(self.dir.join("cmap.bin"), m).unwrap();
                self.dir.join("cmap.bin").to_string_lossy().to_string()
            }
            None => "-".to_string(),
        };
        let outp = out.map(|o| self.dir.join(o));
        let mut cmd = Command::new(&self.exe);
        cmd.arg(op)
            .arg(c.format.to_string())
            .arg(c.flags.to_string())
            .arg(c.entries.to_string())
            .arg(c.width.to_string())
            .arg(c.height.to_string())
            .arg(c.convert.to_string())
            .arg(c.stride.to_string())
            .arg(memsize.to_string())
            .arg(self.dir.join("in.bin"))
            .arg(&cm)
            .arg(
                outp.as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or("-".into()),
            );
        if let Some(v) = version {
            cmd.arg(v.to_string());
        }
        if let Some(p) = preset {
            cmd.env("PRESET_WOE", p.to_string());
        }
        let o = cmd.output().expect("harness");
        assert!(
            o.status.success(),
            "harness crashed ({:?}) for format {} stride {} {}x{}",
            o.status,
            c.format,
            c.stride,
            c.width,
            c.height
        );
        let line = String::from_utf8_lossy(&o.stdout).to_string();
        let data = match &outp {
            Some(p) if p.exists() => std::fs::read(p).unwrap(),
            _ => Vec::new(),
        };
        (parse_line(line.lines().next().unwrap_or("")), data)
    }
}

fn outcome_of(im: &Image, ret: i32, mb: Option<usize>) -> Outcome {
    Outcome {
        ret,
        memory_bytes: mb,
        woe: im.warning_or_error,
        ce: im.colormap_entries,
        msg: String::from_utf8_lossy(im.message_bytes()).to_string(),
    }
}

// --------------------------------------------------------------------------------------------------------------
// Deterministic data
// --------------------------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

const SPECIALS: [u16; 17] = [
    0, 1, 2, 127, 128, 129, 254, 255, 256, 257, 32767, 32768, 65406, 65407, 65408, 65534, 65535,
];

fn sample(rng: &mut Lcg, mode: u32, linear: bool) -> u16 {
    let v = match mode {
        0 => (rng.next() & 0xffff) as u16,
        1 => {
            if rng.next().is_multiple_of(2) {
                SPECIALS[(rng.next() as usize) % SPECIALS.len()]
            } else {
                (rng.next() & 0xffff) as u16
            }
        }
        _ => ((rng.next() % 64) * 1000 + (rng.next() % 7)) as u16, // smooth-ish
    };
    if linear {
        v
    } else {
        v & 0xff
    }
}

fn channels(fmt: u32) -> usize {
    ((fmt & 3) + 1) as usize
}

fn fill_samples(n: usize, linear: bool, mode: u32, rng: &mut Lcg) -> Vec<u8> {
    let mut v = Vec::with_capacity(n * 2);
    for _ in 0..n {
        let s = sample(rng, mode, linear);
        if linear {
            v.extend_from_slice(&s.to_ne_bytes());
        } else {
            v.push(s as u8);
        }
    }
    v
}

/// Pixel buffer for `fmt` with the given (resolved) stride; colour-mapped pixels are indices.
fn make_buffer(
    fmt: u32,
    w: u32,
    h: u32,
    stride: i32,
    entries: u32,
    mode: u32,
    rng: &mut Lcg,
) -> Vec<u8> {
    let colormap = fmt & 8 != 0;
    let linear = !colormap && fmt & 4 != 0;
    let ch = if colormap { 1 } else { channels(fmt) };
    let m = w as usize * ch;
    let s = if stride == 0 {
        m
    } else {
        stride.unsigned_abs() as usize
    };
    let total = if h == 0 || w == 0 {
        0
    } else {
        (h as usize - 1) * s.max(m) + m
    };
    if colormap {
        let mut v = Vec::with_capacity(total);
        for _ in 0..total {
            let r = rng.next();
            let e = entries.max(1);
            // 8% out-of-range palette indices (these make the write fail with "Wrote palette index exceeding
            // num_palette"); mode 2 is the "must succeed" generator used by `larger_images`, so it stays in range.
            v.push(if mode != 2 && r % 100 < 8 {
                (r >> 8) as u8
            } else {
                ((r >> 8) % e.min(256)) as u8
            });
        }
        v
    } else {
        fill_samples(total, linear, mode, rng)
    }
}

fn make_cmap(fmt: u32, entries: u32, mode: u32, rng: &mut Lcg) -> Vec<u8> {
    let linear = fmt & 4 != 0;
    let n = entries.min(256) as usize * channels(fmt);
    fill_samples(n, linear, mode, rng)
}

// --------------------------------------------------------------------------------------------------------------
// Comparison
// --------------------------------------------------------------------------------------------------------------

/// Run `write_to_memory_c` and the C `png_image_write_to_memory` with the same memory size and compare everything.
fn compare_mem(w: &Work, c: &Case, memsize: usize, preset: Option<u32>, label: &str) -> Outcome {
    let (co, cdata) = w.run("mem", c, memsize as i64, Some("out.bin"), None, preset);
    let mut im = c.image();
    if let Some(p) = preset {
        im.warning_or_error = p;
        im.set_message(b"preset message");
    }
    let mut mem = vec![0xA5u8; memsize.max(1)];
    let mut mb = memsize;
    let ret = im.write_to_memory_c(
        Some(&mut mem[..memsize]),
        Some(&mut mb),
        c.convert,
        Some(&c.buf),
        c.stride,
        c.cmap.as_deref(),
    );
    let ro = outcome_of(&im, ret, Some(mb));
    assert_eq!(ro, co, "{label}: outcome differs (format {:#x} flags {} entries {} {}x{} conv {} stride {} mem {})", c.format, c.flags, c.entries, c.width, c.height, c.convert, c.stride, memsize);
    assert!(mem[..memsize] == cdata[..memsize.min(cdata.len())] || cdata.is_empty() && memsize == 0, "{label}: bytes differ (format {:#x} flags {} entries {} {}x{} conv {} stride {} mem {} ret {})", c.format, c.flags, c.entries, c.width, c.height, c.convert, c.stride, memsize, ret);
    // The image must have been freed whatever happened.
    assert!(im.opaque.is_none(), "{label}: image not freed");
    co
}

/// The C count (memory == NULL) vs `write_to_memory_c(None, ..)`; returns the C outcome (so the caller knows the size).
fn compare_count(w: &Work, c: &Case, label: &str) -> Outcome {
    let (co, _) = w.run("mem_nullmem", c, 0, None, None, None);
    let mut im = c.image();
    let mut mb = 777usize;
    let ret = im.write_to_memory_c(
        None,
        Some(&mut mb),
        c.convert,
        Some(&c.buf),
        c.stride,
        c.cmap.as_deref(),
    );
    let ro = outcome_of(&im, ret, Some(mb));
    assert_eq!(
        ro, co,
        "{label}: count outcome differs (format {:#x} flags {} entries {} {}x{} conv {} stride {})",
        c.format, c.flags, c.entries, c.width, c.height, c.convert, c.stride
    );
    co
}

/// Full comparison for one case: count pass, exact fit, one byte short, generous.
fn compare_case(w: &Work, c: &Case, label: &str, rng: &mut Lcg) {
    let co = compare_count(w, c, label);
    if co.ret == 1 {
        let n = co.memory_bytes.unwrap();
        compare_mem(w, c, n, None, label);
        if rng.next().is_multiple_of(3) {
            compare_mem(w, c, n - 1, None, label);
            compare_mem(w, c, n + 17, None, label);
        }
        if rng.next().is_multiple_of(16) {
            compare_mem(w, c, 0, None, label);
            compare_mem(w, c, 7, None, label);
        }
        // The idiomatic Rust form gives the same bytes.
        let (_, cdata) = w.run("mem", c, n as i64, Some("out.bin"), None, None);
        let mut im = c.image();
        let v = im.write_to_memory(c.convert != 0, &c.buf, c.stride, c.cmap.as_deref());
        assert_eq!(
            v.as_deref(),
            Some(&cdata[..n]),
            "{label}: write_to_memory Vec form differs"
        );
    } else {
        compare_mem(w, c, 64, None, label);
        let mut im = c.image();
        assert!(im
            .write_to_memory(c.convert != 0, &c.buf, c.stride, c.cmap.as_deref())
            .is_none());
        assert_eq!(
            im.message_bytes(),
            co.msg.as_bytes(),
            "{label}: Vec form message"
        );
    }
}

// --------------------------------------------------------------------------------------------------------------
// Synthetic matrix
// --------------------------------------------------------------------------------------------------------------

const DIMS: [(u32, u32); 4] = [(1, 1), (3, 2), (5, 7), (17, 3)];
const ENTRIES: [u32; 10] = [1, 2, 3, 4, 5, 16, 17, 100, 256, 300];

fn stride_for(kind: u32, w: u32, fmt: u32) -> i32 {
    let ch = if fmt & 8 != 0 { 1 } else { channels(fmt) } as i32;
    let m = w as i32 * ch;
    match kind % 7 {
        0 => 0,
        1 => m,
        2 => m + 3,
        3 => -m,
        4 => -(m + 3),
        5 => m + 100,
        _ => {
            if m > 1 {
                m - 1
            } else {
                -(m + 1)
            }
        }
    }
}

fn synthetic(name: &str, formats: std::ops::Range<u32>, scenarios: u32) {
    let w = Work::new(name);
    let mut rng = Lcg(0x5eed_0000 + formats.start as u64);
    for fmt in formats {
        for conv in 0..2 {
            for s in 0..scenarios {
                let (width, height) = DIMS[(s as usize + fmt as usize) % DIMS.len()];
                let flags = (s + fmt) % 4;
                let entries = if fmt & 8 != 0 {
                    ENTRIES[(s as usize * 3 + fmt as usize) % ENTRIES.len()]
                } else {
                    0
                };
                let stride = stride_for(s * 5 + fmt / 3, width, fmt);
                let mode = s % 3;
                let buf = make_buffer(fmt, width, height, stride, entries, mode, &mut rng);
                let cmap = if fmt & 8 != 0 {
                    Some(make_cmap(fmt, entries, (s + 1) % 3, &mut rng))
                } else {
                    None
                };
                let c = Case {
                    format: fmt,
                    flags,
                    entries,
                    width,
                    height,
                    convert: conv,
                    stride,
                    buf,
                    cmap,
                };
                compare_case(&w, &c, name, &mut rng);
            }
        }
    }
}

// The formats are bits 0..6 of the format word; 0x40 (ASSOCIATED_ALPHA) is not handled by the writer ("unsupported
// transformation").  Split into several tests so that they run in parallel.
#[test]
fn matrix_formats_00_0f() {
    synthetic("m00", 0x00..0x10, 14);
}
#[test]
fn matrix_formats_10_1f() {
    synthetic("m10", 0x10..0x20, 14);
}
#[test]
fn matrix_formats_20_2f() {
    synthetic("m20", 0x20..0x30, 14);
}
#[test]
fn matrix_formats_30_3f() {
    synthetic("m30", 0x30..0x40, 14);
}
#[test]
fn matrix_formats_40_7f() {
    synthetic("m40", 0x40..0x80, 6);
}

/// Every format x every stride kind x both conversions on one small image, no sampling.
#[test]
fn full_cross_small() {
    let w = Work::new("cross");
    let mut rng = Lcg(42);
    for fmt in 0..0x40u32 {
        for conv in 0..2 {
            for kind in 0..7 {
                let (width, height) = (4, 3);
                let entries = if fmt & 8 != 0 { 5 } else { 0 };
                let stride = stride_for(kind, width, fmt);
                let buf = make_buffer(fmt, width, height, stride, entries, kind % 3, &mut rng);
                let cmap = if fmt & 8 != 0 {
                    Some(make_cmap(fmt, entries, 1, &mut rng))
                } else {
                    None
                };
                let c = Case {
                    format: fmt,
                    flags: 0,
                    entries,
                    width,
                    height,
                    convert: conv,
                    stride,
                    buf,
                    cmap,
                };
                let co = compare_count(&w, &c, "cross");
                if co.ret == 1 {
                    compare_mem(&w, &c, co.memory_bytes.unwrap(), None, "cross");
                }
            }
        }
    }
}

/// All colour-map sizes 0..=300 for a handful of formats (bit-depth selection, clamping at 256, PLTE/tRNS content).
#[test]
fn colormap_entry_counts() {
    let w = Work::new("cmapn");
    let mut rng = Lcg(7);
    for fmt in [
        0x8u32, 0xa, 0xb, 0x1a, 0x2b, 0x3b, 0x0c, 0x0d, 0x0e, 0x0f, 0x1e, 0x2f, 0x3f, 0x09, 0x29,
    ] {
        for entries in (0..=20u32).chain([31, 32, 33, 64, 128, 255, 256, 257, 300, 1000]) {
            for flags in [0u32, 1, 2] {
                let (width, height) = (9, 4);
                let buf = make_buffer(fmt, width, height, 0, entries, 1, &mut rng);
                let cmap = Some(make_cmap(fmt, entries, 1, &mut rng));
                let c = Case {
                    format: fmt,
                    flags,
                    entries,
                    width,
                    height,
                    convert: (entries % 2) as i32,
                    stride: 0,
                    buf,
                    cmap,
                };
                let co = compare_count(&w, &c, "cmapn");
                if co.ret == 1 {
                    compare_mem(&w, &c, co.memory_bytes.unwrap(), None, "cmapn");
                }
            }
        }
    }
}

/// Larger images (several IDAT-sized outputs, all row filters exercised by the encoder).
#[test]
fn larger_images() {
    let w = Work::new("large");
    let mut rng = Lcg(99);
    for fmt in [
        0x0u32, 0x1, 0x2, 0x3, 0x4, 0x5, 0x6, 0x7, 0x13, 0x23, 0x33, 0xa, 0x1b,
    ] {
        for conv in 0..2 {
            let (width, height) = (211u32, 97u32);
            let entries = if fmt & 8 != 0 { 200 } else { 0 };
            let stride = if conv == 0 {
                0
            } else {
                -(width as i32
                    * if fmt & 8 != 0 {
                        1
                    } else {
                        channels(fmt) as i32
                    }
                    + 5)
            };
            let buf = make_buffer(fmt, width, height, stride, entries, 2, &mut rng);
            let cmap = if fmt & 8 != 0 {
                Some(make_cmap(fmt, entries, 2, &mut rng))
            } else {
                None
            };
            let c = Case {
                format: fmt,
                flags: 0,
                entries,
                width,
                height,
                convert: conv,
                stride,
                buf,
                cmap,
            };
            let co = compare_count(&w, &c, "large");
            assert_eq!(co.ret, 1, "large image failed: {:?}", co);
            compare_mem(&w, &c, co.memory_bytes.unwrap(), None, "large");
            compare_mem(&w, &c, co.memory_bytes.unwrap() / 2, None, "large-half");
        }
    }
}

/// A pre-existing warning (or error) flag in `png_image` is kept / overwritten exactly like C.
#[test]
fn preset_warning_state() {
    let w = Work::new("preset");
    let mut rng = Lcg(5);
    for preset in [1u32, 2, 3] {
        for fmt in [0x2u32, 0x6, 0xb, 0x3] {
            for entries_bad in [false, true] {
                let entries = if fmt & 8 != 0 { 5 } else { 0 };
                let (width, height) = (6, 3);
                let buf = make_buffer(fmt, width, height, 0, entries, 1, &mut rng);
                let cmap = if fmt & 8 != 0 {
                    Some(make_cmap(fmt, entries, 1, &mut rng))
                } else {
                    None
                };
                let c = Case {
                    format: fmt,
                    flags: 0,
                    entries,
                    width,
                    height,
                    convert: 0,
                    stride: if entries_bad { 1 } else { 0 },
                    buf,
                    cmap,
                };
                let (co, _) = w.run("mem_nullmem", &c, 0, None, None, Some(preset));
                let mut im = c.image();
                im.warning_or_error = preset;
                im.set_message(b"preset message");
                let mut mb = 0usize;
                let ret = im.write_to_memory_c(
                    None,
                    Some(&mut mb),
                    0,
                    Some(&c.buf),
                    c.stride,
                    c.cmap.as_deref(),
                );
                assert_eq!(
                    outcome_of(&im, ret, Some(mb)),
                    co,
                    "preset {preset} fmt {fmt:#x}"
                );
                compare_mem(&w, &c, 1 << 14, Some(preset), "preset");
            }
        }
    }
}

// --------------------------------------------------------------------------------------------------------------
// Invalid parameters and C return values
// --------------------------------------------------------------------------------------------------------------

#[test]
fn invalid_parameters() {
    let w = Work::new("invalid");
    let rng = Lcg(1);
    let base = |fmt: u32| {
        let buf = make_buffer(fmt, 4, 4, 0, 0, 0, &mut rng.clone());
        Case {
            format: fmt,
            flags: 0,
            entries: 0,
            width: 4,
            height: 4,
            convert: 0,
            stride: 0,
            buf,
            cmap: None,
        }
    };
    let c = base(0x3);

    // wrong versions
    for version in [0u32, 2, 0xffff_ffff] {
        let (co, _) = w.run("mem_nullmem", &c, 0, None, Some(version), None);
        let mut im = c.image();
        im.version = version;
        // The C harness (`mem_nullmem`) presets memory_bytes to 12345; use the same value so both sides are comparable.
        let mut mb = 12345usize;
        let ret = im.write_to_memory_c(None, Some(&mut mb), 0, Some(&c.buf), 0, None);
        assert_eq!(
            outcome_of(&im, ret, Some(mb)),
            co,
            "version {version} (count)"
        );
        assert_eq!(
            co.msg,
            "png_image_write_to_memory: incorrect PNG_IMAGE_VERSION"
        );
        assert_eq!(mb, 12345, "memory_bytes untouched on version error");

        let (co, _) = w.run("stdio", &c, 0, Some("o.png"), Some(version), None);
        let mut im = c.image();
        im.version = version;
        let mut sink: Vec<u8> = Vec::new();
        let ret = im.write_to_stdio_c(Some(&mut sink), 0, Some(&c.buf), 0, None);
        assert_eq!(
            outcome_of(&im, ret, None),
            Outcome {
                memory_bytes: None,
                ..co
            },
            "version {version} (stdio)"
        );
        assert!(sink.is_empty());

        let (co, _) = w.run("file", &c, 0, Some("o2.png"), Some(version), None);
        let mut im = c.image();
        im.version = version;
        let ret = im.write_to_file_c(Some(&w.dir.join("o2r.png")), 0, Some(&c.buf), 0, None);
        assert_eq!(
            outcome_of(&im, ret, None),
            Outcome {
                memory_bytes: None,
                ..co
            },
            "version {version} (file)"
        );
        assert!(!w.dir.join("o2r.png").exists());
    }

    // NULL buffer / memory_bytes
    {
        let (out, _) = {
            let o = Command::new(&w.exe)
                .args(["mem_nullargs", "3", "0", "0", "4", "4", "0", "0", "0"])
                .args(["-", "-", "-"])
                .output()
                .unwrap();
            (String::from_utf8_lossy(&o.stdout).to_string(), ())
        };
        let lines: Vec<Outcome> = out.lines().map(parse_line).collect();
        assert_eq!(lines.len(), 2, "{out}");
        // memory_bytes == NULL
        let mut im = c.image();
        let ret = im.write_to_memory_c(None, None, 0, Some(&c.buf), 0, None);
        assert_eq!(
            outcome_of(&im, ret, None),
            Outcome {
                memory_bytes: None,
                ..lines[0].clone()
            }
        );
        assert_eq!(lines[0].msg, "png_image_write_to_memory: invalid argument");
        // buffer == NULL
        let mut im = Image::new();
        im.width = 1;
        im.height = 1;
        let mut mb = 7usize;
        let ret = im.write_to_memory_c(None, Some(&mut mb), 0, None, 0, None);
        assert_eq!(outcome_of(&im, ret, Some(mb)), lines[1]);
        assert_eq!(mb, 7);
    }
    // NULL file / file name
    {
        let (co, _) = w.run("stdio_nullfile", &c, 0, None, None, None);
        let mut im = c.image();
        let ret = im.write_to_stdio_c(None, 0, Some(&c.buf), 0, None);
        assert_eq!(
            outcome_of(&im, ret, None),
            Outcome {
                memory_bytes: None,
                ..co.clone()
            }
        );
        assert_eq!(co.msg, "png_image_write_to_stdio: invalid argument");
        let (co, _) = w.run("file_nullname", &c, 0, None, None, None);
        let mut im = c.image();
        let ret = im.write_to_file_c(None, 0, Some(&c.buf), 0, None);
        assert_eq!(
            outcome_of(&im, ret, None),
            Outcome {
                memory_bytes: None,
                ..co.clone()
            }
        );
        assert_eq!(co.msg, "png_image_write_to_file: invalid argument");
        let (co, _) = w.run("file_baddir", &c, 0, None, None, None);
        let mut im = c.image();
        let ret = im.write_to_file_c(
            Some(Path::new("/nonexistent-dir/x.png")),
            0,
            Some(&c.buf),
            0,
            None,
        );
        assert_eq!(
            outcome_of(&im, ret, None),
            Outcome {
                memory_bytes: None,
                ..co.clone()
            }
        );
        assert_eq!(co.msg, "No such file or directory");
    }
}

/// Image/stride/colour-map parameter errors, one by one.
#[test]
fn parameter_errors() {
    let w = Work::new("params");
    let mut rng = Lcg(3);
    let mk = |fmt: u32,
              width: u32,
              height: u32,
              stride: i32,
              entries: u32,
              with_cmap: bool,
              flags: u32,
              rng: &mut Lcg| {
        let buf = make_buffer(
            fmt,
            width.min(64),
            height.min(64),
            if stride.unsigned_abs() > 1000 {
                0
            } else {
                stride
            },
            entries,
            0,
            rng,
        );
        let cmap = if with_cmap {
            Some(make_cmap(fmt, entries, 0, rng))
        } else {
            None
        };
        Case {
            format: fmt,
            flags,
            entries,
            width,
            height,
            convert: 0,
            stride,
            buf,
            cmap,
        }
    };
    let cases = vec![
        // zero dimensions (IHDR errors and warnings)
        mk(3, 0, 4, 0, 0, false, 0, &mut rng),
        mk(3, 4, 0, 0, 0, false, 0, &mut rng),
        mk(3, 0, 0, 0, 0, false, 0, &mut rng),
        // oversized width: "image row stride too large"
        mk(3, 0x2000_0000, 1, 0, 0, false, 0, &mut rng),
        mk(0x3, 0x7fff_ffff, 1, 0, 0, false, 0, &mut rng),
        mk(0x0, 0x7fff_ffff, 1, 0, 0, false, 0, &mut rng),
        mk(0x0, 0x8000_0000, 1, 0, 0, false, 0, &mut rng),
        // memory image too large
        mk(0x0, 0x7fff_ffff, 3, 0, 0, false, 0, &mut rng),
        // stride too small
        mk(3, 4, 2, 11, 0, false, 0, &mut rng),
        mk(3, 4, 2, -11, 0, false, 0, &mut rng),
        mk(0x8, 4, 2, 3, 2, true, 0, &mut rng),
        // colour-map missing / empty
        mk(0x8, 4, 2, 0, 0, false, 0, &mut rng),
        mk(0x8, 4, 2, 0, 2, false, 0, &mut rng),
        mk(0x8, 4, 2, 0, 0, true, 0, &mut rng),
        mk(0xc, 4, 2, 0, 0, true, 0, &mut rng),
        // unsupported transformation (associated alpha)
        mk(0x43, 4, 2, 0, 0, false, 0, &mut rng),
        mk(0x4b, 4, 2, 0, 3, true, 0, &mut rng),
        mk(0xc3, 4, 2, 0, 0, false, 0, &mut rng),
        // undefined high flags
        mk(0x83, 4, 2, 0, 0, false, 0, &mut rng),
        // flags
        mk(3, 4, 2, 0, 0, false, 0xff, &mut rng),
    ];
    for (i, c) in cases.iter().enumerate() {
        let co = compare_count(&w, c, &format!("param{i}"));
        let _ = co;
        compare_mem(&w, c, 64, None, &format!("param{i}"));
    }
}

/// Memory-size semantics: exact fit, one short, zero, pre-set `memory_bytes` with a NULL memory, success-only updates.
#[test]
fn memory_semantics() {
    let w = Work::new("memsem");
    let mut rng = Lcg(11);
    let fmt = 0x3u32;
    let buf = make_buffer(fmt, 8, 8, 0, 0, 0, &mut rng);
    let c = Case {
        format: fmt,
        flags: 0,
        entries: 0,
        width: 8,
        height: 8,
        convert: 0,
        stride: 0,
        buf,
        cmap: None,
    };
    let co = compare_count(&w, &c, "memsem");
    let n = co.memory_bytes.unwrap();
    for size in [0, 1, 7, 8, 33, 34, 40, n / 2, n - 1, n, n + 1, n + 100] {
        let o = compare_mem(&w, &c, size, None, "memsem");
        assert_eq!(
            o.ret,
            (size >= n) as i32,
            "ret for size {size} (png is {n})"
        );
        assert_eq!(o.memory_bytes, Some(n));
    }
    // NULL memory but a non-zero memory_bytes on entry: reset to 0 first, then counted.
    for pre in [0usize, 1, 12345, usize::MAX] {
        let mut im = c.image();
        let mut mb = pre;
        let ret = im.write_to_memory_c(None, Some(&mut mb), 0, Some(&c.buf), 0, None);
        assert_eq!((ret, mb), (1, n));
    }
    // a failing write leaves memory_bytes alone when memory is given and it is non-zero ...
    let bad = Case {
        stride: 1,
        ..c.clone()
    };
    let mut mem = vec![0xA5u8; 50];
    let mut im = bad.image();
    let mut mb = 50usize;
    let ret = im.write_to_memory_c(Some(&mut mem), Some(&mut mb), 0, Some(&bad.buf), 1, None);
    assert_eq!((ret, mb), (0, 50));
    assert!(mem.iter().all(|&b| b == 0xA5));
    // ... and zeroes it when memory is NULL.
    let mut im = bad.image();
    let mut mb = 50usize;
    let ret = im.write_to_memory_c(None, Some(&mut mb), 0, Some(&bad.buf), 1, None);
    assert_eq!((ret, mb), (0, 0));
}

// --------------------------------------------------------------------------------------------------------------
// stdio / file
// --------------------------------------------------------------------------------------------------------------

#[test]
fn stdio_and_file() {
    let w = Work::new("stdio");
    let mut rng = Lcg(21);
    for fmt in [0u32, 1, 3, 7, 0x13, 0x2b, 0x0a, 0x0c] {
        for conv in 0..2 {
            let entries = if fmt & 8 != 0 { 9 } else { 0 };
            let stride = stride_for(fmt + conv as u32, 6, fmt);
            let buf = make_buffer(fmt, 6, 5, stride, entries, 1, &mut rng);
            let cmap = if fmt & 8 != 0 {
                Some(make_cmap(fmt, entries, 1, &mut rng))
            } else {
                None
            };
            let c = Case {
                format: fmt,
                flags: 0,
                entries,
                width: 6,
                height: 5,
                convert: conv,
                stride,
                buf,
                cmap,
            };

            // stdio
            let (co, cdata) = w.run("stdio", &c, 0, Some("c.png"), None, None);
            let mut im = c.image();
            let mut sink: Vec<u8> = Vec::new();
            let ret = im.write_to_stdio_c(
                Some(&mut sink),
                conv,
                Some(&c.buf),
                stride,
                c.cmap.as_deref(),
            );
            assert_eq!(
                outcome_of(&im, ret, None),
                Outcome {
                    memory_bytes: None,
                    ..co.clone()
                },
                "stdio fmt {fmt:#x}"
            );
            if co.ret == 1 {
                assert_eq!(sink, cdata, "stdio bytes fmt {fmt:#x}");
                let mut im = c.image();
                let mut sink2: Vec<u8> = Vec::new();
                assert!(im.write_to_stdio(
                    &mut sink2,
                    conv != 0,
                    &c.buf,
                    stride,
                    c.cmap.as_deref()
                ));
                assert_eq!(sink2, cdata);
            }

            // file
            let (co, cdata) = w.run("file", &c, 0, Some("cf.png"), None, None);
            let path = w.dir.join("rf.png");
            let _ = std::fs::remove_file(&path);
            let mut im = c.image();
            let ret =
                im.write_to_file_c(Some(&path), conv, Some(&c.buf), stride, c.cmap.as_deref());
            assert_eq!(
                outcome_of(&im, ret, None),
                Outcome {
                    memory_bytes: None,
                    ..co.clone()
                },
                "file fmt {fmt:#x}"
            );
            if co.ret == 1 {
                assert_eq!(
                    std::fs::read(&path).unwrap(),
                    cdata,
                    "file bytes fmt {fmt:#x}"
                );
                let mut im = c.image();
                let p2 = w.dir.join("rf2.png");
                assert!(im.write_to_file(&p2, conv != 0, &c.buf, stride, c.cmap.as_deref()));
                assert_eq!(std::fs::read(&p2).unwrap(), cdata);
            } else {
                assert!(!path.exists(), "failed write must remove the file");
            }
        }
    }
}

struct FailingWriter {
    ok_bytes: usize,
}
impl std::io::Write for FailingWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.ok_bytes >= b.len() {
            self.ok_bytes -= b.len();
            Ok(b.len())
        } else {
            Err(std::io::Error::other("boom"))
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn failing_writer_reports_write_error() {
    let c = {
        let mut rng = Lcg(2);
        let buf = make_buffer(3, 16, 16, 0, 0, 0, &mut rng);
        Case {
            format: 3,
            flags: 0,
            entries: 0,
            width: 16,
            height: 16,
            convert: 0,
            stride: 0,
            buf,
            cmap: None,
        }
    };
    for ok in [0usize, 8, 33, 50] {
        let mut im = c.image();
        let mut fw = FailingWriter { ok_bytes: ok };
        let ret = im.write_to_stdio_c(Some(&mut fw), 0, Some(&c.buf), 0, None);
        assert_eq!(ret, 0);
        assert_eq!(im.message_bytes(), b"Write Error");
        assert_eq!(im.warning_or_error & 3, 2);
        assert!(im.opaque.is_none());
    }
}

fn running_as_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .map(|s| {
            s.lines()
                .any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some("0"))
        })
        .unwrap_or(true)
}

#[test]
fn file_flush_error_is_reported() {
    if running_as_root() || !Path::new("/dev/full").exists() {
        return;
    }
    let c = {
        let mut rng = Lcg(2);
        let buf = make_buffer(3, 4, 4, 0, 0, 0, &mut rng);
        Case {
            format: 3,
            flags: 0,
            entries: 0,
            width: 4,
            height: 4,
            convert: 0,
            stride: 0,
            buf,
            cmap: None,
        }
    };
    let mut im = c.image();
    let ret = im.write_to_file_c(Some(Path::new("/dev/full")), 0, Some(&c.buf), 0, None);
    assert_eq!(ret, 0);
    assert_eq!(im.message_bytes(), b"No space left on device");
}

// --------------------------------------------------------------------------------------------------------------
// Images decoded from libpng's own test PNGs
// --------------------------------------------------------------------------------------------------------------

fn decode_dir(name: &str, dir: PathBuf, formats: &[Option<u32>]) {
    let w = Work::new(name);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "png").unwrap_or(false))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no PNGs in {}", dir.display());
    let mut cases = 0usize;
    let mut rng = Lcg(77);
    for f in files {
        for fmt in formats {
            let fs = fmt.map(|x| x.to_string()).unwrap_or("native".to_string());
            let raw = w.dir.join("dec.raw");
            let cm = w.dir.join("dec.cmap");
            let o = Command::new(&w.exe)
                .arg("decode")
                .arg(&f)
                .arg(&fs)
                .arg(&raw)
                .arg(&cm)
                .output()
                .unwrap();
            let line = String::from_utf8_lossy(&o.stdout).to_string();
            let t: Vec<&str> = line.split_whitespace().collect();
            if t.first() != Some(&"ok") {
                continue; // the C reader refuses it (corrupt test PNG): nothing to write
            }
            let width: u32 = t[1].parse().unwrap();
            let height: u32 = t[2].parse().unwrap();
            let format: u32 = t[3].parse().unwrap();
            let entries: u32 = t[4].parse().unwrap();
            let buf = std::fs::read(&raw).unwrap();
            let cmap = if format & 8 != 0 {
                Some(std::fs::read(&cm).unwrap())
            } else {
                None
            };
            for conv in 0..2 {
                for flags in [0u32, 1, 2] {
                    // alternate between the default stride and a padded / flipped one made from the decoded rows
                    let ch = if format & 8 != 0 { 1 } else { channels(format) };
                    let comp = if format & 8 == 0 && format & 4 != 0 {
                        2
                    } else {
                        1
                    };
                    let mut c = Case {
                        format,
                        flags,
                        entries,
                        width,
                        height,
                        convert: conv,
                        stride: 0,
                        buf: buf.clone(),
                        cmap: cmap.clone(),
                    };
                    if (conv as u32 + flags + rng.next()).is_multiple_of(3)
                        && width > 0
                        && height > 0
                    {
                        // repack with padding and negative stride
                        let m = width as usize * ch;
                        let pad = 3usize;
                        let s = m + pad;
                        let mut nb = vec![0x5au8; ((height as usize - 1) * s + m) * comp];
                        for y in 0..height as usize {
                            // negative stride: row 0 of the image is stored last
                            let dst = (height as usize - 1 - y) * s * comp;
                            nb[dst..dst + m * comp]
                                .copy_from_slice(&buf[y * m * comp..(y + 1) * m * comp]);
                        }
                        c.buf = nb;
                        c.stride = -(s as i32);
                    }
                    let co = compare_count(&w, &c, &format!("{}", f.display()));
                    if co.ret == 1 {
                        compare_mem(
                            &w,
                            &c,
                            co.memory_bytes.unwrap(),
                            None,
                            &format!("{}", f.display()),
                        );
                    }
                    cases += 1;
                }
            }
        }
    }
    assert!(cases > 20, "too few cases ({cases})");
}

const FORMATS: [Option<u32>; 11] = [
    None,
    Some(0x0),
    Some(0x1),
    Some(0x2),
    Some(0x3),
    Some(0x13),
    Some(0x23),
    Some(0x33),
    Some(0x4),
    Some(0x7),
    Some(0x6),
];

#[test]
fn testpngs_decoded_formats_a() {
    decode_dir(
        "tpa",
        oracle_dir().join("libpng/contrib/testpngs"),
        &FORMATS[..6],
    );
}
#[test]
fn testpngs_decoded_formats_b() {
    decode_dir(
        "tpb",
        oracle_dir().join("libpng/contrib/testpngs"),
        &FORMATS[6..],
    );
}
#[test]
fn pngsuite_decoded() {
    decode_dir(
        "suite",
        oracle_dir().join("libpng/contrib/pngsuite"),
        &[None, Some(0x3), Some(0x7), Some(0x23)],
    );
}
