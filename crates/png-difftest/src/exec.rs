//! Rust executor of the scripted cases of `png-oracle`: runs a [`ReadCase`] / [`WriteCase`] against `rs-libpng` and
//! produces a transcript byte-identical to the one the C driver (`png-oracle/csrc/drv*.inc`) produces for the
//! original libpng. Keep both in sync; format and op conventions: `docs/difftest.md`.

use png_oracle::ops::*;
use png_oracle::*;
use rs_libpng::*;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

pub type Log = Rc<RefCell<String>>;

#[derive(Default)]
pub struct Shared {
    pub passes: i32,
    pub handled: bool,
    pub ut_mode: i64,
    pub ut_xor: i64,
    pub uc_ret: i32,
    pub prog_rows_null: bool,
    pub info_cb_seen: bool,
    pub img: Vec<u8>,
    pub img_rb: usize,
    pub img_h: u32,
    pub row_rb: usize,
    pub row_w: u32,
    pub row_pdepth: u32,
    pub il: u8,
}
pub type Sh = Rc<RefCell<Shared>>;

pub fn fnv(b: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &x in b {
        h ^= u64::from(x);
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn esc(out: &mut String, s: &[u8]) {
    for &c in s {
        if (0x20..=0x7e).contains(&c) && c != b'\\' && c != b'"' {
            out.push(c as char);
        } else {
            let _ = write!(out, "\\x{:02x}", c);
        }
    }
}

fn hex(out: &mut String, s: &[u8]) {
    for &c in s {
        let _ = write!(out, "{:02x}", c);
    }
}

/// The part of `s` a C string function would see.
fn cstr(s: &[u8]) -> &[u8] {
    match s.iter().position(|&c| c == 0) {
        Some(p) => &s[..p],
        None => s,
    }
}

fn fb(d: f64) -> u64 {
    d.to_bits()
}

macro_rules! tp {
    ($log:expr, $($a:tt)*) => { { let _ = write!($log.borrow_mut(), $($a)*); } };
}

fn dump_str(log: &Log, p: Option<&[u8]>) {
    match p {
        None => tp!(log, "~"),
        Some(s) => {
            let mut o = String::new();
            esc(&mut o, s);
            tp!(log, "\"{}\"", o);
        }
    }
}

fn row_line(log: &Log, verbose: bool, tag: &str, idx: u64, row: &[u8]) {
    tp!(log, "R {} {} {:016x}", tag, idx, fnv(row));
    if verbose {
        let mut h = String::new();
        hex(&mut h, row);
        tp!(log, " {}", h);
    }
    tp!(log, "\n");
}

fn color16_of(op: &Op, o: usize) -> Color16 {
    Color16 {
        index: op.i[o] as u8,
        red: op.i[o + 1] as u16,
        green: op.i[o + 2] as u16,
        blue: op.i[o + 3] as u16,
        gray: op.i[o + 4] as u16,
    }
}

fn blob(op: &Op, k: usize) -> &[u8] {
    op.blobs.get(k).map_or(&[], |b| b.as_slice())
}

fn le16(p: &[u8]) -> u16 {
    u16::from(p[0]) | (u16::from(p[1]) << 8)
}
fn le32s(p: &[u8]) -> i32 {
    (u32::from(p[0]) | (u32::from(p[1]) << 8) | (u32::from(p[2]) << 16) | (u32::from(p[3]) << 24))
        as i32
}
fn lef64(p: &[u8]) -> f64 {
    let mut u = 0u64;
    for k in (0..8).rev() {
        u = (u << 8) | u64::from(p[k]);
    }
    f64::from_bits(u)
}

/// Applies one op (mirror of `apply_op` in drv_ops.inc).
pub fn apply_op(
    log: &Log,
    sh: &Sh,
    png: &mut Png,
    info: &mut Info,
    op: &Op,
    is_write: bool,
) -> Result<()> {
    let i = &op.i;
    let d = &op.d;
    match op.code {
        OP_EXPAND => png.set_expand()?,
        OP_PALETTE_TO_RGB => png.set_palette_to_rgb()?,
        OP_EXPAND_GRAY_1_2_4_TO_8 => png.set_expand_gray_1_2_4_to_8()?,
        OP_TRNS_TO_ALPHA => png.set_tRNS_to_alpha()?,
        OP_EXPAND_16 => png.set_expand_16()?,
        OP_GRAY_TO_RGB => png.set_gray_to_rgb()?,
        OP_STRIP_16 => png.set_strip_16()?,
        OP_SCALE_16 => png.set_scale_16()?,
        OP_STRIP_ALPHA => png.set_strip_alpha()?,
        OP_BACKGROUND | OP_BACKGROUND_FIXED => {
            let mut c = color16_of(op, 0);
            if i[7] != 0 {
                if let Some(fb) = png.get_bKGD(info) {
                    c = *fb;
                }
            }
            if op.code == OP_BACKGROUND {
                png.set_background(Some(&c), i[5] as i32, i[6] as i32, d[0])?;
            } else {
                png.set_background_fixed(Some(&c), i[5] as i32, i[6] as i32, i[8] as i32)?;
            }
        }
        OP_GAMMA => {
            let mut file = d[1];
            if i[0] != 0 {
                if let Some(g) = png.get_gAMA(info) {
                    file = g;
                }
            }
            png.set_gamma(d[0], file)?;
        }
        OP_GAMMA_FIXED => {
            let mut file = i[2] as i32;
            if i[0] != 0 {
                if let Some(g) = png.get_gAMA_fixed(info) {
                    file = g;
                }
            }
            png.set_gamma_fixed(i[1] as i32, file)?;
        }
        OP_ALPHA_MODE => png.set_alpha_mode(i[0] as i32, d[0])?,
        OP_ALPHA_MODE_FIXED => png.set_alpha_mode_fixed(i[0] as i32, i[1] as i32)?,
        OP_RGB_TO_GRAY => png.set_rgb_to_gray(i[0] as i32, d[0], d[1])?,
        OP_RGB_TO_GRAY_FIXED => png.set_rgb_to_gray_fixed(i[0] as i32, i[1] as i32, i[2] as i32)?,
        OP_QUANTIZE => {
            let pal = blob(op, 0);
            let hist = blob(op, 1);
            let mut p: Vec<Color>;
            if pal.len() >= 3 {
                p = pal
                    .chunks_exact(3)
                    .map(|c| Color {
                        red: c[0],
                        green: c[1],
                        blue: c[2],
                    })
                    .collect();
            } else if i[3] != 0 {
                match png.get_PLTE(info) {
                    Some((pl, np)) if np > 0 => p = pl[..np as usize].to_vec(),
                    _ => {
                        tp!(log, "OP quantize skipped (no PLTE)\n");
                        return Ok(());
                    }
                }
            } else {
                p = Vec::new();
            }
            let h: Option<Vec<u16>> = if i[2] != 0 && hist.len() >= 2 {
                Some(hist.chunks_exact(2).map(le16).collect())
            } else {
                None
            };
            let n = p.len() as i32;
            png.set_quantize(&mut p, n, i[0] as i32, h.as_deref(), i[1] as i32)?;
        }
        OP_SHIFT => {
            let mut c = Color8 {
                red: i[0] as u8,
                green: i[1] as u8,
                blue: i[2] as u8,
                gray: i[3] as u8,
                alpha: i[4] as u8,
            };
            if i[5] != 0 {
                match png.get_sBIT(info) {
                    Some(sb) => c = *sb,
                    None => {
                        tp!(log, "OP shift skipped (no sBIT)\n");
                        return Ok(());
                    }
                }
            }
            png.set_shift(Some(&c))?;
        }
        OP_SWAP => png.set_swap(),
        OP_INVERT_MONO => png.set_invert_mono(),
        OP_BGR => png.set_bgr(),
        OP_PACKING => png.set_packing(),
        OP_PACKSWAP => png.set_packswap(),
        OP_SWAP_ALPHA => png.set_swap_alpha(),
        OP_INVERT_ALPHA => png.set_invert_alpha(),
        OP_FILLER => png.set_filler(i[0] as u32, i[1] as i32)?,
        OP_ADD_ALPHA => png.set_add_alpha(i[0] as u32, i[1] as i32)?,
        OP_INTERLACE_HANDLING => {
            let p = png.set_interlace_handling();
            let mut s = sh.borrow_mut();
            s.passes = p;
            s.handled = true;
            drop(s);
            tp!(log, "OP passes={}\n", p);
        }
        OP_USER_TRANSFORM => {
            {
                let mut s = sh.borrow_mut();
                s.ut_mode = i[0];
                s.ut_xor = i[1];
            }
            let l = log.clone();
            let sh2 = sh.clone();
            let f: UserTransformFn =
                Box::new(move |p: &mut Png, ri: &mut RowInfo, row: &mut [u8]| {
                    tp!(
                        l,
                        "UT row={} pass={} w={} rb={} ct={} bd={} ch={} pd={}\n",
                        p.get_current_row_number(),
                        p.get_current_pass_number(),
                        ri.width,
                        ri.rowbytes,
                        ri.color_type,
                        ri.bit_depth,
                        ri.channels,
                        ri.pixel_depth
                    );
                    let (mode, x) = {
                        let s = sh2.borrow();
                        (s.ut_mode, s.ut_xor)
                    };
                    if mode == 1 {
                        for b in row.iter_mut().take(ri.rowbytes) {
                            *b ^= x as u8;
                        }
                    }
                    Ok(())
                });
            if is_write {
                png.set_write_user_transform_fn(Some(f));
            } else {
                png.set_read_user_transform_fn(Some(f));
            }
            png.set_user_transform_info(0, i[2] as i32, i[3] as i32)?;
        }
        OP_STATUS_FN => {
            let l = log.clone();
            let f: StatusFn = Box::new(move |_p: &mut Png, row: u32, pass: i32| {
                tp!(
                    l,
                    "{} {} {}\n",
                    if is_write { "WS" } else { "S" },
                    row,
                    pass
                );
                Ok(())
            });
            if is_write {
                png.set_write_status_fn(Some(f));
            } else {
                png.set_read_status_fn(Some(f));
            }
        }
        OP_CRC_ACTION => png.set_crc_action(i[0] as i32, i[1] as i32),
        OP_BENIGN_ERRORS => png.set_benign_errors(i[0] as i32),
        OP_CHECK_INVALID_INDEX => png.set_check_for_invalid_index(i[0] as i32),
        OP_USER_LIMITS => png.set_user_limits(i[0] as u32, i[1] as u32),
        OP_CHUNK_CACHE_MAX => png.set_chunk_cache_max(i[0] as u32),
        OP_CHUNK_MALLOC_MAX => png.set_chunk_malloc_max(i[0] as usize),
        OP_KEEP_UNKNOWN => {
            let l = blob(op, 0);
            png.set_keep_unknown_chunks(
                i[0] as i32,
                if l.is_empty() { None } else { Some(l) },
                (l.len() / 5) as i32,
            )?;
        }
        OP_USER_CHUNK_FN => {
            sh.borrow_mut().uc_ret = i[0] as i32;
            let l = log.clone();
            let sh2 = sh.clone();
            let f: UserChunkFn = Box::new(move |_p: &mut Png, c: &mut UnknownChunk| {
                let mut o = String::new();
                esc(&mut o, cstr(&c.name));
                let ret = sh2.borrow().uc_ret;
                tp!(
                    l,
                    "UC \"{}\" size={} loc={} hash={:016x} ret={}\n",
                    o,
                    c.data.len(),
                    c.location,
                    fnv(&c.data),
                    ret
                );
                Ok(ret)
            });
            png.set_read_user_chunk_fn(0, Some(f));
        }
        OP_SET_OPTION => {
            let r = png.set_option(i[0] as i32, i[1] as i32);
            tp!(
                log,
                "OP set_option {} {} -> {}\n",
                i[0] as i32,
                i[1] as i32,
                r
            );
        }
        OP_PERMIT_MNG => {
            let r = png.permit_mng_features(i[0] as u32);
            tp!(log, "OP permit_mng {} -> {}\n", i[0] as u32, r);
        }
        OP_COMPRESSION_BUFFER_SIZE => png.set_compression_buffer_size(i[0] as usize)?,
        OP_SIG_BYTES => png.set_sig_bytes(i[0] as i32)?,

        OP_FILTER => png.set_filter(i[0] as i32, i[1] as i32)?,
        OP_FILTER_HEURISTICS => {
            let (w, c) = (blob(op, 0), blob(op, 1));
            let n = i[1] as i32;
            let mut wd = vec![0f64; (n.max(1) + 1) as usize];
            let mut cd = vec![0f64; 8];
            for k in 0..n.max(0) as usize {
                if (k + 1) * 8 <= w.len() {
                    wd[k] = lef64(&w[8 * k..]);
                }
            }
            for k in 0..6 {
                if (k + 1) * 8 <= c.len() {
                    cd[k] = lef64(&c[8 * k..]);
                }
            }
            png.set_filter_heuristics(
                i[0] as i32,
                n,
                if w.is_empty() { &[] } else { &wd },
                if c.is_empty() { &[] } else { &cd },
            );
        }
        OP_FILTER_HEURISTICS_FIXED => {
            let (w, c) = (blob(op, 0), blob(op, 1));
            let n = i[1] as i32;
            let mut wd = vec![0i32; (n.max(1) + 1) as usize];
            let mut cd = vec![0i32; 8];
            for k in 0..n.max(0) as usize {
                if (k + 1) * 4 <= w.len() {
                    wd[k] = le32s(&w[4 * k..]);
                }
            }
            for k in 0..6 {
                if (k + 1) * 4 <= c.len() {
                    cd[k] = le32s(&c[4 * k..]);
                }
            }
            png.set_filter_heuristics_fixed(
                i[0] as i32,
                n,
                if w.is_empty() { &[] } else { &wd },
                if c.is_empty() { &[] } else { &cd },
            );
        }
        OP_COMPRESSION_LEVEL => png.set_compression_level(i[0] as i32),
        OP_COMPRESSION_MEM_LEVEL => png.set_compression_mem_level(i[0] as i32),
        OP_COMPRESSION_STRATEGY => png.set_compression_strategy(i[0] as i32),
        OP_COMPRESSION_WINDOW_BITS => png.set_compression_window_bits(i[0] as i32),
        OP_COMPRESSION_METHOD => png.set_compression_method(i[0] as i32),
        OP_TEXT_COMPRESSION_LEVEL => png.set_text_compression_level(i[0] as i32),
        OP_TEXT_COMPRESSION_MEM_LEVEL => png.set_text_compression_mem_level(i[0] as i32),
        OP_TEXT_COMPRESSION_STRATEGY => png.set_text_compression_strategy(i[0] as i32),
        OP_TEXT_COMPRESSION_WINDOW_BITS => png.set_text_compression_window_bits(i[0] as i32),
        OP_TEXT_COMPRESSION_METHOD => png.set_text_compression_method(i[0] as i32),
        OP_SET_FLUSH => png.set_flush(i[0] as i32),
        OP_WRITE_FLUSH => png.write_flush()?,
        OP_WRITE_CHUNK => {
            let mut nm = [0u8; 4];
            for (k, b) in blob(op, 0).iter().take(4).enumerate() {
                nm[k] = *b;
            }
            png.write_chunk(&nm, blob(op, 1))?;
        }
        OP_WRITE_CHUNK_PIECES => {
            let mut nm = [0u8; 4];
            for (k, b) in blob(op, 0).iter().take(4).enumerate() {
                nm[k] = *b;
            }
            let d = blob(op, 1);
            let piece = if i[0] > 0 { i[0] as usize } else { 1 };
            png.write_chunk_start(&nm, d.len() as u32)?;
            for ch in d.chunks(piece) {
                png.write_chunk_data(ch)?;
            }
            png.write_chunk_end()?;
        }

        OP_PLTE => {
            let b = blob(op, 0);
            let p: Vec<Color> = b
                .chunks_exact(3)
                .map(|c| Color {
                    red: c[0],
                    green: c[1],
                    blue: c[2],
                })
                .collect();
            let n = if i[0] >= 0 {
                i[0] as i32
            } else {
                p.len() as i32
            };
            png.set_PLTE(info, &p, n)?;
        }
        OP_TRNS => {
            let b = blob(op, 0);
            let c = color16_of(op, 0);
            let n = if i[6] >= 0 {
                i[6] as i32
            } else {
                b.len() as i32
            };
            png.set_tRNS(
                info,
                if i[5] != 0 { None } else { Some(b) },
                n,
                if i[7] != 0 { None } else { Some(&c) },
            )?;
        }
        OP_BKGD => png.set_bKGD(info, &color16_of(op, 0)),
        OP_CHRM => png.set_cHRM(info, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7])?,
        OP_CHRM_FIXED => png.set_cHRM_fixed(
            info,
            i[0] as i32,
            i[1] as i32,
            i[2] as i32,
            i[3] as i32,
            i[4] as i32,
            i[5] as i32,
            i[6] as i32,
            i[7] as i32,
        ),
        OP_CHRM_XYZ => {
            png.set_cHRM_XYZ(info, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7], d[8])?
        }
        OP_CHRM_XYZ_FIXED => png.set_cHRM_XYZ_fixed(
            info,
            i[0] as i32,
            i[1] as i32,
            i[2] as i32,
            i[3] as i32,
            i[4] as i32,
            i[5] as i32,
            i[6] as i32,
            i[7] as i32,
            i[8] as i32,
        )?,
        OP_GAMA => png.set_gAMA(info, d[0])?,
        OP_GAMA_FIXED => png.set_gAMA_fixed(info, i[0] as i32),
        OP_SRGB => png.set_sRGB(info, i[0] as i32),
        OP_SRGB_GAMA_CHRM => png.set_sRGB_gAMA_and_cHRM(info, i[0] as i32),
        OP_ICCP => png.set_iCCP(info, cstr(blob(op, 0)), i[0] as i32, blob(op, 1))?,
        OP_SBIT => png.set_sBIT(
            info,
            &Color8 {
                red: i[0] as u8,
                green: i[1] as u8,
                blue: i[2] as u8,
                gray: i[3] as u8,
                alpha: i[4] as u8,
            },
        ),
        OP_SPLT => {
            let e = blob(op, 1);
            let entries: Vec<SPltEntry> = e
                .chunks_exact(10)
                .map(|c| SPltEntry {
                    red: le16(c),
                    green: le16(&c[2..]),
                    blue: le16(&c[4..]),
                    alpha: le16(&c[6..]),
                    frequency: le16(&c[8..]),
                })
                .collect();
            png.set_sPLT(
                info,
                &[SPlt {
                    name: cstr(blob(op, 0)).to_vec(),
                    depth: i[0] as u8,
                    entries,
                }],
            )?;
        }
        OP_TEXT => {
            let txt = blob(op, 1);
            let len = if i[3] >= 0 { i[3] as usize } else { txt.len() };
            let t = Text {
                compression: i[0] as i32,
                key: cstr(blob(op, 0)).to_vec(),
                text: if i[1] & 1 != 0 {
                    None
                } else {
                    Some(txt.to_vec())
                },
                text_length: len,
                itxt_length: len,
                lang: if i[1] & 2 != 0 {
                    None
                } else {
                    Some(cstr(blob(op, 2)).to_vec())
                },
                lang_key: if i[1] & 4 != 0 {
                    None
                } else {
                    Some(cstr(blob(op, 3)).to_vec())
                },
            };
            png.set_text(info, &[t])?;
        }
        OP_TEXT_DIRECT_NULL => {
            // png_set_text(png, info, NULL, num): the C early-returns when text_ptr is NULL (num_text > 0 -> warning-free).
            png.set_text_opt(info, &[])?;
        }
        OP_TIME => png.set_tIME(
            info,
            &Time {
                year: i[0] as u16,
                month: i[1] as u8,
                day: i[2] as u8,
                hour: i[3] as u8,
                minute: i[4] as u8,
                second: i[5] as u8,
            },
        ),
        OP_HIST => {
            let b = blob(op, 0);
            let n = b.len() / 2;
            let mut h = vec![0u16; n.max(256)];
            for k in 0..n {
                h[k] = le16(&b[2 * k..]);
            }
            png.set_hIST(info, &h);
        }
        OP_OFFS => png.set_oFFs(info, i[0] as i32, i[1] as i32, i[2] as i32),
        OP_PCAL => {
            let np = i[3] as i32;
            let params: Vec<&[u8]> = (0..np.max(0) as usize)
                .map(|k| cstr(blob(op, 2 + k)))
                .collect();
            png.set_pCAL(
                info,
                cstr(blob(op, 0)),
                i[0] as i32,
                i[1] as i32,
                i[2] as i32,
                np,
                cstr(blob(op, 1)),
                &params,
            )?;
        }
        OP_SCAL => png.set_sCAL(info, i[0] as i32, d[0], d[1])?,
        OP_SCAL_S => png.set_sCAL_s(info, i[0] as i32, cstr(blob(op, 0)), cstr(blob(op, 1)))?,
        OP_SCAL_FIXED => png.set_sCAL_fixed(info, i[0] as i32, i[1] as i32, i[2] as i32)?,
        OP_PHYS => png.set_pHYs(info, i[0] as u32, i[1] as u32, i[2] as i32),
        OP_CICP => png.set_cICP(info, i[0] as u8, i[1] as u8, i[2] as u8, i[3] as u8),
        OP_CLLI => png.set_cLLI(info, d[0], d[1])?,
        OP_CLLI_FIXED => png.set_cLLI_fixed(info, i[0] as u32, i[1] as u32)?,
        OP_MDCV => png.set_mDCV(
            info, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7], d[8], d[9],
        )?,
        OP_MDCV_FIXED => png.set_mDCV_fixed(
            info,
            i[0] as i32,
            i[1] as i32,
            i[2] as i32,
            i[3] as i32,
            i[4] as i32,
            i[5] as i32,
            i[6] as i32,
            i[7] as i32,
            i[8] as u32,
            i[9] as u32,
        )?,
        OP_EXIF => {
            let b = blob(op, 0);
            let n = if i[0] >= 0 { i[0] as usize } else { b.len() };
            let mut v = b.to_vec();
            v.resize(n.max(b.len()), 0);
            png.set_eXIf_1(info, &v[..n]);
        }
        OP_EXIF_OLD => png.set_eXIf(),
        OP_UNKNOWN => {
            let mut name = [0u8; 5];
            for (k, b) in blob(op, 0).iter().take(4).enumerate() {
                name[k] = *b;
            }
            png.set_unknown_chunks(
                info,
                &[UnknownChunk {
                    name,
                    data: blob(op, 1).to_vec(),
                    location: i[0] as u8,
                }],
            )?;
        }
        OP_UNKNOWN_LOCATION => png.set_unknown_chunk_location(info, i[0] as i32, i[1] as i32)?,
        OP_INVALID => png.set_invalid(info, i[0] as i32),
        c => tp!(log, "OP unknown code {}\n", c),
    }
    Ok(())
}

