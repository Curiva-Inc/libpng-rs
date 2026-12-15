//! The standard read tests: validate that a stored file reads back unchanged (sequential and progressive reader), and the
//! 'size' tests.
// C: pngvalid.c (standard_display .. perform_size_test)

use super::images::*;
use super::*;
use crate::common::png_row_in_interlace_pass;
use std::cell::RefCell;
use std::rc::Rc;

/// `standard_display`
pub struct StandardDisplay {
    pub ps: Pm,
    pub colour_type: u8,
    pub bit_depth: u8,
    pub red_sbit: u8,
    pub green_sbit: u8,
    pub blue_sbit: u8,
    pub alpha_sbit: u8,
    pub interlace_type: u8,
    pub filler: u8,
    pub id: u32,
    pub w: u32,
    pub h: u32,
    pub npasses: i32,
    pub pixel_size: u32,
    pub bit_width: u32,
    pub cb_row: usize,
    pub do_interlace: bool,
    pub littleendian: bool,
    pub is_transparent: bool,
    pub has_trns: bool,
    pub speed: bool,
    pub use_update_info: i32,
    pub transparent: [u16; 3],
    pub npalette: i32,
    pub palette: StorePalette,
}

/// `standard_display_init`
// C: pngvalid.c:standard_display_init
pub fn standard_display_init(
    ps: &Pm,
    id: u32,
    do_interlace: bool,
    use_update_info: i32,
) -> Result<StandardDisplay> {
    let colour_type = col_from_id(id);
    let bit_depth = depth_from_id(id);
    if !(1..=16).contains(&bit_depth) {
        return Err(internal_error(ps, "internal: bad bit depth"));
    }
    let sbit = if colour_type == 3 { 8 } else { bit_depth };
    let speed = ps.r().this.speed;
    Ok(StandardDisplay {
        ps: ps.clone(),
        colour_type,
        bit_depth,
        red_sbit: sbit,
        green_sbit: sbit,
        blue_sbit: sbit,
        alpha_sbit: sbit,
        interlace_type: interlace_from_id(id),
        filler: 0,
        id,
        w: 0,
        h: 0,
        npasses: 0,
        pixel_size: 0,
        bit_width: 0,
        cb_row: 0,
        do_interlace,
        littleendian: false,
        is_transparent: false,
        has_trns: false,
        speed,
        use_update_info,
        transparent: [0; 3],
        npalette: 0,
        palette: [PalEntry {
            red: 0xff,
            green: 0xff,
            blue: 0xff,
            alpha: 0xff,
        }; 256],
    })
}

/// `standard_palette_init`
// C: pngvalid.c:standard_palette_init
pub fn standard_palette_init(dp: &mut StandardDisplay) {
    let pal = store_current_palette(&mut dp.ps.m().this);
    dp.npalette = pal.as_ref().map(|p| p.len() as i32).unwrap_or(0);
    if let Some(palette) = pal {
        if dp.npalette > 0 {
            let n = dp.npalette as usize;
            dp.palette[..n].copy_from_slice(&palette[..n]);
            dp.is_transparent = palette.iter().any(|e| e.alpha < 255);
        }
    }
}

/// The `png_get_tRNS(pp, pi, &trans_alpha, &num, 0)` view: `(trans_alpha, num_trans)` when the call succeeds.
pub fn get_trns_alpha(pp: &Png, pi: &Info) -> Option<(Option<Vec<u8>>, i32)> {
    pp.get_tRNS(pi)
        .map(|t| (t.trans_alpha.map(|a| a.to_vec()), t.num_trans))
}

/// The `png_get_tRNS(pp, pi, 0, 0, &trans_color)` view (succeeds for non-palette images only).
pub fn get_trns_color(pp: &Png, pi: &Info) -> Option<Color16> {
    if pp.get_color_type(pi) as u32 == PNG_COLOR_TYPE_PALETTE as u32 {
        return None;
    }
    pp.get_tRNS(pi).map(|t| *t.trans_color)
}

