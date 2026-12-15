//! Differential test of the chunk side of pngrutil.c: the Rust port and the C original (built from
//! `oracle/libpng` + `oracle/zlib` with gcc into `tests/c/rutil_dump.c`) read the same PNG files through the internal
//! chunk machinery (png_read_sig / png_read_chunk_header / png_handle_chunk / png_handle_unknown / png_crc_finish,
//! driven like png_read_info + png_read_end) and print every png_info / png_struct field the handlers can touch plus
//! every warning and error as text.  The two texts must be identical.
//!
//! The oracle lives in `$LIBPNG_RS_ORACLE` (default `$HOME/curiva/libpng-rs/oracle`).

use rs_libpng::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------------------------------------------
// oracle
// ---------------------------------------------------------------------------------------------------------------

fn oracle_root() -> PathBuf {
    match std::env::var_os("LIBPNG_RS_ORACLE") {
        Some(p) => PathBuf::from(p),
        None => {
            PathBuf::from(std::env::var_os("HOME").expect("HOME")).join("curiva/libpng-rs/oracle")
        }
    }
}

fn work_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("rutil-oracle");
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Build (once) the C dump program against the original sources; returns its path.
fn oracle_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let o = oracle_root();
        assert!(
            o.join("libpng/png.c").exists(),
            "oracle not found at {} (run cargo xtask fetch-oracle)",
            o.display()
        );
        let w = work_dir();
        let bin = w.join("rutil_dump");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/rutil_dump.c");
        let newer = |a: &Path, b: &Path| {
            std::fs::metadata(a).and_then(|m| m.modified()).ok()
                > std::fs::metadata(b).and_then(|m| m.modified()).ok()
        };
        if bin.exists() && newer(&bin, &src) {
            return bin;
        }
        let inc = w.join("inc");
        std::fs::create_dir_all(&inc).unwrap();
        std::fs::copy(
            o.join("libpng/scripts/pnglibconf.h.prebuilt"),
            inc.join("pnglibconf.h"),
        )
        .unwrap();
        let mut objs: Vec<PathBuf> = Vec::new();
        let mut children = Vec::new();
        let flags = |c: &mut Command| {
            c.args(["-O1", "-w", "-DPNG_ARM_NEON_OPT=0", "-DPNG_INTEL_SSE_OPT=0"]);
            c.arg(format!("-I{}", inc.display()));
            c.arg(format!("-I{}", o.join("libpng").display()));
            c.arg(format!("-I{}", o.join("zlib").display()));
        };
        let png_srcs = [
            "png", "pngerror", "pngget", "pngmem", "pngpread", "pngread", "pngrio", "pngrtran",
            "pngrutil", "pngset", "pngtrans", "pngwio", "pngwrite", "pngwtran", "pngwutil",
        ];
        let z_srcs = [
            "adler32", "crc32", "deflate", "inffast", "inflate", "inftrees", "trees", "zutil",
        ];
        let jobs: Vec<(PathBuf, PathBuf)> = png_srcs
            .iter()
            .map(|s| {
                (
                    o.join("libpng").join(format!("{s}.c")),
                    w.join(format!("{s}.o")),
                )
            })
            .chain(z_srcs.iter().map(|s| {
                (
                    o.join("zlib").join(format!("{s}.c")),
                    w.join(format!("z_{s}.o")),
                )
            }))
            .chain(std::iter::once((src.clone(), w.join("rutil_dump.o"))))
            .collect();
        for (c, obj) in jobs {
            let mut cmd = Command::new("gcc");
            flags(&mut cmd);
            cmd.arg("-c").arg(&c).arg("-o").arg(&obj);
            children.push(cmd.spawn().expect("gcc"));
            objs.push(obj);
        }
        for mut ch in children {
            assert!(ch.wait().unwrap().success(), "gcc failed");
        }
        let mut link = Command::new("gcc");
        link.arg("-o").arg(&bin).args(&objs).arg("-lm");
        assert!(link.status().unwrap().success(), "link failed");
        bin
    })
}

#[derive(Clone, Debug)]
struct Opts {
    strict: bool,
    keep: i32,
    cache: i64,
    malloc_max: i64,
    user: i32,
    flags: u32,
}