pub fn apply_ops(
    log: &Log,
    sh: &Sh,
    png: &mut Png,
    info: &mut Info,
    ops: &[Op],
    is_write: bool,
) -> Result<()> {
    for op in ops {
        apply_op(log, sh, png, info, op, is_write)?;
    }
    Ok(())
}

/// Mirror of `dump_info` (drv_dump.inc).
pub fn dump_info(log: &Log, png: &mut Png, info: &Info, tag: &str) -> Result<()> {
    if tag != "endinfo" {
        let ih = png.get_IHDR(info)?;
        tp!(
            log,
            "I {} IHDR ret=1 {} {} bd={} ct={} il={} cm={} ft={}\n",
            tag,
            ih.width,
            ih.height,
            ih.bit_depth,
            ih.color_type,
            ih.interlace_type,
            ih.compression_type,
            ih.filter_type
        );
        tp!(
            log,
            "I {} chan={} rowbytes={} valid={:x}\n",
            tag,
            png.get_channels(info),
            png.get_rowbytes(info),
            png.get_valid(info, 0xffff_ffff)
        );
    } else {
        tp!(
            log,
            "I {} valid={:x}\n",
            tag,
            png.get_valid(info, 0xffff_ffff)
        );
    }
    // gAMA
    tp!(log, "I {} gAMA", tag);
    match png.get_gAMA_fixed(info) {
        Some(g) => tp!(log, " 1 {}", g),
        None => tp!(log, " 0"),
    }
    match png.get_gAMA(info) {
        Some(g) => tp!(log, " | 1 {:016x}\n", fb(g)),
        None => tp!(log, " | 0\n"),
    }
    match png.get_sRGB(info) {
        Some(v) => tp!(log, "I {} sRGB 1 {}\n", tag, v),
        None => tp!(log, "I {} sRGB 0\n", tag),
    }
    tp!(log, "I {} cHRM", tag);
    match png.get_cHRM_fixed(info) {
        Some(x) => tp!(
            log,
            " 1 {} {} {} {} {} {} {} {}",
            x.whitex,
            x.whitey,
            x.redx,
            x.redy,
            x.greenx,
            x.greeny,
            x.bluex,
            x.bluey
        ),
        None => tp!(log, " 0"),
    }
    match png.get_cHRM(info) {
        Some(x) => tp!(
            log,
            " | 1 {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x}\n",
            fb(x.whitex),
            fb(x.whitey),
            fb(x.redx),
            fb(x.redy),
            fb(x.greenx),
            fb(x.greeny),
            fb(x.bluex),
            fb(x.bluey)
        ),
        None => tp!(log, " | 0\n"),
    }
    tp!(log, "I {} cHRM_XYZ", tag);
    match png.get_cHRM_XYZ_fixed(info) {
        Some(x) => tp!(
            log,
            " 1 {} {} {} {} {} {} {} {} {}",
            x.red_x,
            x.red_y,
            x.red_z,
            x.green_x,
            x.green_y,
            x.green_z,
            x.blue_x,
            x.blue_y,
            x.blue_z
        ),
        None => tp!(log, " 0"),
    }
    match png.get_cHRM_XYZ(info) {
        Some(x) => tp!(
            log,
            " | 1 {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x}\n",
            fb(x.red_x),
            fb(x.red_y),
            fb(x.red_z),
            fb(x.green_x),
            fb(x.green_y),
            fb(x.green_z),
            fb(x.blue_x),
            fb(x.blue_y),
            fb(x.blue_z)
        ),
        None => tp!(log, " | 0\n"),
    }
    match png.get_iCCP(info) {
        Some(c) => {
            tp!(log, "I {} iCCP 1 ", tag);
            dump_str(log, Some(cstr(c.name)));
            tp!(
                log,
                " comp={} len={} hash={:016x}\n",
                c.compression_type,
                c.proflen,
                fnv(c.profile)
            );
        }
        None => tp!(log, "I {} iCCP 0\n", tag),
    }
    match png.get_sBIT(info) {
        Some(s) => tp!(
            log,
            "I {} sBIT 1 {} {} {} {} {}\n",
            tag,
            s.red,
            s.green,
            s.blue,
            s.gray,
            s.alpha
        ),
        None => tp!(log, "I {} sBIT 0\n", tag),
    }
    {
        let texts = png.get_text(info);
        tp!(log, "I {} text {} n={}\n", tag, texts.len(), texts.len());
        for (k, t) in texts.iter().enumerate() {
            let n = if t.compression > 0 {
                t.itxt_length
            } else {
                t.text_length
            };
            tp!(log, "I {} text[{}] comp={} key=", tag, k, t.compression);
            dump_str(log, Some(cstr(&t.key)));
            tp!(log, " tlen={} ilen={} lang=", t.text_length, t.itxt_length);
            dump_str(log, t.lang.as_deref().map(cstr));
            tp!(log, " lkey=");
            dump_str(log, t.lang_key.as_deref().map(cstr));
            tp!(log, " text=");
            match &t.text {
                None => dump_str(log, None),
                Some(x) => dump_str(log, Some(&x[..n.min(x.len())])),
            }
            tp!(log, "\n");
        }
    }
    match png.get_tIME(info) {
        Some(t) => tp!(
            log,
            "I {} tIME 1 {} {} {} {} {} {}\n",
            tag,
            t.year,
            t.month,
            t.day,
            t.hour,
            t.minute,
            t.second
        ),
        None => tp!(log, "I {} tIME 0\n", tag),
    }
    let np;
    match png.get_PLTE(info) {
        Some((pal, n)) => {
            np = n;
            tp!(log, "I {} PLTE 1 n={}", tag, n);
            let mut flat = Vec::new();
            for c in pal.iter().take(n.max(0) as usize) {
                flat.extend_from_slice(&[c.red, c.green, c.blue]);
            }
            tp!(log, " ent={:016x}", fnv(&flat));
            if std::env::var_os("DIFFTEST_PAL").is_some() {
                let mut h = String::new();
                hex(&mut h, &flat);
                tp!(log, " {}", h);
            }
            tp!(log, "\n");
        }
        None => {
            np = 0;
            tp!(log, "I {} PLTE 0\n", tag);
        }
    }
    match png.get_hIST(info) {
        Some(h) => {
            let mut flat = Vec::new();
            for v in h.iter().take(np.max(0) as usize) {
                flat.extend_from_slice(&v.to_le_bytes());
            }
            tp!(log, "I {} hIST 1 n={} hash={:016x}\n", tag, np, fnv(&flat));
        }
        None => tp!(log, "I {} hIST 0\n", tag),
    }
    match png.get_oFFs(info) {
        Some((x, y, u)) => tp!(log, "I {} oFFs 1 {} {} {}\n", tag, x, y, u),
        None => tp!(log, "I {} oFFs 0\n", tag),
    }
    match png.get_pCAL(info) {
        Some(p) => {
            tp!(log, "I {} pCAL 1 ", tag);
            dump_str(log, Some(cstr(p.purpose)));
            tp!(
                log,
                " {} {} type={} n={} units=",
                p.x0,
                p.x1,
                p.pcal_type,
                p.nparams
            );
            dump_str(log, Some(cstr(p.units)));
            for k in 0..p.nparams.max(0) as usize {
                tp!(log, " ");
                dump_str(log, p.params.get(k).map(|v| cstr(v)));
            }
            tp!(log, "\n");
        }
        None => tp!(log, "I {} pCAL 0\n", tag),
    }
    tp!(log, "I {} sCAL", tag);
    match png.get_sCAL_fixed(info) {
        Ok(Some((u, w, h))) => tp!(log, " 1 {} {} {}", u, w, h),
        Ok(None) => tp!(log, " 0"),
        Err(_) => tp!(log, " ERR"),
    }
    match png.get_sCAL(info) {
        Some((u, w, h)) => tp!(log, " | 1 {} {:016x} {:016x}", u, fb(w), fb(h)),
        None => tp!(log, " | 0"),
    }
    match png.get_sCAL_s(info) {
        Some((u, w, h)) => {
            tp!(log, " | 1 {} ", u);
            dump_str(log, Some(cstr(w)));
            tp!(log, " ");
            dump_str(log, Some(cstr(h)));
            tp!(log, "\n");
        }
        None => tp!(log, " | 0\n"),
    }
    match png.get_pHYs(info) {
        Some((x, y, u)) => tp!(log, "I {} pHYs 1 {} {} {}", tag, x, y, u),
        None => tp!(log, "I {} pHYs 0", tag),
    }
    match png.get_pHYs_dpi(info) {
        Some((x, y, u)) => tp!(log, " | 1 {} {} {}\n", x, y, u),
        None => tp!(log, " | 0\n"),
    }
    tp!(
        log,
        "I {} units ppm={},{},{} aspect={},{:016x} offmic={},{} offpix={},{} ppi={},{},{}\n",
        tag,
        png.get_x_pixels_per_meter(info),
        png.get_y_pixels_per_meter(info),
        png.get_pixels_per_meter(info),
        png.get_pixel_aspect_ratio_fixed(info),
        fb(f64::from(png.get_pixel_aspect_ratio(info))),
        png.get_x_offset_microns(info),
        png.get_y_offset_microns(info),
        png.get_x_offset_pixels(info),
        png.get_y_offset_pixels(info),
        png.get_x_pixels_per_inch(info),
        png.get_y_pixels_per_inch(info),
        png.get_pixels_per_inch(info)
    );
    let xf = png.get_x_offset_inches_fixed(info);
    let yf = png.get_y_offset_inches_fixed(info);
    tp!(
        log,
        "I {} inches offx={},{:016x} offy={},{:016x}\n",
        tag,
        xf,
        fb(f64::from(png.get_x_offset_inches(info))),
        yf,
        fb(f64::from(png.get_y_offset_inches(info)))
    );
    match png.get_tRNS(info) {
        Some(t) => {
            tp!(log, "I {} tRNS 1 n={}", tag, t.num_trans);
            match t.trans_alpha {
                Some(a) => tp!(
                    log,
                    " alpha={:016x}",
                    fnv(&a[..(t.num_trans.max(0) as usize).min(a.len())])
                ),
                None => tp!(log, " alpha=~"),
            }
            let c = t.trans_color;
            tp!(
                log,
                " color={},{},{},{},{}\n",
                c.index,
                c.red,
                c.green,
                c.blue,
                c.gray
            );
        }
        None => tp!(log, "I {} tRNS 0\n", tag),
    }
    match png.get_bKGD(info) {
        Some(b) => tp!(
            log,
            "I {} bKGD 1 {},{},{},{},{}\n",
            tag,
            b.index,
            b.red,
            b.green,
            b.blue,
            b.gray
        ),
        None => tp!(log, "I {} bKGD 0\n", tag),
    }
    {
        let sp = png.get_sPLT(info);
        tp!(log, "I {} sPLT n={}\n", tag, sp.len());
        for (k, s) in sp.iter().enumerate() {
            let mut flat = Vec::new();
            for e in &s.entries {
                for v in [e.red, e.green, e.blue, e.alpha, e.frequency] {
                    flat.extend_from_slice(&v.to_le_bytes());
                }
            }
            tp!(log, "I {} sPLT[{}] ", tag, k);
            dump_str(log, Some(cstr(&s.name)));
            tp!(
                log,
                " depth={} n={} hash={:016x}\n",
                s.depth,
                s.entries.len(),
                fnv(&flat)
            );
        }
    }
    match png.get_eXIf_1(info) {
        Some((n, e)) => tp!(
            log,
            "I {} eXIf 1 n={} hash={:016x}\n",
            tag,
            n,
            fnv(&e[..(n as usize).min(e.len())])
        ),
        None => tp!(log, "I {} eXIf 0\n", tag),
    }
    match png.get_cICP(info) {
        Some((a, b, c, d)) => tp!(log, "I {} cICP 1 {} {} {} {}\n", tag, a, b, c, d),
        None => tp!(log, "I {} cICP 0\n", tag),
    }
    tp!(log, "I {} cLLI", tag);
    match png.get_cLLI_fixed(info) {
        Some((a, b)) => tp!(log, " 1 {} {}", a, b),
        None => tp!(log, " 0"),
    }
    match png.get_cLLI(info) {
        Some((a, b)) => tp!(log, " | 1 {:016x} {:016x}\n", fb(a), fb(b)),
        None => tp!(log, " | 0\n"),
    }
    tp!(log, "I {} mDCV", tag);
    match png.get_mDCV_fixed(info) {
        Some(m) => tp!(
            log,
            " 1 {} {} {} {} {} {} {} {} {} {}",
            m.white_x,
            m.white_y,
            m.red_x,
            m.red_y,
            m.green_x,
            m.green_y,
            m.blue_x,
            m.blue_y,
            m.mastering_max_dl,
            m.mastering_min_dl
        ),
        None => tp!(log, " 0"),
    }
    match png.get_mDCV(info) {
        Some(m) => tp!(
            log,
            " | 1 {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x}\n",
            fb(m.white_x),
            fb(m.white_y),
            fb(m.red_x),
            fb(m.red_y),
            fb(m.green_x),
            fb(m.green_y),
            fb(m.blue_x),
            fb(m.blue_y),
            fb(m.mastering_max_dl),
            fb(m.mastering_min_dl)
        ),
        None => tp!(log, " | 0\n"),
    }
    {
        let uc = png.get_unknown_chunks(info);
        tp!(log, "I {} unknown n={}\n", tag, uc.len());
        for (k, u) in uc.iter().enumerate() {
            tp!(log, "I {} unknown[{}] ", tag, k);
            dump_str(log, Some(cstr(&u.name)));
            tp!(
                log,
                " size={} loc={} hash={:016x}\n",
                u.data.len(),
                u.location,
                fnv(&u.data)
            );
        }
    }
    tp!(
        log,
        "I {} misc rgb2gray={} palmax={}\n",
        tag,
        png.get_rgb_to_gray_status(),
        png.get_palette_max(info)
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// handlers
// ---------------------------------------------------------------------------------------------------------------

fn handlers(log: &Log) -> (ErrorFn, WarnFn) {
    let el = log.clone();
    let wl = log.clone();
    let e: ErrorFn = Box::new(move |_p, m| {
        let mut o = String::new();
        esc(&mut o, m);
        tp!(el, "E {}\n", o);
        Some(1)
    });
    let w: WarnFn = Box::new(move |_p, m| {
        let mut o = String::new();
        esc(&mut o, m);
        tp!(wl, "W {}\n", o);
        None
    });
    (e, w)
}

fn new_shared() -> Sh {
    Rc::new(RefCell::new(Shared {
        passes: 1,
        ..Default::default()
    }))
}

// ---------------------------------------------------------------------------------------------------------------
// read
// ---------------------------------------------------------------------------------------------------------------

const XSTART: [u32; 7] = [0, 4, 0, 2, 0, 1, 0];
const YSTART: [u32; 7] = [0, 0, 4, 0, 2, 0, 1];
const XINC: [u32; 7] = [8, 8, 4, 4, 2, 2, 1];
const YINC: [u32; 7] = [8, 8, 8, 4, 4, 2, 2];

fn adam7_pass_rows(w: u32, h: u32, pass: usize) -> u32 {
    let rows = (h + YINC[pass] - 1 - YSTART[pass]) / YINC[pass];
    let cols = (w + XINC[pass] - 1 - XSTART[pass]) / XINC[pass];
    if cols > 0 {
        rows
    } else {
        0
    }
}

fn adam7_pass_rowbytes(w: u32, pass: usize, pixel_depth: u32) -> usize {
    let cols = (w + XINC[pass] - 1 - XSTART[pass]) / XINC[pass];
    ((pixel_depth as usize) * (cols as usize) + 7) >> 3
}

fn row_bufsize(rb: usize, w: u32) -> usize {
    let big = (w as usize) * 8 + 64;
    rb.max(big) + 64
}

fn pad_check(log: &Log, idx: u64, row: &[u8], rb: usize, bufsz: usize) {
    if row[rb..bufsz].iter().any(|&b| b != 0xaa) {
        tp!(log, "PAD {} {:016x}\n", idx, fnv(&row[rb..bufsz]));
    }
}

fn read_rows_loop(log: &Log, sh: &Sh, png: &mut Png, info: &mut Info, c: &ReadCase) -> Result<()> {
    let verbose = c.flags & RF_VERBOSE != 0;
    let w = png.get_image_width(info);
    let h = png.get_image_height(info);
    let il = png.get_interlace_type(info);
    let rb = png.get_rowbytes(info);
    let bufsz = row_bufsize(rb, w);
    let (handled, passes) = {
        let s = sh.borrow();
        (s.handled, s.passes)
    };
    let total: u64 = if handled {
        u64::from(h) * passes as u64
    } else if il == PNG_INTERLACE_ADAM7 as u8 {
        (0..7).map(|p| u64::from(adam7_pass_rows(w, h, p))).sum()
    } else {
        u64::from(h)
    };
    tp!(log, "L total={} rb={}\n", total, rb);
    let variant = c.arg;
    if variant == RV_IMAGE {
        let mut rows: Vec<Vec<u8>> = (0..h).map(|_| vec![0xaa; bufsz]).collect();
        {
            let mut refs: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
            png.read_image(&mut refs)?;
        }
        for (k, r) in rows.iter().enumerate() {
            row_line(log, verbose, "img", k as u64, &r[..rb]);
            pad_check(log, k as u64, r, rb, bufsz);
        }
    } else if variant == RV_ROWS {
        let mut batch = (c.arg2 & 0xffff) as u64;
        let with_dsp = c.arg2 & 0x10000 != 0;
        if batch == 0 {
            batch = 1;
        }
        let mut i = 0u64;
        while i < total {
            let n = (total - i).min(batch);
            let mut rows: Vec<Vec<u8>> = (0..n).map(|_| vec![0xaa; bufsz]).collect();
            let mut dsps: Vec<Vec<u8>> = (0..n).map(|_| vec![0x55; bufsz]).collect();
            {
                let mut rr: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
                let mut dd: Vec<&mut [u8]> = dsps.iter_mut().map(|r| r.as_mut_slice()).collect();
                png.read_rows(
                    Some(&mut rr),
                    if with_dsp { Some(&mut dd) } else { None },
                    n as u32,
                )?;
            }
            for k in 0..n as usize {
                row_line(log, verbose, "row", i + k as u64, &rows[k][..rb]);
                pad_check(log, i + k as u64, &rows[k], rb, bufsz);
                if with_dsp {
                    row_line(log, verbose, "dsp", i + k as u64, &dsps[k][..rb]);
                }
            }
            i += n;
        }
    } else {
        let mut row = vec![0u8; bufsz];
        let mut dsp = vec![0u8; bufsz];
        for i in 0..total {
            row.iter_mut().for_each(|b| *b = 0xaa);
            dsp.iter_mut().for_each(|b| *b = 0x55);
            match variant {
                RV_ROW => png.read_row(Some(&mut row), None)?,
                RV_ROW_DISPLAY => png.read_row(Some(&mut row), Some(&mut dsp))?,
                RV_DISPLAY_ONLY => png.read_row(None, Some(&mut dsp))?,
                _ => png.read_row(None, None)?,
            }
            if variant == RV_ROW || variant == RV_ROW_DISPLAY {
                row_line(log, verbose, "row", i, &row[..rb]);
                pad_check(log, i, &row, rb, bufsz);
            }
            if variant == RV_ROW_DISPLAY || variant == RV_DISPLAY_ONLY {
                row_line(log, verbose, "dsp", i, &dsp[..rb]);
            }
        }
    }
    tp!(
        log,
        "P row={} pass={}\n",
        png.get_current_row_number(),
        png.get_current_pass_number()
    );
    Ok(())
}

fn read_end_part(
    log: &Log,
    png: &mut Png,
    info: &mut Info,
    end_info: &mut Info,
    c: &ReadCase,
) -> Result<()> {
    if c.flags & RF_NO_END == 0 {
        if c.flags & RF_END_NULL != 0 {
            png.read_end(None)?;
        } else if c.flags & RF_END_SAME_INFO != 0 {
            png.read_end(Some(info))?;
        } else {
            png.read_end(Some(end_info))?;
        }
        tp!(log, "END\n");
    }
    dump_info(log, png, info, "fin")?;
    dump_info(log, png, end_info, "endinfo")?;
    Ok(())
}

fn read_body(
    log: &Log,
    sh: &Sh,
    png: &mut Png,
    info: &mut Info,
    end_info: &mut Info,
    c: &ReadCase,
    data: Rc<Vec<u8>>,
    pos: Rc<RefCell<usize>>,
) -> Result<()> {
    let verbose = c.flags & RF_VERBOSE != 0;
    {
        let (d, p) = (data.clone(), pos.clone());
        let rf: ReadFn = Box::new(move |png: &mut Png, out: &mut [u8]| {
            let mut pp = p.borrow_mut();
            if out.len() > d.len() - *pp {
                return Err(png.error("Read Error"));
            }
            out.copy_from_slice(&d[*pp..*pp + out.len()]);
            *pp += out.len();
            Ok(())
        });
        png.set_read_fn(0, Some(rf));
    }
    apply_ops(log, sh, png, info, &c.pre, false)?;
    if c.sig_skip > 0 {
        *pos.borrow_mut() = (c.sig_skip as usize).min(data.len());
        png.set_sig_bytes(c.sig_skip)?;
    }
    if c.mode == RM_IMAGE {
        // Mirror of the preset 0xaa rows of drv_read.inc.
        if c.data.len() >= 24 && c.data[..8] == [0x89, b'P', b'N', b'G', 13, 10, 26, 10] {
            let be = |o: usize| {
                u32::from_be_bytes([c.data[o], c.data[o + 1], c.data[o + 2], c.data[o + 3]])
            };
            let (w, h) = (be(16), be(20));
            if (1..=65536).contains(&w)
                && (1..=65536).contains(&h)
                && u64::from(h) * row_bufsize(0, w) as u64 <= (64 << 20)
            {
                let bs = row_bufsize(0, w);
                png.set_rows(info, Some((0..h).map(|_| vec![0xaa; bs]).collect()));
            }
        }
        png.read_png(info, c.arg as i32)?;
        dump_info(log, png, info, "png")?;
        let rb = png.get_rowbytes(info);
        let h = png.get_image_height(info);
        if let Some(rows) = png.get_rows(info) {
            for (i, r) in rows.iter().enumerate().take(h as usize) {
                row_line(log, verbose, "png", i as u64, &r[..rb.min(r.len())]);
            }
        }
        dump_info(log, png, end_info, "endinfo")?;
        return Ok(());
    }
    png.read_info(info)?;
    dump_info(log, png, info, "info")?;
    if c.mode == RM_INFO {
        return read_end_part(log, png, info, end_info, c);
    }
    apply_ops(log, sh, png, info, &c.post, false)?;
    if c.flags & RF_START_IMAGE != 0 {
        png.start_read_image()?;
        tp!(log, "OP start_image\n");
    } else if c.flags & RF_NO_UPDATE == 0 {
        png.read_update_info(info)?;
    }
    if c.flags & RF_NO_UPDATE == 0 {
        dump_info(log, png, info, "upd")?;
    }
    read_rows_loop(log, sh, png, info, c)?;
    read_end_part(log, png, info, end_info, c)
}

fn prog_body(log: &Log, sh: &Sh, png: &mut Png, info: &mut Info, c: &ReadCase) -> Result<()> {
    let verbose = c.flags & RF_VERBOSE != 0;
    sh.borrow_mut().prog_rows_null = c.flags & RF_PROG_ROWS_NULL != 0;
    let post = c.post.clone();
    let flags = c.flags;
    // The C row callback reads the interlace type from the application's info struct, which libpng has filled in
    // by then. Here `info` is borrowed by `png_process_data`, so the callbacks track it: set in the info callback (a
    // feed that delivers the whole file in one `png_process_data` call never returns in between) and re-synced after
    // each call below.
    let il_cell: Rc<RefCell<u8>> = Rc::new(RefCell::new(0));
    let il2 = il_cell.clone();
    let il1 = il_cell.clone();
    let (l1, s1) = (log.clone(), sh.clone());
    let info_fn: ProgInfoFn = Box::new(move |png: &mut Png, info: &mut Info| {
        tp!(l1, "PI\n");
        *il1.borrow_mut() = info.interlace_type;
        s1.borrow_mut().info_cb_seen = true;
        dump_info(&l1, png, info, "info")?;
        apply_ops(&l1, &s1, png, info, &post, false)?;
        if flags & RF_START_IMAGE != 0 {
            png.start_read_image()?;
            tp!(l1, "OP start_image\n");
        } else {
            png.read_update_info(info)?;
        }
        dump_info(&l1, png, info, "upd")?;
        let w = png.get_image_width(info);
        let h = png.get_image_height(info);
        let rb = png.get_rowbytes(info);
        let pd = u32::from(png.get_channels(info)) * u32::from(png.get_bit_depth(info));
        let mut s = s1.borrow_mut();
        s.row_rb = rb;
        s.il = info.interlace_type;
        s.row_w = w;
        s.row_pdepth = pd;
        s.img_rb = row_bufsize(rb, w);
        s.img_h = h;
        s.img = vec![0xaa; (h.max(1) as usize) * s.img_rb];
        Ok(())
    });
    let (l2, s2) = (log.clone(), sh.clone());
    let row_fn: ProgRowFn = Box::new(
        move |png: &mut Png, new_row: Option<&mut [u8]>, row_num: u32, pass: i32| {
            tp!(l2, "PR row={} pass={} ", row_num, pass);
            match new_row {
                None => tp!(l2, "null\n"),
                Some(nr) => {
                    let (rb, w, pd, handled, have_img, rows_null, img_h, img_rb) = {
                        let s = s2.borrow();
                        (
                            s.row_rb,
                            s.row_w,
                            s.row_pdepth,
                            s.handled,
                            !s.img.is_empty(),
                            s.prog_rows_null,
                            s.img_h,
                            s.img_rb,
                        )
                    };
                    let mut n = rb;
                    if !handled
                        && have_img
                        && s2.borrow().il == PNG_INTERLACE_ADAM7 as u8
                        && (0..7).contains(&pass)
                    {
                        n = adam7_pass_rowbytes(w, pass as usize, pd);
                    }
                    if n > rb {
                        n = rb;
                    }
                    tp!(l2, "{:016x}", fnv(&nr[..n.min(nr.len())]));
                    if verbose {
                        let mut h = String::new();
                        hex(&mut h, &nr[..n.min(nr.len())]);
                        tp!(l2, " {}", h);
                    }
                    tp!(l2, "\n");
                    if have_img && !rows_null && row_num < img_h {
                        let mut s = s2.borrow_mut();
                        let off = row_num as usize * img_rb;
                        png.progressive_combine_row(&mut s.img[off..off + img_rb], Some(&*nr))?;
                    }
                }
            }
            Ok(())
        },
    );
    let (l3, s3) = (log.clone(), sh.clone());
    let end_fn: ProgInfoFn = Box::new(move |png: &mut Png, info: &mut Info| {
        tp!(l3, "PE\n");
        {
            let s = s3.borrow();
            for i in 0..s.img_h as usize {
                if s.img.is_empty() {
                    break;
                }
                let row = &s.img[i * s.img_rb..(i + 1) * s.img_rb];
                row_line(&l3, verbose, "img", i as u64, &row[..s.row_rb]);
                pad_check(&l3, i as u64, row, s.row_rb, s.img_rb);
            }
        }
        dump_info(&l3, png, info, "end")?;
        Ok(())
    });
    png.set_progressive_read_fn(0, Some(info_fn), Some(row_fn), Some(end_fn));
    apply_ops(log, sh, png, info, &c.pre, false)?;
    let len = c.data.len();
    let chunk = if c.arg > 0 { c.arg as usize } else { len };
    let mut pos = 0usize;
    if c.sig_skip > 0 {
        pos = (c.sig_skip as usize).min(len);
        png.set_sig_bytes(c.sig_skip)?;
    }
    while pos < len {
        let n = (len - pos).min(chunk);
        png.process_data(info, &c.data[pos..pos + n])?;
        pos += n;
    }
    tp!(
        log,
        "P fed={} info_cb={}\n",
        pos,
        i32::from(sh.borrow().info_cb_seen)
    );
    dump_info(log, png, info, "fin")?;
    Ok(())
}

/// Runs a read case against rs-libpng; the transcript must equal `png_oracle::read_session` for the same case.
pub fn read_session(c: &ReadCase) -> String {
    let log: Log = Rc::new(RefCell::new(String::new()));
    let sh = new_shared();
    let (e, w) = handlers(&log);
    let mut png =
        Png::create_read_struct("1.6.59", 0, Some(e), Some(w)).expect("create_read_struct");
    let mut info = Box::new(Info::new());
    let mut end_info = Box::new(Info::new());
    let data = Rc::new(c.data.clone());
    let pos = Rc::new(RefCell::new(0usize));
    let r = if c.mode == RM_PROG {
        prog_body(&log, &sh, &mut png, &mut info, c)
    } else {
        read_body(&log, &sh, &mut png, &mut info, &mut end_info, c, data, pos)
    };
    match r {
        Ok(()) => tp!(log, "DONE\n"),
        Err(_) => tp!(log, "ABORT\n"),
    }
    Png::destroy_read_struct(png, Some(info), Some(end_info));
    let s = log.borrow().clone();
    s
}

// ---------------------------------------------------------------------------------------------------------------
// write
// ---------------------------------------------------------------------------------------------------------------

fn write_body(
    log: &Log,
    sh: &Sh,
    png: &mut Png,
    info: &mut Info,
    end_info: &mut Info,
    c: &WriteCase,
    out: &Rc<RefCell<Vec<u8>>>,
) -> Result<()> {
    {
        let o = out.clone();
        let wf: WriteFn = Box::new(move |_p: &mut Png, d: &[u8]| {
            o.borrow_mut().extend_from_slice(d);
            Ok(())
        });
        let (o2, l2) = (out.clone(), log.clone());
        let ff: FlushFn = Box::new(move |_p: &mut Png| {
            tp!(l2, "FLUSH out={}\n", o2.borrow().len());
            Ok(())
        });
        png.set_write_fn(0, Some(wf), Some(ff));
    }
    apply_ops(log, sh, png, info, &c.png_ops, true)?;
    if c.flags & WF_NO_IHDR == 0 {
        png.set_IHDR(
            info,
            c.width,
            c.height,
            c.bit_depth,
            c.color_type,
            c.interlace,
            c.compression,
            c.filter,
        )?;
    }
    apply_ops(log, sh, png, info, &c.info_ops, true)?;
    let bufsz = c.row_stride + 64;
    let mut rows: Vec<Vec<u8>> = (0..c.height as usize)
        .map(|i| {
            let off = i * c.row_stride;
            let avail = c.pix.len().saturating_sub(off);
            let mut r = vec![0u8; bufsz];
            let n = avail.min(c.row_stride);
            r[..n].copy_from_slice(&c.pix[off.min(c.pix.len())..off.min(c.pix.len()) + n]);
            r
        })
        .collect();
    if c.mode == WM_PNG {
        png.set_rows(info, Some(std::mem::take(&mut rows)));
        png.write_png(info, c.arg as i32)?;
        tp!(log, "END\n");
        return Ok(());
    }
    png.write_info(info)?;
    tp!(log, "INFO out={}\n", out.borrow().len());
    apply_ops(log, sh, png, info, &c.after_ops, true)?;
    let passes = sh.borrow().passes;
    let mut counter = 0u64;
    if c.mode == WM_IMAGE {
        let refs: Vec<&[u8]> = rows.iter().map(|r| r.as_slice()).collect();
        png.write_image(&refs)?;
        counter = u64::from(c.height) * passes as u64;
    } else {
        let group = if c.mode == WM_ROWS_BULK && c.arg > 0 {
            c.arg as u64
        } else {
            1
        };
        for _pass in 0..passes {
            let mut i = 0u32;
            while i < c.height {
                let n = (u64::from(c.height - i)).min(group);
                let prev = counter;
                if c.mode == WM_ROWS_BULK {
                    let refs: Vec<&[u8]> = rows[i as usize..(i as usize + n as usize)]
                        .iter()
                        .map(|r| r.as_slice())
                        .collect();
                    png.write_rows(&refs)?;
                } else {
                    png.write_row(&rows[i as usize])?;
                }
                i += n as u32;
                counter += n;
                for op in &c.row_ops {
                    if (op.i[0] as u64) > prev && (op.i[0] as u64) <= counter {
                        apply_op(log, sh, png, info, op, true)?;
                    }
                }
            }
        }
    }
    tp!(log, "ROWS {} out={}\n", counter, out.borrow().len());
    if c.flags & WF_NO_END == 0 {
        if c.flags & WF_END_NULL == 0 && c.flags & WF_INFO_AS_END == 0 {
            for op in &c.end_ops {
                apply_op(log, sh, png, end_info, op, true)?;
            }
        }
        if c.flags & WF_END_NULL != 0 {
            png.write_end(None)?;
        } else if c.flags & WF_INFO_AS_END != 0 {
            png.write_end(Some(info))?;
        } else {
            png.write_end(Some(end_info))?;
        }
        tp!(log, "END\n");
    }
    Ok(())
}

/// Runs a write case against rs-libpng; trace and bytes must equal `png_oracle::write_session`.
pub fn write_session(c: &WriteCase) -> WriteResult {
    let log: Log = Rc::new(RefCell::new(String::new()));
    let sh = new_shared();
    let (e, w) = handlers(&log);
    let mut png =
        Png::create_write_struct("1.6.59", 0, Some(e), Some(w)).expect("create_write_struct");
    let mut info = Box::new(Info::new());
    let mut end_info = Box::new(Info::new());
    let out = Rc::new(RefCell::new(Vec::new()));
    match write_body(&log, &sh, &mut png, &mut info, &mut end_info, c, &out) {
        Ok(()) => tp!(log, "DONE\n"),
        Err(_) => tp!(log, "ABORT\n"),
    }
    let bytes = out.borrow().clone();
    tp!(log, "OUT len={} hash={:016x}\n", bytes.len(), fnv(&bytes));
    Png::destroy_write_struct(png, Some(&mut info));
    let trace = log.borrow().clone();
    WriteResult { trace, bytes }
}