/// `read_palette`: read the palette from the PNG file and convert it to store_palette format; returns whether there
/// is any transparency in the palette.
// C: pngvalid.c:read_palette
pub fn read_palette(
    palette: &mut StorePalette,
    npalette: &mut i32,
    pp: &mut Png,
    pi: &Info,
) -> Result<bool> {
    *npalette = -1;
    let plte: Option<(Vec<Color>, i32)> = pp.get_PLTE(pi).map(|(p, n)| (p.to_vec(), n));
    if let Some((pal, n)) = plte {
        *npalette = n;
        let mut i = *npalette;
        if i <= 0 || i > 256 {
            return Err(pp.error("validate: invalid PLTE count"));
        }
        while {
            i -= 1;
            i >= 0
        } {
            palette[i as usize].red = pal[i as usize].red;
            palette[i as usize].green = pal[i as usize].green;
            palette[i as usize].blue = pal[i as usize].blue;
        }
        for e in palette[*npalette as usize..].iter_mut() {
            *e = PalEntry {
                red: 126,
                green: 126,
                blue: 126,
                alpha: 126,
            };
        }
    } else {
        if *npalette != -1 {
            return Err(pp.error("validate: invalid PLTE result"));
        }
        *npalette = 0;
        for e in palette.iter_mut() {
            *e = PalEntry {
                red: 113,
                green: 113,
                blue: 113,
                alpha: 113,
            };
        }
    }

    let mut trans_alpha: Option<Vec<u8>> = None;
    let mut num: i32 = 2;
    let got = get_trns_alpha(pp, pi);
    let mut ok = false;
    if let Some((ta, n)) = got {
        trans_alpha = ta;
        num = n;
        if (trans_alpha.is_some() || num != 1) && !(trans_alpha.is_some() && num == 0) {
            ok = true;
        }
    }
    if ok {
        if trans_alpha.is_none() || num <= 0 || num > 256 || num > *npalette {
            return Err(pp.error("validate: unexpected png_get_tRNS (palette) result"));
        }
        let ta = trans_alpha.unwrap();
        let mut i = 0usize;
        while (i as i32) < num {
            palette[i].alpha = ta[i];
            i += 1;
        }
        num = *npalette;
        while (i as i32) < num {
            palette[i].alpha = 255;
            i += 1;
        }
        while i < 256 {
            palette[i].alpha = 33;
            i += 1;
        }
        Ok(true)
    } else {
        let mut i = 0usize;
        num = *npalette;
        while (i as i32) < num {
            palette[i].alpha = 255;
            i += 1;
        }
        while i < 256 {
            palette[i].alpha = 55;
            i += 1;
        }
        Ok(false)
    }
}

/// `standard_palette_validate`
// C: pngvalid.c:standard_palette_validate
pub fn standard_palette_validate(dp: &mut StandardDisplay, pp: &mut Png, pi: &Info) -> Result<()> {
    let mut npalette = 0;
    let mut palette = [PalEntry::default(); 256];
    if read_palette(&mut palette, &mut npalette, pp, pi)? != dp.is_transparent {
        return Err(pp.error("validate: palette transparency changed"));
    }
    if npalette != dp.npalette {
        let msg = trunc(
            format!(
                "validate: palette size changed: {} -> {}",
                dp.npalette, npalette
            ),
            64,
        );
        return Err(pp.error(msg));
    }
    let mut i = npalette;
    loop {
        i -= 1;
        if i < 0 {
            break;
        }
        let (a, b) = (palette[i as usize], dp.palette[i as usize]);
        if a.red != b.red || a.green != b.green || a.blue != b.blue || a.alpha != b.alpha {
            return Err(pp.error("validate: PLTE or tRNS chunk changed"));
        }
    }
    Ok(())
}

