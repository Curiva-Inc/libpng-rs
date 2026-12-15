//! Rust ports of `contrib/pngminim/{decoder,encoder,preader}`.
//!
//! The C directory holds no program of its own: each subdirectory is a *makefile + pngusr.h + pngusr.dfa* that builds
//! a minimal libpng (`everything = off` plus a handful of options) and links an existing program against it
//! (`decoder`: `contrib/pngminus/png2pnm.c`, `encoder`: `contrib/pngminus/pnm2png.c`, `preader`:
//! `contrib/gregbook/rpng2-x.c`, an X11 viewer). There is nothing to port but the *feature sets*; the Rust port is
//! one library with every feature, so the port is a set of smoke-test programs that do exactly what each minimal
//! configuration allows and nothing else:
//!
//! | directory | enabled options (pngusr.dfa) | Rust smoke program uses |
//! |-----------|------------------------------|-------------------------|
//! | `decoder` | SEQUENTIAL_READ, READ_EXPAND, READ_STRIP_16_TO_8, USER_LIMITS (defaults only), SETJMP, STDIO, FIXED_POINT | `png_read_info`, `png_set_expand`, `png_set_strip_16`, interlace handling, `png_read_rows`, `png_read_end` |
//! | `encoder` | WRITE, WRITE_INVERT, WRITE_PACK, SETJMP, STDIO, FIXED_POINT (no WRITE_FILTER: every row is filter none; no WRITE_16BIT: 16-bit samples are rejected) | `png_set_IHDR`, `png_set_PLTE`, `png_write_info`, `png_set_invert_mono`, `png_set_packing`, `png_write_row`, `png_write_end`; no ancillary chunks, no interlace |
//! | `preader` | PROGRESSIVE_READ, READ_bKGD, READ_GAMMA, READ_EXPAND, READ_STRIP_16_TO_8, READ_GRAY_TO_RGB, FLOATING_ARITHMETIC, SETJMP, STDIO | `png_set_progressive_read_fn`, `png_process_data`, `png_get_bKGD`, `png_set_expand`, `png_set_strip_16`, `png_set_gray_to_rgb`, `png_set_gamma_fixed`, interlace handling, `png_progressive_combine_row` |
//!
//! (The stock programs do not link against these minimal libraries any more: `png2pnm.c` and `pnm2png.c` call
//! `png_read_png` / `png_get_rows` / `png_set_rows`, which need `PNG_INFO_IMAGE`; `rpng2-x.c` needs X11. The tests
//! therefore link small C programs that use only the API subset above against the *real* minimal C libraries
//! built from the makefiles, and compare them with these Rust programs.)
// C: contrib/pngminim/{decoder,encoder,preader}/{makefile,pngusr.h,pngusr.dfa}

use crate::example::{capture, ExampleError, ReadImage, StreamData};
use crate::exutil::path_of;
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::fs::File;
use std::rc::Rc;

/// The minimal configurations compile out the ancillary chunk readers they do not list (`everything = off`): the C
/// library skips those chunks. The superset library has already parsed them, so drop what they set: `info.valid` keeps
/// only PLTE, IDAT and the chunk bits in `keep`, and a tRNS that is not kept no longer exists for the transforms.
// C: pngusr.dfa `everything = off` (no READ_tRNS / READ_gAMA / ... options)
fn drop_unsupported_ancillary(png: &mut Png, info: &mut Info, keep: u32) {
    if keep & PNG_INFO_tRNS == 0 {
        png.num_trans = 0;
        png.trans_alpha.clear();
        info.num_trans = 0;
        info.trans_alpha.clear();
    }
    info.valid &= PNG_INFO_PLTE | PNG_INFO_IDAT | keep;
}

/// `decoder`: sequential read with the minimal read transforms.
// C: contrib/pngminim/decoder (png2pnm.c built with the minimal libpng)
pub fn decoder(in_path: &[u8]) -> std::result::Result<ReadImage, ExampleError> {
    let fp = File::open(path_of(in_path)).map_err(|_| ExampleError)?;
    let mut png =
        Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).ok_or(ExampleError)?;
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            Png::destroy_read_struct(png, None, None);
            return Err(ExampleError);
        }
    };

    let body = |png: &mut Png, info: &mut Info| -> Result<ReadImage> {
        png.init_io_read(Box::new(fp));
        // option USER_LIMITS only keeps the compiled-in default limits; png_set_user_limits itself is not built
        png.read_info(info)?;
        drop_unsupported_ancillary(png, info, 0);
        // option READ_EXPAND, READ_STRIP_16_TO_8
        png.set_expand()?;
        png.set_strip_16()?;
        let passes = png.set_interlace_handling();
        png.read_update_info(info)?;
        let rowbytes = png.get_rowbytes(info);
        let height = png.get_image_height(info);
        let mut rows: Vec<Vec<u8>> = Vec::new();
        for _ in 0..height {
            rows.push(png.malloc(rowbytes)?);
        }
        for _ in 0..passes {
            let mut refs: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
            png.read_rows(Some(&mut refs), None, height)?;
        }
        png.read_end(Some(info))?;
        drop_unsupported_ancillary(png, info, 0);
        Ok(capture(png, info, &rows))
    };
    let r = body(&mut png, &mut info);
    Png::destroy_read_struct(png, Some(info), None);
    r.map_err(|_| ExampleError)
}

