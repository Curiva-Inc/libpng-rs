//! png_image_write_* (pngwrite.c, from `PNG_SIMPLIFIED_WRITE_SUPPORTED` to the end). Owner: worker "simpwrite".
//!
//! The C entry points return `int` and take pointers that may be NULL; the `*_c` methods keep those exact semantics
//! (`Option` for a pointer that may be NULL, `i32` results, `memory_bytes` updated in place).  The unsuffixed methods
//! are the idiomatic Rust forms built on them.
//!
//! Pixel buffers are byte slices.  For a linear format (`PNG_FORMAT_FLAG_LINEAR`) the samples are native-endian
//! 16-bit values (`png_uint_16`), `row_stride` counts samples exactly like C, and a colour-map holds 16-bit entries.
// C: pngwrite.c (simplified write)

use super::*;
use crate::consts::*;
use crate::types::*;
use std::io::Write;

/// `PNG_LIBPNG_VER_STRING`
const LIBPNG_VER_STRING: &str = "1.6.59";

/// `png_image_write_control` plus the pieces of C state that live behind pointers.
struct Display<'a> {
    // Arguments
    buffer: &'a [u8],
    row_stride: i32,
    colormap: Option<&'a [u8]>,
    convert_to_8bit: i32,
    // Instance variables
    /// `first_row`: byte offset of the first row to write inside `buffer`.
    first_row: usize,
    /// `row_step`: bytes between rows (may be negative).
    row_step: isize,
    /// The write callback's byte sink (`memory` / `memory_bytes` / `output_bytes`, or the staging buffer of a writer).
    sink: Rc<RefCell<Sink>>,
    /// A `FILE*` analogue: the staged bytes are drained here after every libpng write call.
    writer: Option<&'a mut dyn Write>,
}

/// What `image_memory_write` accumulates (`display->memory`, `memory_bytes`, `output_bytes`).
#[derive(Default)]
struct Sink {
    /// The bytes that fit (`memcpy(display->memory+ob, data, size)` only happens when they fit).
    data: Vec<u8>,
    /// `display->memory_bytes`
    memory_bytes: usize,
    /// `display->output_bytes`
    output_bytes: usize,
}

/// The `png_image` fields `png_image_write_main` reads and (colormap_entries) writes.
#[derive(Clone, Copy)]
struct Params {
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
    colormap_entries: u32,
}

impl Display<'_> {
    /// Drain the staged output into the writer (the work `png_default_write_data` does with `fwrite`).
    fn pump(&mut self, png: &mut Png) -> Result<()> {
        if let Some(w) = self.writer.as_mut() {
            let chunk = std::mem::take(&mut self.sink.borrow_mut().data);
            if !chunk.is_empty() && w.write_all(&chunk).is_err() {
                return Err(png.error("Write Error"));
            }
        }
        Ok(())
    }
}

/// `image_memory_write` (and with `memory_bytes == usize::MAX` the staging callback of the writer variants).
// C: pngwrite.c:image_memory_write
fn memory_write_fn(sink: Rc<RefCell<Sink>>) -> WriteFn {
    Box::new(move |png: &mut Png, data: &[u8]| {
        let mut s = sink.borrow_mut();
        let ob = s.output_bytes;
        let size = data.len();
        // Check for overflow; this should never happen:
        if size <= usize::MAX - ob {
            if size > 0 {
                if s.memory_bytes >= ob + size {
                    s.data.extend_from_slice(data); // writing
                }
                // Always update the size:
                s.output_bytes = ob + size;
            }
            Ok(())
        } else {
            drop(s);
            Err(png.error("png_image_write_to_memory: PNG too big"))
        }
    })
}

/// `image_memory_flush`
// C: pngwrite.c:image_memory_flush
fn memory_flush_fn() -> FlushFn {
    Box::new(|_png: &mut Png| Ok(()))
}

/// Read the 16-bit native-endian sample at byte offset `at`.
#[inline]
fn rd16(buf: &[u8], at: usize) -> u16 {
    u16::from_ne_bytes([buf[at], buf[at + 1]])
}

/// Store a 16-bit native-endian sample at byte offset `at`.
#[inline]
fn wr16(buf: &mut [u8], at: usize, v: u16) {
    buf[at..at + 2].copy_from_slice(&v.to_ne_bytes());
}

/// `UNP_RECIPROCAL(alpha)`
// C: pngwrite.c:UNP_RECIPROCAL
#[inline]
fn unp_reciprocal(alpha: u32) -> u32 {
    (((0xffffu32 * 0xff) << 7).wrapping_add(alpha >> 1)) / alpha
}

