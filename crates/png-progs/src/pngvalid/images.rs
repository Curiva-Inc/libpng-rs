//! Standard PNG files: palette, transform images, size images, error and formatting tests.
// C: pngvalid.c (STANDARD PNG FILES .. perform_formatting_test)

use super::*;
use crate::common::png_row_in_interlace_pass;

pub const TRANSFORM_WIDTH: u32 = 128;
pub const TRANSFORM_ROWMAX: usize = (TRANSFORM_WIDTH * 8) as usize;
pub const SIZE_ROWMAX: usize = 16 * 8;
pub const STANDARD_ROWMAX: usize = TRANSFORM_ROWMAX;
pub const SIZE_HEIGHTMAX: usize = 16;
pub const TRANSFORM_HEIGHTMAX: usize = 2048;

/// `make_standard_palette`: a random palette (filled in on the store, which must be open for write).
// C: pngvalid.c:make_standard_palette
pub fn make_standard_palette(ps: &mut Store, npalette: usize, do_trns: bool) -> R<Vec<PalEntry>> {
    let mut values = [[0u8; 4]; 256];
    let mut i = 0usize;
    while i < 8 {
        values[i][1] = if i & 1 != 0 { 255 } else { 0 };
        values[i][2] = if i & 2 != 0 { 255 } else { 0 };
        values[i][3] = if i & 4 != 0 { 255 } else { 0 };
        i += 1;
    }
    {
        let mut j = 0usize;
        let mut random_bytes = [0u8; 4];
        let mut need = [1u8; 256];
        need[0] = 0;
        need[255] = 0;
        while i < 70 {
            if j == 0 {
                palette_seed_bytes(&mut random_bytes);
                j = 4;
            }
            j -= 1;
            let b = random_bytes[j];
            if need[b as usize] != 0 {
                values[i][1] = b;
                values[i][2] = b;
                values[i][3] = b;
                i += 1;
            }
        }
    }
    while i < 256 {
        let mut v = [0u8; 4];
        palette_seed_bytes(&mut v);
        values[i] = v;
        i += 1;
    }
    let mut selector = [0u8; 4];
    palette_seed_bytes(&mut selector);
    if do_trns {
        for i in 0..256 {
            values[i][0] = (i as u8) ^ selector[0];
        }
    } else {
        for v in values.iter_mut() {
            v[0] = 255;
        }
    }
    store_write_palette(ps, npalette)?;
    for i in 0..npalette {
        let v = values[i ^ selector[1] as usize];
        ps.palette[i] = PalEntry {
            alpha: v[0],
            red: v[1],
            green: v[2],
            blue: v[3],
        };
    }
    Ok(ps.palette.clone())
}

/// `init_standard_palette`: a standard palette on a write stream (and the tRNS chunk if `do_trns`).
// C: pngvalid.c:init_standard_palette
pub fn init_standard_palette(
    pm: &Pm,
    pp: &mut Png,
    pi: &mut Info,
    npalette: usize,
    do_trns: bool,
) -> Result<()> {
    let r = make_standard_palette(&mut pm.m().this, npalette, do_trns);
    let ppal = thr(pp, r)?;
    {
        let mut palette = [Color {
            red: 42,
            green: 42,
            blue: 42,
        }; 256];
        for i in 0..npalette {
            palette[i] = Color {
                red: ppal[i].red,
                green: ppal[i].green,
                blue: ppal[i].blue,
            };
        }
        pp.set_PLTE(pi, &palette, npalette as i32)?;
    }
    if do_trns {
        let mut trns = [24u8; 256];
        let mut j = 0usize;
        for i in 0..npalette {
            trns[i] = ppal[i].alpha;
            if trns[i] < 255 {
                j = i + 1;
            }
        }
        if j > 0 {
            pp.set_tRNS(pi, Some(&trns), j as i32, None)?;
        }
    }
    Ok(())
}