/// `encoder`: write a test pattern with the minimal write transforms (`i` = invert_mono, `p` = packing).
// C: contrib/pngminim/encoder (pnm2png.c built with the minimal libpng)
pub fn encoder(
    out_path: &[u8],
    width: u32,
    height: u32,
    color_type: i32,
    bit_depth: i32,
    xf: &str,
) -> std::result::Result<(), ExampleError> {
    let fp = File::create(path_of(out_path)).map_err(|_| ExampleError)?;
    let mut png =
        Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None).ok_or(ExampleError)?;
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            png.destroy_write_struct(None);
            return Err(ExampleError);
        }
    };

    let body = |png: &mut Png, info: &mut Info| -> Result<()> {
        png.init_io_write(Box::new(fp));
        png.set_IHDR(
            info,
            width,
            height,
            bit_depth,
            color_type,
            PNG_INTERLACE_NONE,
            PNG_COMPRESSION_TYPE_BASE as i32,
            PNG_FILTER_TYPE_BASE as i32,
        )?;
        if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
            let n = 1i32 << bit_depth.min(8);
            let mut palette = vec![Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
            for (i, c) in palette.iter_mut().enumerate().take(n as usize) {
                c.red = (i * 3) as u8;
                c.green = (i * 5) as u8;
                c.blue = (i * 7) as u8;
            }
            png.set_PLTE(info, &palette, n)?;
        }
        if bit_depth == 16 && color_type != PNG_COLOR_TYPE_PALETTE as i32 {
            // WRITE_16BIT is off in the minimal library: png_write_IHDR (called from png_write_info, after the signature
            // has been written) rejects 16-bit samples
            png.write_sig()?;
            let what = match color_type {
                0 => "grayscale",
                2 => "RGB",
                4 => "grayscale+alpha",
                _ => "RGBA",
            };
            return Err(png.error(format!("Invalid bit depth for {what} image")));
        }
        png.write_info(info)?;
        // WRITE_FILTER is off in the minimal library: every row is filter type none
        png.set_filter(PNG_FILTER_TYPE_BASE as i32, PNG_FILTER_NONE as i32)?;
        // ...but png_write_IHDR still leaves do_filter at PNG_ALL_FILTERS for 8/16-bit non-palette images, which selects
        // the Z_FILTERED zlib strategy for the (all filter none) rows
        if color_type != PNG_COLOR_TYPE_PALETTE as i32 && bit_depth >= 8 {
            png.set_compression_strategy(1);
        }
        // option WRITE_INVERT, WRITE_PACK
        if xf.contains('i') {
            png.set_invert_mono();
        }
        if xf.contains('p') {
            png.set_packing();
        }
        let stride = (width as usize).wrapping_mul(8).wrapping_add(16);
        for k in 0..height as usize {
            let row: Vec<u8> = (0..stride)
                .map(|j| ((k.wrapping_mul(131) + j * 17 + 7) & 0xff) as u8)
                .collect();
            png.write_row(&row)?;
        }
        png.write_end(Some(info))?;
        Ok(())
    };
    let r = body(&mut png, &mut info);
    png.destroy_write_struct(Some(&mut info));
    r.map_err(|_| ExampleError)
}

/// The background colour `readpng2_info_callback` extracts from bKGD, if any.
pub type Background = Option<(u8, u8, u8)>;

/// The progressive viewer's state, as `readpng2.c` keeps it in `mainprog_info`.
#[derive(Default)]
pub struct PreaderState {
    pub data: StreamData,
    pub bg: Option<(u8, u8, u8)>,
    pub passes: i32,
    /// width, bit depth, colour type, interlace type as `png_read_update_info` left them (the C program records
    /// these in its info callback, so a stream that never reaches IDAT leaves them zero)
    pub hdr: (u32, i32, i32, i32),
}