/// `standard_info_part1`
// C: pngvalid.c:standard_info_part1
pub fn standard_info_part1(dp: &mut StandardDisplay, pp: &mut Png, pi: &mut Info) -> Result<()> {
    if pp.get_bit_depth(pi) != dp.bit_depth {
        return Err(pp.error("validate: bit depth changed"));
    }
    if pp.get_color_type(pi) != dp.colour_type {
        return Err(pp.error("validate: color type changed"));
    }
    if pp.get_filter_type(pi) != PNG_FILTER_TYPE_BASE {
        return Err(pp.error("validate: filter type changed"));
    }
    if pp.get_interlace_type(pi) != dp.interlace_type {
        return Err(pp.error("validate: interlacing changed"));
    }
    if pp.get_compression_type(pi) != PNG_COMPRESSION_TYPE_BASE {
        return Err(pp.error("validate: compression type changed"));
    }

    dp.w = pp.get_image_width(pi);
    if dp.w != standard_width(dp.id) {
        return Err(pp.error("validate: image width changed"));
    }
    dp.h = pp.get_image_height(pi);
    if dp.h != standard_height(pp, dp.id)? {
        return Err(pp.error("validate: image height changed"));
    }

    // Record (but don't check at present) the input sBIT according to the colour type information.
    if let Some(sbit) = pp.get_sBIT(pi).copied() {
        let mut invalid = false;
        if dp.colour_type as u32 & PNG_COLOR_MASK_COLOR as u32 != 0 {
            if sbit.red == 0 || sbit.red > dp.bit_depth {
                invalid = true;
            } else {
                dp.red_sbit = sbit.red;
            }
            if sbit.green == 0 || sbit.green > dp.bit_depth {
                invalid = true;
            } else {
                dp.green_sbit = sbit.green;
            }
            if sbit.blue == 0 || sbit.blue > dp.bit_depth {
                invalid = true;
            } else {
                dp.blue_sbit = sbit.blue;
            }
        } else if sbit.gray == 0 || sbit.gray > dp.bit_depth {
            invalid = true;
        } else {
            dp.red_sbit = sbit.gray;
            dp.green_sbit = sbit.gray;
            dp.blue_sbit = sbit.gray;
        }
        if dp.colour_type as u32 & PNG_COLOR_MASK_ALPHA as u32 != 0 {
            if sbit.alpha == 0 || sbit.alpha > dp.bit_depth {
                invalid = true;
            } else {
                dp.alpha_sbit = sbit.alpha;
            }
        }
        if invalid {
            return Err(pp.error("validate: sBIT value out of range"));
        }
    }

    if pp.get_rowbytes(pi) != standard_rowsize(pp, dp.id)? as usize {
        return Err(pp.error("validate: row size changed"));
    }

    standard_palette_validate(dp, pp, pi)?;

    if let Some(tc) = get_trns_color(pp, pi) {
        match dp.colour_type {
            0 => {
                dp.transparent = [tc.gray, tc.gray, tc.gray];
                dp.has_trns = true;
            }
            2 => {
                dp.transparent = [tc.red, tc.green, tc.blue];
                dp.has_trns = true;
            }
            3 => return Err(pp.error("validate: unexpected png_get_tRNS result")),
            _ => return Err(pp.error("validate: invalid tRNS chunk with alpha image")),
        }
    }

    dp.npasses = npasses_from_interlace_type(pp, dp.interlace_type as i32)?;
    if !dp.do_interlace && dp.npasses != pp.set_interlace_handling() {
        return Err(pp.error("validate: file changed interlace type"));
    }
    Ok(())
}

/// `standard_info_part2`
// C: pngvalid.c:standard_info_part2
pub fn standard_info_part2(
    dp: &mut StandardDisplay,
    pp: &mut Png,
    pi: &Info,
    n_images: i32,
) -> Result<()> {
    {
        let mut ct = pp.get_color_type(pi);
        let bd = pp.get_bit_depth(pi);
        if bd >= 8
            && (ct as u32 == PNG_COLOR_TYPE_RGB as u32 || ct as u32 == PNG_COLOR_TYPE_GRAY as u32)
            && dp.filler != 0
        {
            ct |= 4;
        }
        dp.pixel_size = bit_size(pp, ct, bd)?;
    }
    dp.bit_width = pp.get_image_width(pi).wrapping_mul(dp.pixel_size);
    dp.cb_row = pp.get_rowbytes(pi);

    if dp.cb_row != dp.bit_width.div_ceil(8) as usize {
        return Err(pp.error("bad png_get_rowbytes calculation"));
    }

    let r = store_ensure_image(&mut dp.ps.m().this, true, n_images, dp.cb_row, dp.h);
    thr(pp, r)
}

/// `standard_info_imp`
// C: pngvalid.c:standard_info_imp
pub fn standard_info_imp(
    dp: &mut StandardDisplay,
    pp: &mut Png,
    pi: &mut Info,
    n_images: i32,
) -> Result<()> {
    standard_info_part1(dp, pp, pi)?;
    if dp.use_update_info != 0 {
        let mut i = dp.use_update_info;
        while i > 0 {
            i -= 1;
            pp.read_update_info(pi)?;
        }
    } else {
        pp.start_read_image()?;
    }
    standard_info_part2(dp, pp, pi, n_images)
}