/// `png_unpremultiply`: the 8-bit sRGB value of `component` after reversing pre-multiplication by `alpha`.
// C: pngwrite.c:png_unpremultiply
fn unpremultiply(component: u32, alpha: u32, reciprocal: u32) -> u8 {
    let mut component = component;
    // The following gives 1.0 for an alpha of 0, ...; below 128 the result would end up as 0 when scaled to 8 bits.
    if component >= alpha || alpha < 128 {
        255
    } else if component > 0 {
        // The first alpha/257 (rounded) that becomes 255 is 65407.
        if alpha < 65407 {
            component = component.wrapping_mul(reciprocal);
            component = component.wrapping_add(64); // round to nearest
            component >>= 7;
        } else {
            component = component.wrapping_mul(255);
        }
        // Convert the component to sRGB.
        srgb_from_linear(component)
    } else {
        0
    }
}

/// Position of the `y`-th row's first byte in the input buffer.
#[inline]
fn row_at(d: &Display, y: u32) -> usize {
    (d.first_row as isize).wrapping_add(d.row_step.wrapping_mul(y as isize)) as usize
}

/// `png_write_image_16bit`: write `png_uint_16` input (with alpha) to a 16-bit PNG, undoing the pre-multiplication;
/// the png_ptr has already been set to do any necessary byte swapping.
// C: pngwrite.c:png_write_image_16bit
fn write_image_16bit(
    png: &mut Png,
    p: &Params,
    d: &mut Display,
    local_row: &mut [u8],
) -> Result<bool> {
    let format = p.format;
    let channels: usize = if format & FORMAT_FLAG_COLOR != 0 {
        3
    } else {
        1
    };
    let mut aindex: isize = 0;
    let mut in_off: usize = 0; // element offset of the first component (the `++input_row` of C)
    let mut out_off: usize = 0;

    if format & FORMAT_FLAG_ALPHA != 0 {
        if format & FORMAT_FLAG_AFIRST != 0 {
            aindex = -1;
            in_off = 1; // To point to the first component
            out_off = 1;
        } else {
            aindex = channels as isize;
        }
    } else {
        return Err(png.error("png_write_image: internal call error"));
    }

    // Work out the output row end and count over this; row_end can be beyond the end of the row, which is correct.
    let row_end = out_off + (p.width as usize) * (channels + 1);

    for y in 0..p.height {
        let in_base = row_at(d, y);
        let mut ip = in_off; // element index of in_ptr
        let mut op = out_off;

        while op < row_end {
            let alpha = rd16(d.buffer, in_base + 2 * (ip as isize + aindex) as usize);
            let mut reciprocal: u32 = 0;

            wr16(local_row, 2 * (op as isize + aindex) as usize, alpha);

            // The correct calculation is component/alpha*65535 << 15 (15 bits of precision); add .5 before the shift.
            if alpha > 0 && alpha < 65535 {
                reciprocal = ((0xffffu32 << 15).wrapping_add((alpha >> 1) as u32)) / alpha as u32;
            }

            let mut c = channels as i32;
            loop {
                let mut component = rd16(d.buffer, in_base + 2 * ip);
                ip += 1;

                // 65535 for an alpha of 0 avoids a discontinuity (the assumption is opaque areas are not 0 intensity).
                if component >= alpha {
                    component = 65535;
                } else if component > 0 && alpha < 65535 {
                    // component<alpha, so component*reciprocal is less than 2^31.
                    let mut calc = (component as u32).wrapping_mul(reciprocal);
                    calc = calc.wrapping_add(16384); // round to nearest
                    component = (calc >> 15) as u16;
                }

                wr16(local_row, 2 * op, component);
                op += 1;
                c -= 1;
                if c <= 0 {
                    break;
                }
            }

            // Skip to next component (skip the intervening alpha channel)
            ip += 1;
            op += 1;
        }

        png.write_row(&local_row[..])?;
        d.pump(png)?;
    }

    Ok(true)
}