impl Opts {
    fn default() -> Opts {
        Opts {
            strict: false,
            keep: -1,
            cache: -1,
            malloc_max: -1,
            user: -100,
            flags: 0,
        }
    }
    fn args(&self) -> Vec<String> {
        let mut a = Vec::new();
        if self.strict {
            a.push("--strict".into());
        }
        if self.keep >= 0 {
            a.push(format!("--keep={}", self.keep));
        }
        if self.cache >= 0 {
            a.push(format!("--cache={}", self.cache));
        }
        if self.malloc_max >= 0 {
            a.push(format!("--malloc={}", self.malloc_max));
        }
        if self.user != -100 {
            a.push(format!("--user={}", self.user));
        }
        if self.flags != 0 {
            a.push(format!("--flags={:x}", self.flags));
        }
        a
    }
}

/// Run the C dump program over `files`; the result maps each path to its text.
fn c_dump(files: &[PathBuf], o: &Opts) -> HashMap<PathBuf, Vec<u8>> {
    let mut map = HashMap::new();
    for batch in files.chunks(400) {
        let out = Command::new(oracle_bin())
            .args(o.args())
            .args(batch)
            .output()
            .expect("run oracle");
        assert!(out.status.success(), "oracle crashed: {:?}", out.status);
        let mut cur: Option<PathBuf> = None;
        let mut text: Vec<u8> = Vec::new();
        for line in out.stdout.split_inclusive(|&b| b == b'\n') {
            if let Some(rest) = line.strip_prefix(b"=== ") {
                if let Some(p) = cur.take() {
                    map.insert(p, std::mem::take(&mut text));
                }
                let name = String::from_utf8_lossy(&rest[..rest.len() - 1]).to_string();
                cur = Some(PathBuf::from(name));
                text.extend_from_slice(line);
            } else {
                text.extend_from_slice(line);
            }
        }
        if let Some(p) = cur.take() {
            map.insert(p, text);
        }
    }
    map
}

// ---------------------------------------------------------------------------------------------------------------
// the Rust side
// ---------------------------------------------------------------------------------------------------------------

fn fnv(p: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &b in p {
        h ^= u64::from(b);
        h = h.wrapping_mul(1099511628211);
    }
    h
}

struct Out(Rc<RefCell<Vec<u8>>>);
impl Out {
    fn p(&self, s: impl AsRef<[u8]>) {
        self.0.borrow_mut().extend_from_slice(s.as_ref());
    }
}
macro_rules! outp {
    ($o:expr, $($a:tt)*) => { $o.p(format!($($a)*)) };
}

fn s(b: &[u8]) -> String {
    // like printf("%s") of a C string: one char per byte (Latin-1); `rust_dump` maps the chars back to raw bytes so a
    // byte >= 0x80 (e.g. a mutated pCAL purpose) is compared as the single byte C prints, not as its UTF-8 encoding
    b.iter().map(|&c| c as char).collect()
}