/// The image row offset and the row length, with the C `store_image_row` errors raised on `pp`.
pub fn image_row_off(pm: &Pm, pp: &mut Png, n_image: i32, y: u32) -> Result<(usize, usize)> {
    let r = {
        let m = pm.r();
        store_image_row(&m.this, n_image as usize, y).map(|o| (o, m.this.cb_row))
    };
    thr(pp, r)
}

/// Copy of an image row.
pub fn image_row_copy(pm: &Pm, off: usize, cb: usize) -> Vec<u8> {
    pm.r().this.image[off..off + cb].to_vec()
}

/// Write back an image row.
pub fn image_row_store(pm: &Pm, off: usize, data: &[u8]) {
    pm.m().this.image[off..off + data.len()].copy_from_slice(data);
}

/// `progressive_row`
// C: pngvalid.c:progressive_row
pub fn progressive_row(
    dp: &StandardDisplay,
    pp: &mut Png,
    new_row: Option<&mut [u8]>,
    y: u32,
    pass: i32,
) -> Result<()> {
    let mut y = y;
    if let Some(new_row) = new_row {
        if dp.do_interlace && dp.interlace_type as i32 == PNG_INTERLACE_ADAM7 {
            if y != pp.get_current_row_number() {
                return Err(pp.error("png_get_current_row_number is broken"));
            }
            if pass != pp.get_current_pass_number() as i32 {
                return Err(pp.error("png_get_current_pass_number is broken"));
            }
            y = png_pass_rows_from(y, pass as u32);
        }

        if y >= dp.h {
            return Err(pp.error("invalid y to progressive row callback"));
        }

        let (off, cb) = image_row_off(&dp.ps, pp, 0, y)?;
        let mut row = image_row_copy(&dp.ps, off, cb);

        if dp.do_interlace {
            if dp.interlace_type as i32 == PNG_INTERLACE_ADAM7 {
                deinterlace_row(
                    &mut row,
                    new_row,
                    dp.pixel_size,
                    dp.w,
                    pass as u32,
                    dp.littleendian,
                );
            } else {
                row_copy(&mut row, new_row, dp.pixel_size * dp.w, dp.littleendian);
            }
        } else {
            pp.progressive_combine_row(&mut row, Some(new_row))?;
        }
        image_row_store(&dp.ps, off, &row);
    } else if dp.interlace_type as i32 == PNG_INTERLACE_ADAM7
        && png_row_in_interlace_pass(y, pass as u32)
        && png_pass_cols(dp.w, pass as u32) > 0
    {
        return Err(pp.error("missing row in progressive de-interlacing"));
    }
    Ok(())
}

/// `PNG_ROW_FROM_PASS_ROW`
fn png_pass_rows_from(y_in: u32, pass: u32) -> u32 {
    (y_in << png_pass_row_shift(pass)) + png_pass_start_row(pass)
}