/// `png_write_image_8bit`: 16-bit input (1 to 4 channels) to 8-bit sRGB output, removing pre-multiplication.
// C: pngwrite.c:png_write_image_8bit
fn write_image_8bit(
    png: &mut Png,
    p: &Params,
    d: &mut Display,
    local_row: &mut [u8],
) -> Result<bool> {
    let format = p.format;
    let channels: usize = if format & FORMAT_FLAG_COLOR != 0 {
        3
    } else {
        1
    };

    if format & FORMAT_FLAG_ALPHA != 0 {
        let aindex: isize;
        let mut in_off: usize = 0;
        let mut out_off: usize = 0;

        if format & FORMAT_FLAG_AFIRST != 0 {
            aindex = -1;
            in_off = 1; // To point to the first component
            out_off = 1;
        } else {
            aindex = channels as isize;
        }

        // Use row_end in place of a loop counter:
        let row_end = out_off + (p.width as usize) * (channels + 1);

        for y in 0..p.height {
            let in_base = row_at(d, y);
            let mut ip = in_off;
            let mut op = out_off;

            while op < row_end {
                let alpha = rd16(d.buffer, in_base + 2 * (ip as isize + aindex) as usize) as u32;
                let alphabyte = div257(alpha) as u8;
                let mut reciprocal: u32 = 0;

                // Scale and write the alpha channel.
                local_row[(op as isize + aindex) as usize] = alphabyte;

                if alphabyte > 0 && alphabyte < 255 {
                    reciprocal = unp_reciprocal(alpha);
                }

                let mut c = channels as i32;
                loop {
                    local_row[op] =
                        unpremultiply(rd16(d.buffer, in_base + 2 * ip) as u32, alpha, reciprocal);
                    op += 1;
                    ip += 1;
                    c -= 1;
                    if c <= 0 {
                        break;
                    }
                }

                // Skip to next component (skip the intervening alpha channel)
                ip += 1;
                op += 1;
            }

            png.write_row(&local_row[..])?;
            d.pump(png)?;
        }
    } else {
        // No alpha channel, so the row_end really is the end of the row.
        let row_end = (p.width as usize) * channels;

        for y in 0..p.height {
            let in_base = row_at(d, y);
            let mut ip = 0usize;
            let mut op = 0usize;

            while op < row_end {
                let mut component = rd16(d.buffer, in_base + 2 * ip) as u32;
                ip += 1;

                component = component.wrapping_mul(255);
                local_row[op] = srgb_from_linear(component);
                op += 1;
            }

            png.write_row(&local_row[..])?;
            d.pump(png)?;
        }
    }

    Ok(true)
}

/// `png_image_set_PLTE`: convert the application colour-map (sRGB or linear, with or without alpha, any component
/// order) to PLTE (+ tRNS) and record the (clamped) entry count in `p.colormap_entries`.
// C: pngwrite.c:png_image_set_PLTE
fn image_set_plte(png: &mut Png, info: &mut Info, p: &mut Params, d: &Display) -> Result<()> {
    let cmap = d.colormap.unwrap_or(&[]);
    let entries: usize = if p.colormap_entries > 256 {
        256
    } else {
        p.colormap_entries as usize
    };

    // NOTE: the caller must check for cmap != NULL and entries != 0
    let format = p.format;
    let channels = image_sample_channels(format) as usize;

    let afirst: usize = if (format & FORMAT_FLAG_AFIRST != 0) && (format & FORMAT_FLAG_ALPHA != 0) {
        1
    } else {
        0
    };
    let bgr: usize = if format & FORMAT_FLAG_BGR != 0 { 2 } else { 0 };

    let mut num_trans: usize = 0;
    let mut palette = [Color::default(); 256];
    let mut trns = [255u8; 256];

    for i in 0..entries {
        // This gets automatically converted to sRGB with reversal of the pre-multiplication if the color-map has an
        // alpha channel.
        if format & FORMAT_FLAG_LINEAR != 0 {
            let e = |k: usize| -> u32 { rd16(cmap, 2 * (i * channels + k)) as u32 };

            if channels & 1 != 0 {
                // no alpha
                if channels >= 3 {
                    // RGB
                    palette[i].blue = srgb_from_linear(255 * e(2 ^ bgr));
                    palette[i].green = srgb_from_linear(255 * e(1));
                    palette[i].red = srgb_from_linear(255 * e(bgr));
                } else {
                    // Gray
                    let g = srgb_from_linear(255 * e(0));
                    palette[i].blue = g;
                    palette[i].red = g;
                    palette[i].green = g;
                }
            } else {
                // alpha
                let alpha = e(if afirst != 0 { 0 } else { channels - 1 });
                let alphabyte = div257(alpha) as u8;
                let mut reciprocal: u32 = 0;

                // As in png_write_image_8bit: a value scaled to 255*65535 when divided by 128 (asr 7).
                if alphabyte > 0 && alphabyte < 255 {
                    reciprocal = (((0xffffu32 * 0xff) << 7).wrapping_add(alpha >> 1)) / alpha;
                }

                trns[i] = alphabyte;
                if alphabyte < 255 {
                    num_trans = i + 1;
                }

                if channels >= 3 {
                    // RGB
                    palette[i].blue = unpremultiply(e(afirst + (2 ^ bgr)), alpha, reciprocal);
                    palette[i].green = unpremultiply(e(afirst + 1), alpha, reciprocal);
                    palette[i].red = unpremultiply(e(afirst + bgr), alpha, reciprocal);
                } else {
                    // gray
                    let g = unpremultiply(e(afirst), alpha, reciprocal);
                    palette[i].blue = g;
                    palette[i].red = g;
                    palette[i].green = g;
                }
            }
        } else {
            // Color-map has sRGB values
            let e = |k: usize| -> u8 { cmap[i * channels + k] };

            match channels {
                4 | 3 => {
                    if channels == 4 {
                        trns[i] = e(if afirst != 0 { 0 } else { 3 });
                        if trns[i] < 255 {
                            num_trans = i + 1;
                        }
                    }
                    palette[i].blue = e(afirst + (2 ^ bgr));
                    palette[i].green = e(afirst + 1);
                    palette[i].red = e(afirst + bgr);
                }
                2 | 1 => {
                    if channels == 2 {
                        trns[i] = e(1 ^ afirst);
                        if trns[i] < 255 {
                            num_trans = i + 1;
                        }
                    }
                    let g = e(afirst);
                    palette[i].blue = g;
                    palette[i].red = g;
                    palette[i].green = g;
                }
                _ => {}
            }
        }
    }

    png.set_PLTE(info, &palette[..], entries as i32)?;

    if num_trans > 0 {
        png.set_tRNS(info, Some(&trns[..]), num_trans as i32, None)?;
    }

    p.colormap_entries = entries as u32;
    Ok(())
}