fn dump(out: &Out, png: &Png, info: &Info) {
    outp!(
        out,
        "png.mode={:x} chunks={:x} flags={:x} zowner={:x}\n",
        png.mode,
        png.chunks,
        png.flags,
        png.zowner
    );
    outp!(
        out,
        "png.size={},{} bit_depth={} color_type={} channels={} pixel_depth={} rowbytes={} interlaced={} \
         compression_type={} filter_type={}\n",
        png.width,
        png.height,
        png.bit_depth,
        png.color_type,
        png.channels,
        png.pixel_depth,
        png.rowbytes,
        png.interlaced,
        png.compression_type,
        png.filter_type
    );
    let tc = &png.trans_color;
    outp!(
        out,
        "png.num_palette={} num_trans={} trans_color={},{},{},{},{} chunk_gamma={} cache_max={}\n",
        png.num_palette,
        png.num_trans,
        tc.index,
        tc.red,
        tc.green,
        tc.blue,
        tc.gray,
        png.chunk_gamma,
        png.user_chunk_cache_max
    );
    let sb = &png.sig_bit;
    outp!(
        out,
        "png.sig_bit={},{},{},{},{}\n",
        sb.red,
        sb.green,
        sb.blue,
        sb.gray,
        sb.alpha
    );
    let c = &png.chromaticities;
    outp!(
        out,
        "png.chromaticities={},{},{},{},{},{},{},{}\n",
        c.redx,
        c.redy,
        c.greenx,
        c.greeny,
        c.bluex,
        c.bluey,
        c.whitex,
        c.whitey
    );
    if !png.palette.is_empty() {
        out.p("png.palette:");
        for i in 0..png.num_palette as usize {
            let p = png.palette.get(i).copied().unwrap_or_default();
            outp!(out, " {:02x}{:02x}{:02x}", p.red, p.green, p.blue);
        }
        out.p("\n");
    }
    if !png.trans_alpha.is_empty() && png.color_type == 3 {
        outp!(
            out,
            "png.trans_alpha hash={:x}\n",
            fnv(&png.trans_alpha[..png.num_trans as usize])
        );
    }
    outp!(
        out,
        "info.valid={:x} size={},{} bit_depth={} color_type={} compression_type={} filter_type={} interlace_type={} \
         channels={} pixel_depth={}\n",
        info.valid,
        info.width,
        info.height,
        info.bit_depth,
        info.color_type,
        info.compression_type,
        info.filter_type,
        info.interlace_type,
        info.channels,
        info.pixel_depth
    );
    let g = &info.signature;
    outp!(
        out,
        "info.signature={:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}\n",
        g[0],
        g[1],
        g[2],
        g[3],
        g[4],
        g[5],
        g[6],
        g[7]
    );
    outp!(
        out,
        "info.rowbytes={} num_palette={} num_trans={}\n",
        info.rowbytes,
        info.num_palette,
        info.num_trans
    );
    if !info.palette.is_empty() {
        out.p("info.palette:");
        for i in 0..info.num_palette as usize {
            let p = info.palette.get(i).copied().unwrap_or_default();
            outp!(out, " {:02x}{:02x}{:02x}", p.red, p.green, p.blue);
        }
        out.p("\n");
    }
    if !info.trans_alpha.is_empty() && info.color_type == 3 {
        outp!(
            out,
            "info.trans_alpha hash={:x}\n",
            fnv(&info.trans_alpha[..info.num_trans as usize])
        );
    }
    let t = &info.trans_color;
    outp!(
        out,
        "info.trans_color={},{},{},{},{}\n",
        t.index,
        t.red,
        t.green,
        t.blue,
        t.gray
    );
    let b = &info.background;
    outp!(
        out,
        "info.background={},{},{},{},{}\n",
        b.index,
        b.red,
        b.green,
        b.blue,
        b.gray
    );
    let sb = &info.sig_bit;
    outp!(
        out,
        "info.sig_bit={},{},{},{},{}\n",
        sb.red,
        sb.green,
        sb.blue,
        sb.gray,
        sb.alpha
    );
    outp!(
        out,
        "info.gamma={} rendering_intent={}\n",
        info.gamma,
        info.rendering_intent
    );
    let c = &info.chrm;
    outp!(
        out,
        "info.chrm={},{},{},{},{},{},{},{}\n",
        c.redx,
        c.redy,
        c.greenx,
        c.greeny,
        c.bluex,
        c.bluey,
        c.whitex,
        c.whitey
    );
    outp!(
        out,
        "info.cicp={},{},{},{} cLLI={},{}\n",
        info.cicp_colour_primaries,
        info.cicp_transfer_function,
        info.cicp_matrix_coefficients,
        info.cicp_video_full_range_flag,
        info.max_cll,
        info.max_fall
    );
    outp!(
        out,
        "info.mDCV={},{},{},{},{},{},{},{} max={} min={}\n",
        info.mastering_red_x,
        info.mastering_red_y,
        info.mastering_green_x,
        info.mastering_green_y,
        info.mastering_blue_x,
        info.mastering_blue_y,
        info.mastering_white_x,
        info.mastering_white_y,
        info.mastering_max_dl,
        info.mastering_min_dl
    );
    if info.valid & PNG_INFO_iCCP != 0 {
        let h = if info.iccp_profile.is_empty() {
            0
        } else {
            fnv(&info.iccp_profile[..info.iccp_proflen as usize])
        };
        outp!(
            out,
            "info.iccp name={} proflen={} hash={:x}\n",
            s(&info.iccp_name),
            info.iccp_proflen,
            h
        );
    }
    let m = &info.mod_time;
    outp!(
        out,
        "info.time={}-{}-{} {}:{}:{}\n",
        m.year,
        m.month,
        m.day,
        m.hour,
        m.minute,
        m.second
    );
    outp!(
        out,
        "info.offs={},{} unit={} phys={},{} unit={}\n",
        info.x_offset,
        info.y_offset,
        info.offset_unit_type,
        info.x_pixels_per_unit,
        info.y_pixels_per_unit,
        info.phys_unit_type
    );
    if info.valid & PNG_INFO_eXIf != 0 {
        outp!(
            out,
            "info.exif num={} hash={:x}\n",
            info.num_exif,
            fnv(&info.exif[..info.num_exif as usize])
        );
    }
    if info.valid & PNG_INFO_hIST != 0 {
        out.p("info.hist:");
        for i in 0..info.num_palette as usize {
            outp!(out, " {}", info.hist.get(i).copied().unwrap_or(0));
        }
        out.p("\n");
    }
    if info.valid & PNG_INFO_pCAL != 0 {
        outp!(
            out,
            "info.pcal purpose={} x0={} x1={} type={} nparams={} units={}",
            s(&info.pcal_purpose),
            info.pcal_x0,
            info.pcal_x1,
            info.pcal_type,
            info.pcal_nparams,
            s(&info.pcal_units)
        );
        for i in 0..info.pcal_nparams as usize {
            outp!(
                out,
                " p{}={}",
                i,
                info.pcal_params
                    .get(i)
                    .map(|p| s(p))
                    .unwrap_or_else(|| "(null)".into())
            );
        }
        out.p("\n");
    }
    if info.valid & PNG_INFO_sCAL != 0 {
        outp!(
            out,
            "info.scal unit={} width={} height={}\n",
            info.scal_unit,
            s(&info.scal_s_width),
            s(&info.scal_s_height)
        );
    }
    for (i, t) in info.text.iter().enumerate() {
        let lang = t
            .lang
            .as_ref()
            .map(|l| s(l))
            .unwrap_or_else(|| "(null)".into());
        let lang_key = t
            .lang_key
            .as_ref()
            .map(|l| s(l))
            .unwrap_or_else(|| "(null)".into());
        let n = if t.compression > 0 {
            t.itxt_length
        } else {
            t.text_length
        };
        let h = match &t.text {
            Some(x) => fnv(&x[..n.min(x.len())]),
            None => 0,
        };
        outp!(
            out,
            "info.text[{}] compression={} key={} lang={} lang_key={} text_length={} itxt_length={} hash={:x}\n",
            i,
            t.compression,
            s(&t.key),
            lang,
            lang_key,
            t.text_length,
            t.itxt_length,
            h
        );
    }
    for (i, p) in info.splt_palettes.iter().enumerate() {
        outp!(
            out,
            "info.splt[{}] name={} depth={} n={}",
            i,
            s(&p.name),
            p.depth,
            p.entries.len()
        );
        for e in &p.entries {
            outp!(
                out,
                " {},{},{},{},{}",
                e.red,
                e.green,
                e.blue,
                e.alpha,
                e.frequency
            );
        }
        out.p("\n");
    }
    for (i, u) in info.unknown_chunks.iter().enumerate() {
        let n = u.name.iter().position(|&c| c == 0).unwrap_or(5);
        outp!(
            out,
            "info.unknown[{}] name={} location={} size={} hash={:x}\n",
            i,
            s(&u.name[..n]),
            u.location,
            u.data.len(),
            if u.data.is_empty() { 0 } else { fnv(&u.data) }
        );
    }
    outp!(
        out,
        "png.unknown_default={} read_buffer={}\n",
        png.unknown_default,
        if png.read_buffer.is_some() {
            "yes"
        } else {
            "no"
        }
    );
}