/// `set_random_tRNS`
// C: pngvalid.c:set_random_tRNS
pub fn set_random_trns(pp: &mut Png, pi: &mut Info, colour_type: u8, bit_depth: i32) -> Result<()> {
    let mask = ((1u32 << bit_depth) - 1) as u16;
    // R8(tRNS): the 10 bytes of a png_color_16 are randomized (this advances the generator identically)
    let mut raw = [0u8; 10];
    randomize_bytes(&mut raw);
    let mut t = Color16 {
        index: raw[0],
        red: u16::from_le_bytes([raw[2], raw[3]]),
        green: u16::from_le_bytes([raw[4], raw[5]]),
        blue: u16::from_le_bytes([raw[6], raw[7]]),
        gray: u16::from_le_bytes([raw[8], raw[9]]),
    };
    if colour_type & 2 != 0 {
        if bit_depth == 8 {
            t.red = random_u16();
            t.green = random_u16();
            t.blue = t.red ^ t.green;
            t.red &= mask;
            t.green &= mask;
            t.blue &= mask;
        } else {
            t.red = random_u16();
            t.green = t.red.wrapping_mul(257);
            t.blue = t.green.wrapping_mul(17);
        }
    } else {
        t.gray = random_u16();
        t.gray &= mask;
    }
    pp.set_tRNS(pi, None, 0, Some(&t))
}

/// `npasses_from_interlace_type`
// C: pngvalid.c:npasses_from_interlace_type
pub fn npasses_from_interlace_type(pp: &mut Png, interlace_type: i32) -> Result<i32> {
    match interlace_type {
        PNG_INTERLACE_NONE => Ok(1),
        PNG_INTERLACE_ADAM7 => Ok(PNG_INTERLACE_ADAM7_PASSES),
        _ => Err(pp.error("invalid interlace type")),
    }
}

/// `bit_size`
// C: pngvalid.c:bit_size
pub fn bit_size(pp: &mut Png, colour_type: u8, bit_depth: u8) -> Result<u32> {
    match colour_type {
        0 => Ok(bit_depth as u32),
        2 => Ok(3 * bit_depth as u32),
        3 => Ok(bit_depth as u32),
        4 => Ok(2 * bit_depth as u32),
        6 => Ok(4 * bit_depth as u32),
        _ => Err(pp.error("invalid color type")),
    }
}

// C: pngvalid.c:transform_rowsize
pub fn transform_rowsize(pp: &mut Png, colour_type: u8, bit_depth: u8) -> Result<usize> {
    Ok((TRANSFORM_WIDTH * bit_size(pp, colour_type, bit_depth)? / 8) as usize)
}

/// `transform_width` (a constant)
pub fn transform_width() -> u32 {
    TRANSFORM_WIDTH
}

// C: pngvalid.c:transform_height
pub fn transform_height(pp: &mut Png, colour_type: u8, bit_depth: u8) -> Result<u32> {
    Ok(match bit_size(pp, colour_type, bit_depth)? {
        1 | 2 | 4 => 1,
        8 => 2,
        16 => 512,
        24 | 32 => 512,
        48 | 64 => 2048,
        _ => 0,
    })
}

// C: pngvalid.c:standard_width
pub fn standard_width(id: u32) -> u32 {
    let width = width_from_id(id);
    if width == 0 {
        transform_width()
    } else {
        width
    }
}

// C: pngvalid.c:standard_height
pub fn standard_height(pp: &mut Png, id: u32) -> Result<u32> {
    let height = height_from_id(id);
    if height == 0 {
        transform_height(pp, col_from_id(id), depth_from_id(id))
    } else {
        Ok(height)
    }
}

// C: pngvalid.c:standard_rowsize
pub fn standard_rowsize(pp: &mut Png, id: u32) -> Result<u32> {
    let mut width = standard_width(id);
    width *= bit_size(pp, col_from_id(id), depth_from_id(id))?;
    Ok(width.div_ceil(8))
}