/// `sequential_row`
// C: pngvalid.c:sequential_row
pub fn sequential_row(
    dp: &mut StandardDisplay,
    pp: &mut Png,
    pi: &mut Info,
    i_image: i32,
    i_display: i32,
) -> Result<()> {
    let npasses = dp.npasses;
    let do_interlace = dp.do_interlace && dp.interlace_type as i32 == PNG_INTERLACE_ADAM7;
    let height = standard_height(pp, dp.id)?;
    let width = standard_width(dp.id);
    let ps = dp.ps.clone();

    for pass in 0..npasses {
        let w_pass = png_pass_cols(width, pass as u32);
        for y in 0..height {
            if do_interlace {
                if w_pass > 0 && png_row_in_interlace_pass(y, pass as u32) {
                    let mut row = [0xc5u8; STANDARD_ROWMAX];
                    let mut display = [0x5cu8; STANDARD_ROWMAX];
                    pp.read_row(Some(&mut row), Some(&mut display))?;
                    if i_image >= 0 {
                        let (off, cb) = image_row_off(&ps, pp, i_image, y)?;
                        let mut r = image_row_copy(&ps, off, cb);
                        deinterlace_row(
                            &mut r,
                            &row,
                            dp.pixel_size,
                            dp.w,
                            pass as u32,
                            dp.littleendian,
                        );
                        image_row_store(&ps, off, &r);
                    }
                    if i_display >= 0 {
                        let (off, cb) = image_row_off(&ps, pp, i_display, y)?;
                        let mut r = image_row_copy(&ps, off, cb);
                        deinterlace_row(
                            &mut r,
                            &display,
                            dp.pixel_size,
                            dp.w,
                            pass as u32,
                            dp.littleendian,
                        );
                        image_row_store(&ps, off, &r);
                    }
                }
            } else {
                let mut a: Option<(usize, Vec<u8>)> = None;
                let mut b: Option<(usize, Vec<u8>)> = None;
                if i_image >= 0 {
                    let (off, cb) = image_row_off(&ps, pp, i_image, y)?;
                    a = Some((off, image_row_copy(&ps, off, cb)));
                }
                if i_display >= 0 {
                    let (off, cb) = image_row_off(&ps, pp, i_display, y)?;
                    b = Some((off, image_row_copy(&ps, off, cb)));
                }
                pp.read_row(
                    a.as_mut().map(|x| &mut x.1[..]),
                    b.as_mut().map(|x| &mut x.1[..]),
                )?;
                if let Some((off, d)) = a {
                    image_row_store(&ps, off, &d);
                }
                if let Some((off, d)) = b {
                    image_row_store(&ps, off, &d);
                }
            }
        }
    }

    pp.read_end(Some(pi))
}

/// `standard_check_text`
// C: pngvalid.c:standard_check_text
pub fn standard_check_text(pp: &mut Png, tp: &Text, keyword: &str, text: &str) -> Result<()> {
    let mut msg = String::from("text: ");
    msg.push_str(keyword);
    msg.push_str(": ");
    let ok = msg.len();

    if tp.compression != PNG_TEXT_COMPRESSION_zTXt {
        msg.push_str(&format!(
            "compression [{}->{}], ",
            PNG_TEXT_COMPRESSION_zTXt, tp.compression
        ));
    }

    if tp.key.as_slice() != keyword.as_bytes() {
        msg.push_str("keyword \"");
        msg.push_str(&String::from_utf8_lossy(&tp.key));
        msg.push_str("\", ");
    }

    match &tp.text {
        None => msg.push_str("text lost, "),
        Some(t) => {
            if tp.text_length != text.len() {
                msg.push_str(&format!(
                    "text length changed[{}->{}], ",
                    text.len(),
                    tp.text_length
                ));
            }
            if t.as_slice() != text.as_bytes() {
                msg.push_str("text becomes \"");
                msg.push_str(&String::from_utf8_lossy(t));
                msg.push_str("\" (was \"");
                msg.push_str(text);
                msg.push_str("\"), ");
            }
        }
    }

    if tp.itxt_length != 0 {
        msg.push_str("iTXt length set, ");
    }
    if let Some(l) = &tp.lang {
        msg.push_str("iTXt language \"");
        msg.push_str(&String::from_utf8_lossy(l));
        msg.push_str("\", ");
    }
    if let Some(l) = &tp.lang_key {
        msg.push_str("iTXt keyword \"");
        msg.push_str(&String::from_utf8_lossy(l));
        msg.push_str("\", ");
    }

    if msg.len() > ok {
        msg.truncate(msg.len() - 2);
        let msg = trunc(msg, 1024);
        return Err(pp.error(msg));
    }
    Ok(())
}

/// `standard_text_validate`
// C: pngvalid.c:standard_text_validate
pub fn standard_text_validate(
    dp: &StandardDisplay,
    pp: &mut Png,
    pi: &Info,
    check_end: bool,
) -> Result<()> {
    let tp: Vec<Text> = pp.get_text(pi).to_vec();
    let num_text = tp.len();
    if num_text == 2 {
        let name = {
            let m = dp.ps.r();
            m.this
                .current
                .map(|c| m.this.saved[c].name.clone())
                .unwrap_or_default()
        };
        standard_check_text(pp, &tp[0], "image name", &name)?;
        if check_end {
            standard_check_text(pp, &tp[1], "end marker", "end")?;
        }
        Ok(())
    } else {
        let msg = format!("expected two text items, got {}", num_text);
        Err(pp.error(msg))
    }
}