fn drive(png: &mut Png, info: &mut Info) -> Result<()> {
    png.read_sig(info)?;
    let mut seen_idat = false;
    loop {
        let (length, chunk_name) = png.read_chunk_header()?;
        if chunk_name == CHUNK_IDAT {
            if !seen_idat {
                if png.mode & PNG_HAVE_IHDR == 0 {
                    return Err(png.chunk_error("Missing IHDR before IDAT"));
                } else if png.color_type == PNG_COLOR_TYPE_PALETTE && png.mode & PNG_HAVE_PLTE == 0
                {
                    return Err(png.chunk_error("Missing PLTE before IDAT"));
                } else if png.mode & PNG_AFTER_IDAT != 0 {
                    png.chunk_benign_error("Too many IDATs found")?;
                }
                png.mode |= PNG_HAVE_IDAT;
                seen_idat = true;
            } else if png.mode & PNG_HAVE_CHUNK_AFTER_IDAT != 0 {
                png.benign_error("..Too many IDATs found")?;
            }
            png.crc_finish(length)?;
            continue;
        }
        if seen_idat {
            png.mode |= PNG_HAVE_CHUNK_AFTER_IDAT | PNG_AFTER_IDAT;
        }
        if chunk_name == CHUNK_IHDR || chunk_name == CHUNK_IEND {
            png.handle_chunk(info, length)?;
        } else {
            let keep = png.chunk_unknown_handling(chunk_name);
            if keep != 0 {
                png.handle_unknown(info, length, keep)?;
                if chunk_name == CHUNK_PLTE {
                    png.mode |= PNG_HAVE_PLTE;
                }
            } else {
                png.handle_chunk(info, length)?;
            }
        }
        if png.mode & PNG_HAVE_IEND != 0 {
            break;
        }
    }
    Ok(())
}