/// `preader`: progressive read the way `readpng2.c` sets it up (`display_exponent` 2.2), fed `chunk` bytes at a time.
/// The returned image carries the final rows; `bg` is the background colour `readpng2_info_callback` extracted.
// C: contrib/pngminim/preader (rpng2-x.c / readpng2.c built with the minimal libpng)
pub fn preader(
    in_path: &[u8],
    chunk: usize,
) -> std::result::Result<(ReadImage, Background), ExampleError> {
    let data = std::fs::read(path_of(in_path)).map_err(|_| ExampleError)?;
    if chunk == 0 {
        return Err(ExampleError);
    }
    let state = Rc::new(RefCell::new(PreaderState::default()));
    let mut png =
        Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).ok_or(ExampleError)?;
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            Png::destroy_read_struct(png, None, None);
            return Err(ExampleError);
        }
    };

    let s1 = state.clone();
    let info_cb: ProgInfoFn = Box::new(move |png: &mut Png, info: &mut Info| -> Result<()> {
        // readpng2_info_callback
        let ihdr = png.get_IHDR(info)?;
        let (color_type, bit_depth) = (ihdr.color_type, ihdr.bit_depth);
        let mut st = s1.borrow_mut();
        // only bKGD is enabled among the ancillary chunks (READ_bKGD); no tRNS, no gAMA
        drop_unsupported_ancillary(png, info, PNG_INFO_bKGD);

        // retrieve the background colour, if any (bKGD)
        if let Some(bk) = png.get_bKGD(info) {
            if bit_depth == 16 {
                st.bg = Some((
                    (bk.red >> 8) as u8,
                    (bk.green >> 8) as u8,
                    (bk.blue >> 8) as u8,
                ));
            } else if color_type == PNG_COLOR_TYPE_GRAY as i32 && bit_depth < 8 {
                let g = match bit_depth {
                    1 => {
                        if bk.gray != 0 {
                            255
                        } else {
                            0
                        }
                    }
                    2 => (bk.gray as u32 * 85) as u8,
                    _ => (bk.gray as u32 * 17) as u8,
                };
                st.bg = Some((g, g, g));
            } else {
                st.bg = Some((bk.red as u8, bk.green as u8, bk.blue as u8));
            }
        }

        // expand palette images to RGB, low-bit-depth grayscale images to 8 bits, transparency chunks to full alpha
        if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
            png.set_expand()?;
        }
        if color_type == PNG_COLOR_TYPE_GRAY as i32 && bit_depth < 8 {
            png.set_expand()?;
        }
        if png.get_valid(info, PNG_INFO_tRNS) != 0 {
            png.set_expand()?;
        }
        // option READ_STRIP_16_TO_8 (READ_SCALE_16_TO_8 is not enabled by the dfa)
        if bit_depth == 16 {
            png.set_strip_16()?;
        }
        // option READ_GRAY_TO_RGB
        if color_type == PNG_COLOR_TYPE_GRAY as i32
            || color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32
        {
            png.set_gray_to_rgb()?;
        }

        // option READ_GAMMA, display exponent 2.2; FLOATING_POINT is off so only the fixed point API exists, and READ_gAMA
        // is not enabled so the file gamma is never known (0.45455)
        png.set_gamma_fixed(220_000, 45_455)?;

        st.passes = png.set_interlace_handling();
        png.read_update_info(info)?;
        {
            let h = png.get_IHDR(info)?;
            st.hdr = (h.width, h.bit_depth, h.color_type, h.interlace_type);
        }

        st.data.height = ihdr.height;
        st.data.rowbytes = png.get_rowbytes(info);
        let rb = st.data.rowbytes;
        st.data.rows = (0..ihdr.height).map(|_| vec![0u8; rb + 1]).collect();
        Ok(())
    });
    let s2 = state.clone();
    let row_cb: ProgRowFn = Box::new(
        move |png: &mut Png, new_row: Option<&mut [u8]>, row_num: u32, _pass: i32| -> Result<()> {
            let mut st = s2.borrow_mut();
            if let Some(old_row) = st.data.rows.get_mut(row_num as usize) {
                png.progressive_combine_row(old_row, new_row.as_deref())?;
            }
            Ok(())
        },
    );
    let s3 = state.clone();
    let end_cb: ProgInfoFn = Box::new(move |_png: &mut Png, _info: &mut Info| -> Result<()> {
        s3.borrow_mut().data.finished = true;
        Ok(())
    });
    png.set_benign_errors(0); // no BENIGN_READ_ERRORS in the minimal library
    png.set_progressive_read_fn(0, Some(info_cb), Some(row_cb), Some(end_cb));

    let mut failed = false;
    for piece in data.chunks(chunk) {
        if png.process_data(&mut info, piece).is_err() {
            failed = true;
            break;
        }
    }
    let result = if failed {
        Err(ExampleError)
    } else {
        let st = state.borrow();
        info.valid &= PNG_INFO_PLTE | PNG_INFO_IDAT | PNG_INFO_bKGD;
        let mut im = capture(&png, &info, &st.data.rows);
        im.width = st.hdr.0;
        im.bit_depth = st.hdr.1;
        im.color_type = st.hdr.2;
        im.interlace_type = st.hdr.3;
        if st.data.rows.is_empty() {
            im.height = 0;
            im.rows.clear();
        }
        if st.data.finished {
            im.valid |= 0x8000_0000;
        }
        Ok((im, st.bg))
    };
    Png::destroy_read_struct(png, Some(info), None);
    result
}

/// Dump of a [`preader`] result: the common dump plus the background line.
pub fn preader_dump(im: &ReadImage, bg: Background) -> Vec<u8> {
    let mut v = match bg {
        Some((r, g, b)) => format!("bg={} {} {}\n", r, g, b),
        None => "bg=none\n".to_string(),
    }
    .into_bytes();
    v.extend_from_slice(&crate::example::dump_bytes(im));
    v
}