/// Bytes of `buffer` the pixel rows of this image occupy (`(h-1)*|stride| + w*channels` samples), or `None` on
/// arithmetic overflow.  (C trusts the caller; Rust must not read out of bounds.)
fn required_pixel_bytes(p: &Params, row_stride: i32, linear: bool) -> Option<u64> {
    if p.width == 0 || p.height == 0 {
        return Some(0);
    }
    let ch = image_pixel_channels(p.format) as u64;
    let comp = if linear { 2u64 } else { 1u64 };
    let stride = (row_stride as i64).unsigned_abs();
    let samples = (p.height as u64 - 1)
        .checked_mul(stride)?
        .checked_add(p.width as u64 * ch)?;
    samples.checked_mul(comp)
}

/// `png_image_write_main`: the body shared by every destination.
// C: pngwrite.c:png_image_write_main
fn image_write_main(
    png: &mut Png,
    info: &mut Info,
    p: &mut Params,
    d: &mut Display,
) -> Result<bool> {
    let mut format = p.format;

    // The following four ints are actually booleans
    let colormap = format & FORMAT_FLAG_COLORMAP != 0;
    let linear = !colormap && (format & FORMAT_FLAG_LINEAR != 0); // input
    let alpha = !colormap && (format & FORMAT_FLAG_ALPHA != 0);
    let write_16bit = linear && d.convert_to_8bit == 0;

    // Make sure we error out on any bad situation
    png.set_benign_errors(0 /*error*/);

    // Default the 'row_stride' parameter if required, also check the row stride and total image size to ensure that
    // they are within the system limits.
    {
        let channels = image_pixel_channels(p.format);

        if p.width <= 0x7fffffffu32 / channels {
            // no overflow
            let png_row_stride: u32 = p.width.wrapping_mul(channels);

            if d.row_stride == 0 {
                d.row_stride = png_row_stride as i32;
            }

            let check: u32 = if d.row_stride < 0 {
                (d.row_stride as u32).wrapping_neg()
            } else {
                d.row_stride as u32
            };

            if check >= png_row_stride {
                // Now check for overflow of the image buffer calculation; this limits the whole image size to 32 bits
                // for API compatibility with the current, 32-bit, PNG_IMAGE_BUFFER_SIZE macro.
                // (png_row_stride == 0, a zero width, divides by zero in C; the C compilers fold it away, i.e. the
                // check does not fire, and png_write_IHDR reports the zero width.)
                if png_row_stride != 0 && p.height > 0xffffffffu32 / png_row_stride {
                    return Err(png.error("memory image too large"));
                }
            } else {
                return Err(png.error("supplied row stride too small"));
            }
        } else {
            return Err(png.error("image row stride too large"));
        }
    }

    // Set the required transforms then write the rows in the correct order.
    if format & FORMAT_FLAG_COLORMAP != 0 {
        if d.colormap.is_some() && p.colormap_entries > 0 {
            let entries = p.colormap_entries;

            png.set_IHDR(
                info,
                p.width,
                p.height,
                if entries > 16 {
                    8
                } else if entries > 4 {
                    4
                } else if entries > 2 {
                    2
                } else {
                    1
                },
                PNG_COLOR_TYPE_PALETTE as i32,
                PNG_INTERLACE_NONE,
                PNG_COMPRESSION_TYPE_BASE as i32,
                PNG_FILTER_TYPE_BASE as i32,
            )?;

            // DEVIATION: C reads past the end of an undersized colour-map; Rust refuses (docs/deviations.md).
            let need = (if entries > 256 { 256 } else { entries }) as u64
                * image_sample_size(format) as u64;
            if need > d.colormap.map_or(0, |c| c.len()) as u64 {
                return Err(png.error("png_image_write: supplied color-map too small"));
            }

            image_set_plte(png, info, p, d)?;
        } else {
            return Err(png.error("no color-map for color-mapped image"));
        }
    } else {
        png.set_IHDR(
            info,
            p.width,
            p.height,
            if write_16bit { 16 } else { 8 },
            (if format & FORMAT_FLAG_COLOR != 0 {
                PNG_COLOR_MASK_COLOR as i32
            } else {
                0
            }) + (if format & FORMAT_FLAG_ALPHA != 0 {
                PNG_COLOR_MASK_ALPHA as i32
            } else {
                0
            }),
            PNG_INTERLACE_NONE,
            PNG_COMPRESSION_TYPE_BASE as i32,
            PNG_FILTER_TYPE_BASE as i32,
        )?;
    }

    // Counter-intuitively the data transformations must be called *after* png_write_info, not before as in the read
    // code, but the 'set' functions must still be called before.  Just set the color space information, never write an
    // interlaced image.
    if write_16bit {
        // The gamma here is 1.0 (linear) and the cHRM chunk matches sRGB.
        png.set_gAMA_fixed(info, PNG_GAMMA_LINEAR);

        if p.flags & PNG_IMAGE_FLAG_COLORSPACE_NOT_sRGB as u32 == 0 {
            png.set_cHRM_fixed(
                info, /* white */ 31270, 32900, /* red   */ 64000, 33000,
                /* green */ 30000, 60000, /* blue  */ 15000, 6000,
            );
        }
    } else if p.flags & PNG_IMAGE_FLAG_COLORSPACE_NOT_sRGB as u32 == 0 {
        png.set_sRGB(info, PNG_sRGB_INTENT_PERCEPTUAL);
    } else {
        // Else writing an 8-bit file and the *colors* aren't sRGB, but the 8-bit space must still be gamma encoded.
        png.set_gAMA_fixed(info, PNG_GAMMA_sRGB_INVERSE);
    }

    // Write the file header.
    png.write_info(info)?;
    d.pump(png)?;

    // Now set up the data transformations (*after* the header is written), remove the handled transformations from
    // the 'format' flags for checking.
    //
    // First check for a little endian system if writing 16-bit files.
    if write_16bit {
        if cfg!(target_endian = "little") {
            png.set_swap();
        }
    }

    if format & FORMAT_FLAG_BGR != 0 {
        if !colormap && (format & FORMAT_FLAG_COLOR != 0) {
            png.set_bgr();
        }
        format &= !FORMAT_FLAG_BGR;
    }

    if format & FORMAT_FLAG_AFIRST != 0 {
        if !colormap && (format & FORMAT_FLAG_ALPHA != 0) {
            png.set_swap_alpha();
        }
        format &= !FORMAT_FLAG_AFIRST;
    }

    // If there are 16 or fewer color-map entries we wrote a lower bit depth above, but the application data is still
    // byte packed.
    if colormap && p.colormap_entries <= 16 {
        png.set_packing();
    }

    // That should have handled all (both) the transforms.
    if format & !(FORMAT_FLAG_COLOR | FORMAT_FLAG_LINEAR | FORMAT_FLAG_ALPHA | FORMAT_FLAG_COLORMAP)
        != 0
    {
        return Err(png.error("png_write_image: unsupported transformation"));
    }

    {
        let mut row_step: isize = d.row_stride as isize;
        let mut row: usize = 0;

        if linear {
            row_step *= 2;
        }

        if row_step < 0 {
            row = row.wrapping_add(
                ((p.height as u64).wrapping_sub(1)).wrapping_mul(row_step.unsigned_abs() as u64)
                    as usize,
            );
        }

        d.first_row = row;
        d.row_step = row_step;
    }

    // DEVIATION: C reads past the end of an undersized application buffer; Rust refuses before the first row is
    // touched (docs/deviations.md).
    match required_pixel_bytes(p, d.row_stride, linear) {
        Some(n) if n <= d.buffer.len() as u64 => {}
        _ => return Err(png.error("png_image_write: supplied buffer too small")),
    }

    // Apply 'fast' options if the flag is set.
    if p.flags & PNG_IMAGE_FLAG_FAST as u32 != 0 {
        png.set_filter(PNG_FILTER_TYPE_BASE as i32, PNG_NO_FILTERS as i32)?;
        // NOTE: determined by experiment using pngstest (a balance between write time and the time to read it back).
        png.set_compression_level(3);
    }

    // Check for the cases that currently require a pre-transform on the row before it is written.  This only applies
    // when the input is 16-bit and either there is an alpha channel or it is converted to 8-bit.
    if linear && (alpha || d.convert_to_8bit != 0) {
        // png_malloc(png_ptr, png_get_rowbytes(png_ptr, info_ptr))
        let rowbytes = info.rowbytes;
        if rowbytes > png.alloc_limit {
            return Err(png.error("Out of memory"));
        }
        let mut row = vec![0u8; rowbytes];

        // The inner png_safe_execute: a failure has already been logged; the outer context frees the image.
        let r = if write_16bit {
            write_image_16bit(png, p, d, &mut row)
        } else {
            write_image_8bit(png, p, d, &mut row)
        };

        // Skip the 'write_end' on error:
        match r {
            Ok(true) => {}
            _ => return Ok(false),
        }
    }
    // Otherwise this is the case where the input is in a format currently supported by the rest of the libpng write
    // code; call it directly.
    else {
        let row_len = (p.width as usize) * (image_pixel_size(p.format) as usize);

        for y in 0..p.height {
            let at = row_at(d, y);
            png.write_row(&d.buffer[at..at + row_len])?;
            d.pump(png)?;
        }
    }

    png.write_end(Some(info))?;
    d.pump(png)?;
    Ok(true)
}