fn rust_dump(file: &Path, data: &[u8], o: &Opts) -> Vec<u8> {
    let out = Out(Rc::new(RefCell::new(Vec::new())));
    out.p(format!("=== {}\n", file.display()));
    let o1 = Out(out.0.clone());
    let o2 = Out(out.0.clone());
    let o3 = Out(out.0.clone());
    let err_fn: ErrorFn = Box::new(move |_p, m| {
        o1.p(format!("ERROR: {}\n", s(m)));
        Some(1)
    });
    let warn_fn: WarnFn = Box::new(move |_p, m| {
        o2.p(format!("WARN: {}\n", s(m)));
        None
    });
    let mut png =
        Png::create_read_struct(png::PNG_LIBPNG_VER_STRING, 0, Some(err_fn), Some(warn_fn))
            .unwrap();
    let mut info = Info::new();
    let data = Rc::new(data.to_vec());
    let pos = Rc::new(RefCell::new(0usize));
    {
        let (data, pos) = (data.clone(), pos.clone());
        png.set_read_fn(
            0,
            Some(Box::new(move |p: &mut Png, buf: &mut [u8]| {
                let mut at = pos.borrow_mut();
                if *at + buf.len() > data.len() {
                    return Err(p.error("Read Error"));
                }
                buf.copy_from_slice(&data[*at..*at + buf.len()]);
                *at += buf.len();
                Ok(())
            })),
        );
    }
    if o.strict {
        png.set_benign_errors(0);
    }
    if o.keep >= 0 {
        png.set_keep_unknown_chunks(o.keep, None, 0).unwrap();
    }
    if o.cache >= 0 {
        png.set_chunk_cache_max(o.cache as u32);
    }
    if o.malloc_max >= 0 {
        png.set_chunk_malloc_max(o.malloc_max as usize);
    }
    let nuser = Rc::new(RefCell::new(0));
    if o.user != -100 {
        let ret = o.user;
        let nuser = nuser.clone();
        png.set_read_user_chunk_fn(
            0,
            Some(Box::new(move |_p, c| {
                let n = c.name.iter().position(|&x| x == 0).unwrap_or(5);
                o3.p(format!(
                    "USERCHUNK name={} size={} location={}\n",
                    s(&c.name[..n]),
                    c.data.len(),
                    c.location
                ));
                *nuser.borrow_mut() += 1;
                Ok(ret)
            })),
        );
    }
    png.flags |= o.flags;
    if drive(&mut png, &mut info).is_ok() {
        out.p("DONE\n");
    }
    if o.user != -100 {
        outp!(out, "user chunks seen: {}\n", nuser.borrow());
    }
    dump(&out, &png, &info);
    // every char written is either ASCII or a Latin-1 char produced by `s()` (paths and numbers are ASCII)
    let v = String::from_utf8(out.0.borrow().clone())
        .unwrap()
        .chars()
        .map(|c| c as u32 as u8)
        .collect();
    v
}

// ---------------------------------------------------------------------------------------------------------------
// inputs
// ---------------------------------------------------------------------------------------------------------------