/// `transform_row`
// C: pngvalid.c:transform_row
pub fn transform_row(
    pp: &mut Png,
    buffer: &mut [u8],
    colour_type: u8,
    bit_depth: u8,
    y: u32,
) -> Result<()> {
    let mut v: u32 = y << 7;
    let mut i = 0usize;
    match bit_size(pp, colour_type, bit_depth)? {
        1 => {
            while i < 128 / 8 {
                buffer[i] = (v & 0xff) as u8;
                v = v.wrapping_add(17);
                i += 1;
            }
            return Ok(());
        }
        2 => {
            while i < 128 / 4 {
                buffer[i] = (v & 0xff) as u8;
                v = v.wrapping_add(33);
                i += 1;
            }
            return Ok(());
        }
        4 => {
            while i < 128 / 2 {
                buffer[i] = (v & 0xff) as u8;
                v = v.wrapping_add(65);
                i += 1;
            }
            return Ok(());
        }
        8 => {
            while i < 128 {
                buffer[i] = (v & 0xff) as u8;
                v = v.wrapping_add(1);
                i += 1;
            }
            return Ok(());
        }
        16 => {
            while i < 128 {
                buffer[2 * i] = ((v >> 8) & 0xff) as u8;
                buffer[2 * i + 1] = (v & 0xff) as u8;
                v = v.wrapping_add(1);
                i += 1;
            }
            return Ok(());
        }
        24 => {
            while i < 128 {
                buffer[3 * i] = ((v >> 8) & 0xff) as u8;
                buffer[3 * i + 1] = (v & 0xff) as u8;
                buffer[3 * i + 2] = (((v >> 8) ^ v) & 0xff) as u8;
                v = v.wrapping_add(1);
                i += 1;
            }
            return Ok(());
        }
        32 => {
            while i < 128 {
                buffer[4 * i] = ((v >> 8) & 0xff) as u8;
                buffer[4 * i + 1] = (v & 0xff) as u8;
                buffer[4 * i + 2] = ((v >> 8) & 0xff) as u8;
                buffer[4 * i + 3] = (v & 0xff) as u8;
                v = v.wrapping_add(1);
                i += 1;
            }
            return Ok(());
        }
        48 => {
            while i < 128 {
                let mut t = v;
                v = v.wrapping_add(1);
                buffer[6 * i] = ((t >> 8) & 0xff) as u8;
                buffer[6 * i + 1] = (t & 0xff) as u8;
                t = t.wrapping_mul(257);
                buffer[6 * i + 2] = ((t >> 8) & 0xff) as u8;
                buffer[6 * i + 3] = (t & 0xff) as u8;
                t = t.wrapping_mul(17);
                buffer[6 * i + 4] = ((t >> 8) & 0xff) as u8;
                buffer[6 * i + 5] = (t & 0xff) as u8;
                i += 1;
            }
            return Ok(());
        }
        64 => {
            while i < 128 {
                let mut t = v;
                v = v.wrapping_add(1);
                buffer[8 * i] = ((t >> 8) & 0xff) as u8;
                buffer[8 * i + 1] = (t & 0xff) as u8;
                buffer[8 * i + 4] = ((t >> 8) & 0xff) as u8;
                buffer[8 * i + 5] = (t & 0xff) as u8;
                t = t.wrapping_mul(257);
                buffer[8 * i + 2] = ((t >> 8) & 0xff) as u8;
                buffer[8 * i + 3] = (t & 0xff) as u8;
                buffer[8 * i + 6] = ((t >> 8) & 0xff) as u8;
                buffer[8 * i + 7] = (t & 0xff) as u8;
                i += 1;
            }
            return Ok(());
        }
        _ => {}
    }
    Err(pp.error("internal error"))
}

/// `DEPTH`
pub fn depth(bd: i32) -> u8 {
    (1u32 << bd) as u8
}

/// `choose_random_filter`
// C: pngvalid.c:choose_random_filter
pub fn choose_random_filter(pp: &mut Png, start: bool) -> Result<()> {
    let mut filters = PNG_ALL_FILTERS & random_mod(256);
    if filters != 0 {
        if start && filters < PNG_FILTER_UP {
            filters |= PNG_FILTER_UP;
        }
        pp.set_filter(0, filters as i32)?;
    }
    Ok(())
}

fn text_chunk(key: &[u8], text: &[u8]) -> Text {
    Text {
        compression: PNG_TEXT_COMPRESSION_zTXt,
        key: key.to_vec(),
        text: Some(text.to_vec()),
        text_length: text.len(),
        itxt_length: 0,
        lang: None,
        lang_key: None,
    }
}