/// `strerror(errno)` for an `io::Error` (Rust's text is `strerror` followed by ` (os error N)`).
fn strerror(e: &std::io::Error) -> String {
    let s = e.to_string();
    match (e.raw_os_error(), s.rfind(" (os error ")) {
        (Some(_), Some(i)) => s[..i].to_string(),
        _ => s,
    }
}

impl Image {
    /// `png_image_write_init`: create the write structures behind `opaque`.
    // C: pngwrite.c:png_image_write_init
    fn write_init(&mut self) -> bool {
        let log = Rc::new(RefCell::new(SafeLog::default()));
        let png = Png::create_write_struct(
            LIBPNG_VER_STRING,
            0,
            Some(safe_error_fn(log.clone())),
            Some(safe_warning_fn(log.clone())),
        );

        if let Some(png) = png {
            if let Some(info) = png.create_info_struct() {
                // control->for_write = 1
                self.opaque = Some(Box::new(Control {
                    png: *png,
                    info: *info,
                    for_write: true,
                    owned_file: false,
                    safe_depth: 0,
                    log,
                }));
                return true;
            }
        }

        self.error("png_image_write_: out of memory");
        false
    }

    /// `png_safe_execute(image, png_image_write_memory / png_image_write_main, &display)` followed by
    /// `png_image_free`.  The write callback (`png_set_write_fn(.., image_memory_write, image_memory_flush)`) is
    /// installed first; the stdio variants use it as the staging area that [`Display::pump`] drains into the file.
    // C: pngwrite.c:png_image_write_memory
    fn write_run(&mut self, display: &mut Display) -> bool {
        let mut p = Params {
            width: self.width,
            height: self.height,
            format: self.format,
            flags: self.flags,
            colormap_entries: self.colormap_entries,
        };

        let sink = display.sink.clone();
        let result = self.safe_execute(|img: &mut Image| {
            let c = match img.opaque.as_mut() {
                Some(c) => c,
                None => return Ok(false),
            };
            c.png
                .set_write_fn(0, Some(memory_write_fn(sink)), Some(memory_flush_fn()));
            image_write_main(&mut c.png, &mut c.info, &mut p, display)
        });

        // png_image_set_PLTE stores the clamped entry count in the image (also when a later step failed).
        self.colormap_entries = p.colormap_entries;
        self.free();
        result
    }