fn png_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut ents: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    ents.sort();
    for p in ents {
        if p.is_dir() {
            png_files(&p, out);
        } else if p.extension().map(|e| e == "png").unwrap_or(false) {
            out.push(p);
        }
    }
}

fn corpus() -> Vec<PathBuf> {
    let o = oracle_root().join("libpng");
    let mut v = vec![o.join("pngtest.png")];
    png_files(&o.join("contrib/pngsuite"), &mut v);
    png_files(&o.join("contrib/testpngs"), &mut v);
    v
}

fn compare(files: &[PathBuf], o: &Opts, label: &str) {
    let c = c_dump(files, o);
    let mut bad = 0;
    let mut first = String::new();
    for f in files {
        let data = std::fs::read(f).unwrap();
        let r = rust_dump(f, &data, o);
        let cc = c
            .get(f)
            .unwrap_or_else(|| panic!("no C output for {}", f.display()));
        if &r != cc {
            bad += 1;
            if first.is_empty() {
                let (rs, cs) = (String::from_utf8_lossy(&r), String::from_utf8_lossy(cc));
                let diff: Vec<String> = rs
                    .lines()
                    .zip(cs.lines())
                    .filter(|(a, b)| a != b)
                    .take(6)
                    .map(|(a, b)| format!("  rust: {a}\n  c   : {b}"))
                    .collect();
                first = format!(
                    "{}\n{}\n(rust {} lines, c {} lines)",
                    f.display(),
                    diff.join("\n"),
                    rs.lines().count(),
                    cs.lines().count()
                );
            }
        }
    }
    assert!(
        bad == 0,
        "{label}: {bad}/{} files differ (opts {:?}); first:\n{first}",
        files.len(),
        o
    );
}

// ---------------------------------------------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------------------------------------------

fn option_sets() -> Vec<Opts> {
    let d = Opts::default;
    vec![
        d(),
        Opts {
            strict: true,
            ..d()
        },
        Opts { keep: 3, ..d() },
        Opts { keep: 2, ..d() },
        Opts { keep: 1, ..d() },
        Opts { user: 0, ..d() },
        Opts { user: 1, ..d() },
        Opts { user: -1, ..d() },
        Opts {
            user: 0,
            keep: 3,
            ..d()
        },
        Opts { cache: 3, ..d() },
        Opts {
            cache: 2,
            keep: 3,
            ..d()
        },
        Opts {
            malloc_max: 100,
            ..d()
        },
        Opts {
            malloc_max: 20,
            keep: 3,
            ..d()
        },
        Opts {
            flags: 0x300,
            ..d()
        },
        Opts {
            flags: 0x200,
            ..d()
        },
        Opts {
            flags: 0x100,
            ..d()
        },
        Opts {
            flags: 0x800,
            ..d()
        },
        Opts {
            flags: 0x400,
            ..d()
        },
        Opts {
            flags: 0xc00,
            strict: true,
            ..d()
        },
    ]
}

#[test]
fn corpus_matches_c() {
    let files = corpus();
    assert!(files.len() > 150, "corpus too small: {}", files.len());
    for o in option_sets() {
        compare(&files, &o, "corpus");
    }
}

// ---- chunk-level mutation ---------------------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

#[derive(Clone)]
struct Chunk {
    len: u32,
    name: [u8; 4],
    data: Vec<u8>,
    crc: u32,
}

fn crc_of(name: &[u8; 4], data: &[u8]) -> u32 {
    let c = rs_zlib::crc32(0, name);
    rs_zlib::crc32(c, data)
}

fn parse(data: &[u8]) -> Vec<Chunk> {
    let mut v = Vec::new();
    let mut p = 8;
    while p + 12 <= data.len() {
        let len = u32::from_be_bytes(data[p..p + 4].try_into().unwrap());
        let name: [u8; 4] = data[p + 4..p + 8].try_into().unwrap();
        let end = p + 8 + len as usize;
        if end + 4 > data.len() {
            break;
        }
        let crc = u32::from_be_bytes(data[end..end + 4].try_into().unwrap());
        v.push(Chunk {
            len,
            name,
            data: data[p + 8..end].to_vec(),
            crc,
        });
        p = end + 4;
    }
    v
}