/// `standard_row_validate`
// C: pngvalid.c:standard_row_validate
pub fn standard_row_validate(
    dp: &StandardDisplay,
    pp: &mut Png,
    i_image: i32,
    i_display: i32,
    y: u32,
) -> Result<()> {
    let mut std = [178u8; STANDARD_ROWMAX];
    standard_row(pp, &mut std, dp.id, y)?;

    if i_image >= 0 {
        let (off, cb) = image_row_off(&dp.ps, pp, i_image, y)?;
        let row = image_row_copy(&dp.ps, off, cb);
        let wh = pixel_cmp(&std, &row, dp.bit_width);
        if wh != 0 {
            let w = (wh - 1) as usize;
            let msg = trunc(
                format!(
                    "PNG image row[{}][{}] changed from {:02x} to {:02x}",
                    y,
                    wh - 1,
                    std[w],
                    row[w]
                ),
                64,
            );
            return Err(pp.error(msg));
        }
    }

    if i_display >= 0 {
        let (off, cb) = image_row_off(&dp.ps, pp, i_display, y)?;
        let row = image_row_copy(&dp.ps, off, cb);
        let wh = pixel_cmp(&std, &row, dp.bit_width);
        if wh != 0 {
            let w = (wh - 1) as usize;
            let msg = trunc(
                format!(
                    "display row[{}][{}] changed from {:02x} to {:02x}",
                    y,
                    wh - 1,
                    std[w],
                    row[w]
                ),
                64,
            );
            return Err(pp.error(msg));
        }
    }
    Ok(())
}

/// `standard_image_validate`
// C: pngvalid.c:standard_image_validate
pub fn standard_image_validate(
    dp: &StandardDisplay,
    pp: &mut Png,
    i_image: i32,
    i_display: i32,
) -> Result<()> {
    if i_image >= 0 {
        let r = store_image_check(&dp.ps.r().this, i_image as usize);
        thr(pp, r)?;
    }
    if i_display >= 0 {
        let r = store_image_check(&dp.ps.r().this, i_display as usize);
        thr(pp, r)?;
    }
    for y in 0..dp.h {
        standard_row_validate(dp, pp, i_image, i_display, y)?;
    }
    dp.ps.m().this.validated = true;
    Ok(())
}

/// `standard_test`: a single test run checking the standard image to ensure it is not damaged.
// C: pngvalid.c:standard_test
pub fn standard_test(ps: &Pm, id: u32, do_interlace: bool, use_update_info: i32) {
    let mut slot: Option<Rh> = None;
    if let Ok(d) = standard_display_init(ps, id, do_interlace, use_update_info) {
        let _ = standard_test_body(d, &mut slot);
    }
    store_read_reset(ps, slot.take());
}

fn standard_test_body(d: StandardDisplay, slot: &mut Option<Rh>) -> Result<()> {
    let ps = d.ps.clone();
    let (progressive, speed) = {
        let m = ps.r();
        (m.this.progressive, m.this.speed)
    };
    let name = if d.do_interlace {
        if progressive {
            "pngvalid progressive deinterlacer"
        } else {
            "pngvalid sequential deinterlacer"
        }
    } else if progressive {
        "progressive reader"
    } else {
        "sequential reader"
    };
    let id = d.id;
    *slot = Some(set_store_for_read(&ps, id, name, false)?);
    let Rh { pp, pi } = slot.as_mut().unwrap();

    let dpc = Rc::new(RefCell::new(d));
    standard_palette_init(&mut dpc.borrow_mut());

    if progressive {
        let (d1, d2, d3) = (dpc.clone(), dpc.clone(), dpc.clone());
        pp.set_progressive_read_fn(
            0,
            Some(Box::new(move |p: &mut Png, i: &mut Info| {
                // C: standard_info
                standard_info_imp(&mut d1.borrow_mut(), p, i, 1)
            })),
            Some(Box::new(
                move |p: &mut Png, row: Option<&mut [u8]>, y: u32, pass: i32| {
                    progressive_row(&d2.borrow(), p, row, y, pass)
                },
            )),
            Some(Box::new(move |p: &mut Png, i: &mut Info| {
                // C: standard_end
                let d = d3.borrow();
                standard_text_validate(&d, p, i, true)?;
                standard_image_validate(&d, p, 0, -1)
            })),
        );
        store_progressive_read(&ps, pp, pi)?;
    } else {
        pp.read_info(pi)?;
        let mut d = dpc.borrow_mut();
        standard_info_imp(&mut d, pp, pi, 2)?;
        sequential_row(&mut d, pp, pi, 0, 1)?;
        if !d.speed {
            standard_text_validate(&d, pp, pi, true)?;
            standard_image_validate(&d, pp, 0, 1)?;
        } else {
            ps.m().this.validated = true;
        }
    }
    let _ = speed;

    if !ps.r().this.validated {
        return Err(pp.error("image read failed silently"));
    }
    Ok(())
}