    /// `png_image_write_to_memory` with the C semantics.  `memory` is the destination (`None`: only count the
    /// bytes); `memory_bytes` (`None` is the "invalid argument" error) holds the size of `memory` on entry and the
    /// size of the PNG on return; `buffer` (`None` is the "invalid argument" error) holds the pixels.
    /// Returns 1 on success and 0 on failure or when `memory` was too small (`memory_bytes` then still receives the
    /// size needed).  DEVIATION: the usable size of `memory` is `min(*memory_bytes, memory.len())`.
    // C: pngwrite.c:png_image_write_to_memory
    pub fn write_to_memory_c(
        &mut self,
        memory: Option<&mut [u8]>,
        memory_bytes: Option<&mut usize>,
        convert_to_8bit: i32,
        buffer: Option<&[u8]>,
        row_stride: i32,
        colormap: Option<&[u8]>,
    ) -> i32 {
        // Write the image to the given buffer, or count the bytes if it is NULL
        if self.version != PNG_IMAGE_VERSION as u32 {
            return self.error("png_image_write_to_memory: incorrect PNG_IMAGE_VERSION") as i32;
        }
        let (memory_bytes, buffer) = match (memory_bytes, buffer) {
            (Some(m), Some(b)) => (m, b),
            _ => return self.error("png_image_write_to_memory: invalid argument") as i32,
        };

        // This is to give the caller an easier error detection in the NULL case and guard against uninitialized
        // variable problems:
        let have_memory = memory.is_some();
        if !have_memory {
            *memory_bytes = 0;
        }

        if !self.write_init() {
            return 0;
        }

        let limit = match memory.as_ref() {
            Some(m) => (*memory_bytes).min(m.len()),
            None => *memory_bytes,
        };
        let sink = Rc::new(RefCell::new(Sink {
            data: Vec::new(),
            memory_bytes: limit,
            output_bytes: 0,
        }));
        let mut display = Display {
            buffer,
            row_stride,
            colormap,
            convert_to_8bit,
            first_row: 0,
            row_step: 0,
            sink: sink.clone(),
            writer: None,
        };

        let mut result = self.write_run(&mut display) as i32;
        drop(display);

        let s = sink.borrow();
        // The bytes that fit were stored as libpng produced them (also when the run failed part-way).
        if let Some(m) = memory {
            m[..s.data.len()].copy_from_slice(&s.data);
        }
        // write_memory returns true even if we ran out of buffer.
        if result != 0 {
            // On out-of-buffer this function returns '0' but still updates memory_bytes:
            if have_memory && s.output_bytes > limit {
                result = 0;
            }
            *memory_bytes = s.output_bytes;
        }
        result
    }