fn build(chunks: &[Chunk]) -> Vec<u8> {
    let mut v = vec![137, 80, 78, 71, 13, 10, 26, 10];
    for c in chunks {
        v.extend_from_slice(&c.len.to_be_bytes());
        v.extend_from_slice(&c.name);
        v.extend_from_slice(&c.data);
        v.extend_from_slice(&c.crc.to_be_bytes());
    }
    v
}

fn fix(c: &mut Chunk) {
    c.len = c.data.len() as u32;
    c.crc = crc_of(&c.name, &c.data);
}

/// Shorten IDAT payloads so the mutation corpus stays small; the chunk side never decodes them anyway.
fn mutate(base: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut chunks = parse(base);
    if chunks.is_empty() {
        return base.to_vec();
    }
    for c in chunks.iter_mut() {
        if &c.name == b"IDAT" && c.data.len() > 64 {
            c.data.truncate(64);
            fix(c);
        }
    }
    let n = 1 + rng.below(3);
    for _ in 0..n {
        let i = rng.below(chunks.len());
        match rng.below(12) {
            0 | 1 => {
                if !chunks[i].data.is_empty() {
                    let k = rng.below(chunks[i].data.len());
                    chunks[i].data[k] = rng.next() as u8;
                    fix(&mut chunks[i]);
                }
            }
            2 => {
                if !chunks[i].data.is_empty() {
                    let k = rng.below(chunks[i].data.len());
                    chunks[i].data[k] ^= 1 << rng.below(8); // bad CRC
                }
            }
            3 => {
                let k = rng.below(chunks[i].data.len() + 1);
                chunks[i].data.truncate(k);
                fix(&mut chunks[i]);
            }
            4 => {
                let extra = rng.below(40);
                for _ in 0..extra {
                    let b = rng.next() as u8;
                    chunks[i].data.push(b);
                }
                fix(&mut chunks[i]);
            }
            5 => {
                let c = chunks[i].clone();
                chunks.insert(i, c);
            }
            6 => {
                if chunks.len() > 1 {
                    chunks.remove(i);
                }
            }
            7 => {
                let j = rng.below(chunks.len());
                chunks.swap(i, j);
            }
            8 => {
                let k = rng.below(4);
                chunks[i].name[k] ^= 0x20; // flip the case bit of one name letter
                chunks[i].crc = crc_of(&chunks[i].name, &chunks[i].data);
            }
            9 => {
                chunks[i].len =
                    rng.next() as u32 & if rng.below(2) == 0 { 0x7fff_ffff } else { 0xff };
            }
            10 => {
                // plausible new content: copy a payload from another chunk
                let j = rng.below(chunks.len());
                let d = chunks[j].data.clone();
                chunks[i].data = d;
                fix(&mut chunks[i]);
            }
            _ => {
                // zero a run of bytes
                let l = chunks[i].data.len();
                if l > 0 {
                    let a = rng.below(l);
                    let b = (a + 1 + rng.below(8)).min(l);
                    for k in a..b {
                        chunks[i].data[k] = 0;
                    }
                    fix(&mut chunks[i]);
                }
            }
        }
    }
    let mut out = build(&chunks);
    if rng.below(8) == 0 {
        let k = rng.below(out.len() + 1);
        out.truncate(k);
    }
    out
}

#[test]
fn mutated_corpus_matches_c() {
    let files = corpus();
    let dir = work_dir().join("mutants");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut mutants = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        let base = std::fs::read(f).unwrap();
        for k in 0..30 {
            let m = mutate(&base, &mut rng);
            let p = dir.join(format!("m{fi:03}_{k:02}.png"));
            std::fs::File::create(&p).unwrap().write_all(&m).unwrap();
            mutants.push(p);
        }
    }
    let d = Opts::default;
    let sets = [
        d(),
        Opts {
            strict: true,
            ..d()
        },
        Opts {
            keep: 3,
            user: 0,
            ..d()
        },
        Opts {
            keep: 2,
            cache: 4,
            malloc_max: 64,
            ..d()
        },
        Opts {
            user: -1,
            flags: 0x300,
            ..d()
        },
        Opts {
            keep: 1,
            flags: 0xc00,
            strict: true,
            ..d()
        },
    ];
    for o in sets {
        compare(&mutants, &o, "mutants");
    }
}