/// `make_transform_image`
// C: pngvalid.c:make_transform_image
pub fn make_transform_image(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    palette_number: u32,
    interlace_type: i32,
    name: &str,
) {
    let mut slot: Option<Wh> = None;
    let _ = make_transform_image_body(
        pm,
        &mut slot,
        colour_type,
        bit_depth,
        palette_number,
        interlace_type,
        name,
    );
    store_write_reset(pm, slot.take());
}

fn make_transform_image_body(
    pm: &Pm,
    slot: &mut Option<Wh>,
    colour_type: u8,
    bit_depth: u8,
    palette_number: u32,
    interlace_type: i32,
    name: &str,
) -> Result<()> {
    *slot = Some(set_store_for_write(pm, name)?);
    let Wh { pp, pi } = slot.as_mut().unwrap();

    let w = transform_width();
    let h = transform_height(pp, colour_type, bit_depth)?;

    pp.set_IHDR(
        pi,
        w,
        h,
        bit_depth as i32,
        colour_type as i32,
        interlace_type,
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;

    {
        let wname = pm.r().this.wname.clone();
        let wname = trunc(wname, FILE_NAME_SIZE);
        pp.set_text(pi, &[text_chunk(b"image name", wname.as_bytes())])?;
    }

    if colour_type == 3 {
        init_standard_palette(pm, pp, pi, 1usize << bit_depth, true)?;
    } else if palette_number != 0 {
        set_random_trns(pp, pi, colour_type, bit_depth as i32)?;
    }

    pp.write_info(pi)?;

    if pp.get_rowbytes(pi) != transform_rowsize(pp, colour_type, bit_depth)? {
        return Err(pp.error("transform row size incorrect"));
    } else {
        let npasses = pp.set_interlace_handling();
        if npasses != npasses_from_interlace_type(pp, interlace_type)? {
            return Err(pp.error("write: png_set_interlace_handling failed"));
        }
        for pass in 0..npasses {
            for y in 0..h {
                let mut buffer = [0u8; TRANSFORM_ROWMAX];
                transform_row(pp, &mut buffer, colour_type, bit_depth, y)?;
                choose_random_filter(pp, pass == 0 && y == 0)?;
                pp.write_row(&buffer)?;
            }
        }
    }

    pp.set_text(pi, &[text_chunk(b"end marker", b"end")])?;
    pp.write_end(Some(pi))?;

    let id = fileid(
        colour_type as u32,
        bit_depth as u32,
        palette_number,
        interlace_type as u32,
        0,
        0,
        0,
    );
    let r = store_storefile(&mut pm.m().this, id);
    thr(pp, r)?;
    Ok(())
}

/// `make_transform_images`
// C: pngvalid.c:make_transform_images
pub fn make_transform_images(pm: &Pm) {
    let mut colour_type = 0u8;
    let mut bit_depth = 0u8;
    let mut palette_number = 0u32;
    pm.m().this.set_test("make standard images");
    while next_format(
        &mut colour_type,
        &mut bit_depth,
        &mut palette_number,
        true,
        true,
    ) {
        for interlace_type in PNG_INTERLACE_NONE..PNG_INTERLACE_LAST {
            let name = trunc(
                standard_name(
                    colour_type,
                    bit_depth as i32,
                    palette_number,
                    interlace_type,
                    0,
                    0,
                    0,
                ),
                FILE_NAME_SIZE,
            );
            make_transform_image(
                pm,
                colour_type,
                bit_depth,
                palette_number,
                interlace_type,
                &name,
            );
        }
    }
}

/// `size_row`: build a single row for the 'size' test images.
// C: pngvalid.c:size_row
pub fn size_row(buffer: &mut [u8], mut bit_width: u32, y: u32) {
    let mut y = ((y & 1) << 7) + ((y & 2) << 6) + ((y & 4) << 5) + ((y & 8) << 4);
    y ^= 0xA5;
    let mut p = 0usize;
    while bit_width >= 8 {
        buffer[p] = y as u8;
        p += 1;
        y = y.wrapping_add(1);
        bit_width -= 8;
    }
    if bit_width > 0 {
        let mask = (1u32 << (8 - bit_width)) - 1;
        buffer[p] = ((buffer[p] as u32 & mask) | (y & !mask)) as u8;
    }
}

/// `make_size_image`
// C: pngvalid.c:make_size_image
pub fn make_size_image(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    interlace_type: i32,
    w: u32,
    h: u32,
    do_interlace: i32,
) {
    let mut slot: Option<Wh> = None;
    let _ = make_size_image_body(
        pm,
        &mut slot,
        colour_type,
        bit_depth,
        interlace_type,
        w,
        h,
        do_interlace,
    );
    store_write_reset(pm, slot.take());
}

fn make_size_image_body(
    pm: &Pm,
    slot: &mut Option<Wh>,
    colour_type: u8,
    bit_depth: u8,
    interlace_type: i32,
    w: u32,
    h: u32,
    do_interlace: i32,
) -> Result<()> {
    let id = fileid(
        colour_type as u32,
        bit_depth as u32,
        0,
        interlace_type as u32,
        w,
        h,
        do_interlace,
    );
    let name = trunc(standard_name_from_id(id), FILE_NAME_SIZE);
    *slot = Some(set_store_for_write(pm, &name)?);
    let Wh { pp, pi } = slot.as_mut().unwrap();

    pp.set_IHDR(
        pi,
        w,
        h,
        bit_depth as i32,
        colour_type as i32,
        interlace_type,
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;

    {
        let wname = trunc(pm.r().this.wname.clone(), FILE_NAME_SIZE);
        pp.set_text(pi, &[text_chunk(b"image name", wname.as_bytes())])?;
    }

    if colour_type == 3 {
        init_standard_palette(pm, pp, pi, 1usize << bit_depth, false)?;
    }

    pp.write_info(pi)?;

    let pixel_size = bit_size(pp, colour_type, bit_depth)?;
    if pp.get_rowbytes(pi) != (w * pixel_size).div_ceil(8) as usize {
        return Err(pp.error("size row size incorrect"));
    } else {
        let npasses = npasses_from_interlace_type(pp, interlace_type)?;
        let mut image = [[0xffu8; SIZE_ROWMAX]; 16];

        if do_interlace == 0 && npasses != pp.set_interlace_handling() {
            return Err(pp.error("write: png_set_interlace_handling failed"));
        }

        for y in 0..h {
            size_row(&mut image[y as usize], w * pixel_size, y);
        }

        for pass in 0..npasses {
            let w_pass = png_pass_cols(w, pass as u32);
            for y in 0..h {
                let mut temp_row = [0u8; SIZE_ROWMAX];
                let mut use_temp = false;
                if do_interlace != 0 && interlace_type == PNG_INTERLACE_ADAM7 {
                    if png_row_in_interlace_pass(y, pass as u32) && w_pass > 0 {
                        temp_row = [0xff; SIZE_ROWMAX];
                        interlace_row(
                            &mut temp_row,
                            &image[y as usize],
                            pixel_size,
                            w,
                            pass as u32,
                            false,
                        );
                        use_temp = true;
                    } else {
                        continue;
                    }
                }

                {
                    let mut filters: u32 = 8 << random_mod(PNG_FILTER_VALUE_LAST as u32);
                    if pass == 0 && y == 0 && (filters < PNG_FILTER_UP || w == 1) {
                        filters |= PNG_FILTER_UP;
                    }
                    pp.set_filter(0, filters as i32)?;
                }

                if use_temp {
                    pp.write_row(&temp_row)?;
                } else {
                    pp.write_row(&image[y as usize])?;
                }
            }
        }
    }

    pp.set_text(pi, &[text_chunk(b"end marker", b"end")])?;
    pp.write_end(Some(pi))?;

    let r = store_storefile(&mut pm.m().this, id);
    thr(pp, r)?;
    Ok(())
}

/// `make_size`
// C: pngvalid.c:make_size
pub fn make_size(pm: &Pm, colour_type: u8, bdlo: i32, bdhi: i32) {
    let mut bdlo = bdlo;
    while bdlo <= bdhi {
        for width in 1..=16u32 {
            for height in 1..=16u32 {
                make_size_image(
                    pm,
                    colour_type,
                    depth(bdlo),
                    PNG_INTERLACE_NONE,
                    width,
                    height,
                    0,
                );
                make_size_image(
                    pm,
                    colour_type,
                    depth(bdlo),
                    PNG_INTERLACE_NONE,
                    width,
                    height,
                    1,
                );
                make_size_image(
                    pm,
                    colour_type,
                    depth(bdlo),
                    PNG_INTERLACE_ADAM7,
                    width,
                    height,
                    0,
                );
                make_size_image(
                    pm,
                    colour_type,
                    depth(bdlo),
                    PNG_INTERLACE_ADAM7,
                    width,
                    height,
                    1,
                );
            }
        }
        bdlo += 1;
    }
}

/// `make_size_images`
// C: pngvalid.c:make_size_images
pub fn make_size_images(pm: &Pm) {
    pm.m().this.set_test("make size images");
    make_size(pm, 0, 0, WRITE_BDHI);
    make_size(pm, 2, 3, WRITE_BDHI);
    make_size(pm, 3, 0, 3);
    make_size(pm, 4, 3, WRITE_BDHI);
    make_size(pm, 6, 3, WRITE_BDHI);
}

/// `standard_row`: a row based on image id and `y` for checking.
// C: pngvalid.c:standard_row
pub fn standard_row(pp: &mut Png, std: &mut [u8], id: u32, y: u32) -> Result<()> {
    if width_from_id(id) == 0 {
        transform_row(pp, std, col_from_id(id), depth_from_id(id), y)
    } else {
        let bw = width_from_id(id) * bit_size(pp, col_from_id(id), depth_from_id(id))?;
        size_row(std, bw, y);
        Ok(())
    }
}

/// An `error_test[]` entry: the function and the failure message.
type ErrorFn = fn(&mut Png, &mut Info);

fn sbit0_error_fn(pp: &mut Png, pi: &mut Info) {
    let bad = Color8 {
        red: 0,
        green: 0,
        blue: 0,
        gray: 0,
        alpha: 0,
    };
    pp.set_sBIT(pi, &bad);
}

fn sbit_error_fn(pp: &mut Png, pi: &mut Info) {
    let bit_depth = if pp.get_color_type(pi) as u32 == PNG_COLOR_TYPE_PALETTE as u32 {
        8
    } else {
        pp.get_bit_depth(pi)
    };
    let v = bit_depth.wrapping_add(1);
    let bad = Color8 {
        red: v,
        green: v,
        blue: v,
        gray: v,
        alpha: v,
    };
    pp.set_sBIT(pi, &bad);
}

/// `error_test[]`: (function, message, warning)
const ERROR_TEST: [(ErrorFn, &str, bool); 2] = [
    (sbit0_error_fn, "sBIT(0): failed to detect error", true),
    (sbit_error_fn, "sBIT(too big): failed to detect error", true),
];

/// `make_error`
// C: pngvalid.c:make_error
pub fn make_error(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    interlace_type: i32,
    test: usize,
    name: &str,
) {
    let mut slot: Option<Wh> = None;
    let _ = make_error_body(
        pm,
        &mut slot,
        colour_type,
        bit_depth,
        interlace_type,
        test,
        name,
    );
    store_write_reset(pm, slot.take());
}

fn make_error_body(
    pm: &Pm,
    slot: &mut Option<Wh>,
    colour_type: u8,
    bit_depth: u8,
    interlace_type: i32,
    test: usize,
    name: &str,
) -> Result<()> {
    *slot = Some(set_store_for_write(pm, name)?);
    let Wh { pp, pi } = slot.as_mut().unwrap();

    let w = transform_width();
    let h = transform_height(pp, colour_type, bit_depth)?;
    pp.set_IHDR(
        pi,
        w,
        h,
        bit_depth as i32,
        colour_type as i32,
        interlace_type,
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;

    if colour_type == 3 {
        init_standard_palette(pm, pp, pi, 1usize << bit_depth, false)?;
    }

    let (efn, emsg, ewarning) = ERROR_TEST[test];
    {
        let mut m = pm.m();
        m.this.expect_error = !ewarning;
        m.this.expect_warning = ewarning;
        m.this.saw_warning = false;
    }
    // The inner Try: "expected exit" on any Throw.
    let inner: Result<()> = (|| {
        efn(pp, pi);
        pp.write_info(pi)?;
        let (ew, sw) = {
            let m = pm.r();
            (m.this.expect_warning, m.this.saw_warning)
        };
        if ew && sw {
            return Err(PngError {
                message: Vec::new(),
                longjmp_val: 1,
            });
        }
        let id = pid(pp);
        store_log(&mut pm.m().this, id, emsg, true);
        Ok(())
    })();
    let _ = inner;

    let expect_error = {
        let mut m = pm.m();
        m.this.expect_warning = false;
        let e = m.this.expect_error;
        if e {
            m.this.expect_error = false;
        }
        e
    };
    if !expect_error {
        if pp.get_rowbytes(pi) != transform_rowsize(pp, colour_type, bit_depth)? {
            return Err(pp.error("row size incorrect"));
        } else {
            let npasses = pp.set_interlace_handling();
            if npasses != npasses_from_interlace_type(pp, interlace_type)? {
                return Err(pp.error("write: png_set_interlace_handling failed"));
            }
            for _pass in 0..npasses {
                for y in 0..h {
                    let mut buffer = [0u8; TRANSFORM_ROWMAX];
                    transform_row(pp, &mut buffer, colour_type, bit_depth, y)?;
                    pp.write_row(&buffer)?;
                }
            }
        }
        pp.write_end(Some(pi))?;
    }
    Ok(())
}

/// `make_errors`: false if the test should stop.
// C: pngvalid.c:make_errors
pub fn make_errors(pm: &Pm, colour_type: u8, bdlo: i32, bdhi: i32) -> bool {
    let mut bdlo = bdlo;
    while bdlo <= bdhi {
        for interlace_type in PNG_INTERLACE_NONE..PNG_INTERLACE_LAST {
            let name = trunc(
                standard_name(colour_type, 1 << bdlo, 0, interlace_type, 0, 0, 0),
                FILE_NAME_SIZE,
            );
            for test in 0..ERROR_TEST.len() {
                make_error(pm, colour_type, depth(bdlo), interlace_type, test, &name);
                if fail(pm) {
                    return false;
                }
            }
        }
        bdlo += 1;
    }
    true
}

/// `perform_error_test`
// C: pngvalid.c:perform_error_test
pub fn perform_error_test(pm: &Pm) {
    pm.m().this.set_test("error test");
    if !make_errors(pm, 0, 0, WRITE_BDHI) {
        return;
    }
    if !make_errors(pm, 2, 3, WRITE_BDHI) {
        return;
    }
    if !make_errors(pm, 3, 0, 3) {
        return;
    }
    if !make_errors(pm, 4, 3, WRITE_BDHI) {
        return;
    }
    if !make_errors(pm, 6, 3, WRITE_BDHI) {}
}

/// `perform_formatting_test`: validates the internal PNG formatting code through the RFC1123 support.
// C: pngvalid.c:perform_formatting_test
pub fn perform_formatting_test(pm: &Pm) {
    let mut slot: Option<Wh> = None;
    let _ = formatting_body(pm, &mut slot);
    store_write_reset(pm, slot.take());
}

fn formatting_body(pm: &Pm, slot: &mut Option<Wh>) -> Result<()> {
    let correct = "29 Aug 2079 13:53:60 +0000";
    *slot = Some(set_store_for_write(pm, "libpng formatting test")?);
    let Wh { pp, .. } = slot.as_mut().unwrap();

    let pt = Time {
        year: 2079,
        month: 8,
        day: 29,
        hour: 13,
        minute: 53,
        second: 60,
    };
    let mut timestring = [0u8; 29];
    let result = if rs_libpng::png::convert_to_rfc1123_buffer(&mut timestring, &pt) {
        Some(crate::common::cstr_lossy(&timestring))
    } else {
        None
    };
    let result = match result {
        Some(r) => r,
        None => return Err(pp.error("png_convert_to_rfc1123 failed")),
    };
    if result != correct {
        let msg = trunc(
            format!("png_convert_to_rfc1123({}) returned: '{}'", correct, result),
            128,
        );
        return Err(pp.error(msg));
    }
    Ok(())
}