    /// `png_image_write_to_memory`, Rust form: the PNG as a `Vec` (`None` on failure, the reason is in `message`).
    /// The output is collected in one pass into an unbounded buffer (the C caller does a counting pass and then a
    /// writing pass; the bytes are the same).
    // C: pngwrite.c:png_image_write_to_memory
    pub fn write_to_memory(
        &mut self,
        convert_to_8bit: bool,
        buffer: &[u8],
        row_stride: i32,
        colormap: Option<&[u8]>,
    ) -> Option<Vec<u8>> {
        if self.version != PNG_IMAGE_VERSION as u32 {
            self.error("png_image_write_to_memory: incorrect PNG_IMAGE_VERSION");
            return None;
        }
        if !self.write_init() {
            return None;
        }
        let sink = Rc::new(RefCell::new(Sink {
            data: Vec::new(),
            memory_bytes: usize::MAX,
            output_bytes: 0,
        }));
        let mut display = Display {
            buffer,
            row_stride,
            colormap,
            convert_to_8bit: convert_to_8bit as i32,
            first_row: 0,
            row_step: 0,
            sink: sink.clone(),
            writer: None,
        };
        let ok = self.write_run(&mut display);
        drop(display);
        if ok {
            Some(std::mem::take(&mut sink.borrow_mut().data))
        } else {
            None
        }
    }