/// `test_standard`
// C: pngvalid.c:test_standard
pub fn test_standard(pm: &Pm, colour_type: u8, bdlo: i32, bdhi: i32) -> bool {
    let mut bdlo = bdlo;
    while bdlo <= bdhi {
        for interlace_type in PNG_INTERLACE_NONE..PNG_INTERLACE_LAST {
            let uui = pm.r().use_update_info;
            standard_test(
                pm,
                fileid(
                    colour_type as u32,
                    depth(bdlo) as u32,
                    0,
                    interlace_type as u32,
                    0,
                    0,
                    0,
                ),
                false,
                uui,
            );
            if fail(pm) {
                return false;
            }
        }
        bdlo += 1;
    }
    true
}

/// `perform_standard_test`
// C: pngvalid.c:perform_standard_test
pub fn perform_standard_test(pm: &Pm) {
    if !test_standard(pm, 0, 0, READ_BDHI) {
        return;
    }
    if !test_standard(pm, 2, 3, READ_BDHI) {
        return;
    }
    if !test_standard(pm, 3, 0, 3) {
        return;
    }
    if !test_standard(pm, 4, 3, READ_BDHI) {
        return;
    }
    if !test_standard(pm, 6, 3, READ_BDHI) {}
}

/// `test_size`
// C: pngvalid.c:test_size
pub fn test_size(pm: &Pm, colour_type: u8, bdlo: i32, bdhi: i32) -> bool {
    const HINC: [u32; 5] = [1, 3, 11, 1, 5];
    const WINC: [u32; 5] = [1, 9, 5, 7, 1];
    let save_bdlo = bdlo;
    let uui = pm.r().use_update_info;
    let ct = colour_type as u32;

    let mut bdlo = bdlo;
    while bdlo <= bdhi {
        let d = depth(bdlo) as u32;
        let mut h = 1;
        while h <= 16 {
            let mut w = 1;
            while w <= 16 {
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_NONE as u32, w, h, 0),
                    false,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_NONE as u32, w, h, 1),
                    false,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_NONE as u32, w, h, 0),
                    true,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_ADAM7 as u32, w, h, 1),
                    true,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                w += WINC[bdlo as usize];
            }
            h += HINC[bdlo as usize];
        }
        bdlo += 1;
    }

    bdlo = save_bdlo;
    while bdlo <= bdhi {
        let d = depth(bdlo) as u32;
        let mut h = 1;
        while h <= 16 {
            let mut w = 1;
            while w <= 16 {
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_ADAM7 as u32, w, h, 1),
                    false,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_ADAM7 as u32, w, h, 0),
                    true,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                standard_test(
                    pm,
                    fileid(ct, d, 0, PNG_INTERLACE_ADAM7 as u32, w, h, 0),
                    false,
                    uui,
                );
                if fail(pm) {
                    return false;
                }
                w += WINC[bdlo as usize];
            }
            h += HINC[bdlo as usize];
        }
        bdlo += 1;
    }
    true
}

/// `perform_size_test`
// C: pngvalid.c:perform_size_test
pub fn perform_size_test(pm: &Pm) {
    if !test_size(pm, 0, 0, READ_BDHI) {
        return;
    }
    if !test_size(pm, 2, 3, READ_BDHI) {
        return;
    }
    if !test_size(pm, 4, 3, READ_BDHI) {
        return;
    }
    if !test_size(pm, 6, 3, READ_BDHI) {}
}