    /// `png_image_write_to_stdio` with the C semantics: `file` is the destination (`None` is the NULL `FILE*`).
    /// Returns 1 on success, 0 on failure.  (The PNG is handed to `file` after each libpng write call, so a failing
    /// writer is noticed one row late; the message is the same "Write Error" and the result 0.)
    // C: pngwrite.c:png_image_write_to_stdio
    pub fn write_to_stdio_c(
        &mut self,
        file: Option<&mut dyn Write>,
        convert_to_8bit: i32,
        buffer: Option<&[u8]>,
        row_stride: i32,
        colormap: Option<&[u8]>,
    ) -> i32 {
        // Write the image to the given FILE object.
        if self.version != PNG_IMAGE_VERSION as u32 {
            return self.error("png_image_write_to_stdio: incorrect PNG_IMAGE_VERSION") as i32;
        }
        let (file, buffer) = match (file, buffer) {
            (Some(f), Some(b)) => (f, b),
            _ => return self.error("png_image_write_to_stdio: invalid argument") as i32,
        };

        if !self.write_init() {
            return 0;
        }

        let mut display = Display {
            buffer,
            row_stride,
            colormap,
            convert_to_8bit,
            first_row: 0,
            row_step: 0,
            sink: Rc::new(RefCell::new(Sink {
                data: Vec::new(),
                memory_bytes: usize::MAX,
                output_bytes: 0,
            })),
            writer: Some(file),
        };

        let result = self.write_run(&mut display) as i32;
        if result != 0 {
            // png_write_end -> png_flush -> png_default_flush -> fflush (its result is ignored)
            if let Some(w) = display.writer.as_mut() {
                let _ = w.flush();
            }
        }
        result
    }

    /// `png_image_write_to_stdio`, Rust form.
    // C: pngwrite.c:png_image_write_to_stdio
    pub fn write_to_stdio(
        &mut self,
        file: &mut dyn Write,
        convert_to_8bit: bool,
        buffer: &[u8],
        row_stride: i32,
        colormap: Option<&[u8]>,
    ) -> bool {
        self.write_to_stdio_c(
            Some(file),
            convert_to_8bit as i32,
            Some(buffer),
            row_stride,
            colormap,
        ) != 0
    }

    /// `png_image_write_to_file` with the C semantics (`None` is a NULL `file_name` / `buffer`).
    // C: pngwrite.c:png_image_write_to_file
    pub fn write_to_file_c(
        &mut self,
        file_name: Option<&std::path::Path>,
        convert_to_8bit: i32,
        buffer: Option<&[u8]>,
        row_stride: i32,
        colormap: Option<&[u8]>,
    ) -> i32 {
        // Write the image to the named file.
        if self.version != PNG_IMAGE_VERSION as u32 {
            return self.error("png_image_write_to_file: incorrect PNG_IMAGE_VERSION") as i32;
        }
        let (file_name, buffer) = match (file_name, buffer) {
            (Some(n), Some(b)) => (n, b),
            _ => return self.error("png_image_write_to_file: invalid argument") as i32,
        };

        let fp = match std::fs::File::create(file_name) {
            Ok(f) => f,
            Err(e) => return self.error(&strerror(&e)) as i32,
        };
        let mut out = std::io::BufWriter::new(fp);

        if self.write_to_stdio_c(
            Some(&mut out),
            convert_to_8bit,
            Some(buffer),
            row_stride,
            colormap,
        ) != 0
        {
            // Make sure the file is flushed correctly.
            match out.flush() {
                Ok(()) => {
                    // fclose
                    drop(out);
                    1
                }
                Err(e) => {
                    drop(out);
                    let _ = std::fs::remove_file(file_name);
                    // The image has already been cleaned up; this is just used to set the error (because the
                    // original write succeeded).
                    self.error(&strerror(&e)) as i32
                }
            }
        } else {
            // Clean up: just the opened file.
            drop(out);
            let _ = std::fs::remove_file(file_name);
            0
        }
    }

    /// `png_image_write_to_file`, Rust form.
    // C: pngwrite.c:png_image_write_to_file
    pub fn write_to_file(
        &mut self,
        file_name: &std::path::Path,
        convert_to_8bit: bool,
        buffer: &[u8],
        row_stride: i32,
        colormap: Option<&[u8]>,
    ) -> bool {
        self.write_to_file_c(
            Some(file_name),
            convert_to_8bit as i32,
            Some(buffer),
            row_stride,
            colormap,
        ) != 0
    }
}
