//! Rust port of `contrib/examples/pngpixel.c`: print one pixel of a PNG file, reading it row by row and handling
//! the Adam7 passes by hand.
// C: contrib/examples/pngpixel.c

use png_progs::exutil::{argv_bytes, atol, err_parts, path_of};
use png_progs::{common, err, out};
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;

/// Return component `c` of pixel `x` from the given row.
// C: pngpixel.c:component
fn component(row: &[u8], x: u32, c: u32, bit_depth: u32, channels: u32) -> u32 {
    // 32-bit wrapping arithmetic exactly like the C (`png_uint_32`).
    let bit_offset_hi: u32 = bit_depth.wrapping_mul((x >> 6).wrapping_mul(channels));
    let mut bit_offset_lo: u32 =
        bit_depth.wrapping_mul((x & 0x3f).wrapping_mul(channels).wrapping_add(c));

    // row += bit_offset_hi * 8 bytes; row += bit_offset_lo >> 3
    let off = (bit_offset_hi as usize) * 8 + (bit_offset_lo >> 3) as usize;
    bit_offset_lo &= 0x07;
    // DEVIATION: an index outside the row buffer (a read past the allocation in C) reads as 0 instead.
    let b = |i: usize| row.get(off + i).copied().unwrap_or(0) as u32;

    match bit_depth {
        1 => (b(0) >> (7 - bit_offset_lo)) & 0x01,
        2 => (b(0) >> (6 - bit_offset_lo)) & 0x03,
        4 => (b(0) >> (4 - bit_offset_lo)) & 0x0f,
        8 => b(0),
        16 => (b(0) << 8) + b(1),
        _ => {
            // This should never happen; it indicates a bug in this program or in libpng itself:
            err!("pngpixel: invalid bit depth {}\n", bit_depth);
            common::exit(1);
        }
    }
}

/// Print a pixel from a row returned by libpng.
// C: pngpixel.c:print_pixel
fn print_pixel(png: &mut Png, info: &Info, row: &[u8], x: u32) -> Result<()> {
    let bit_depth = png.get_bit_depth(info) as u32;

    match png.get_color_type(info) {
        PNG_COLOR_TYPE_GRAY => {
            out!("GRAY {}\n", component(row, x, 0, bit_depth, 1));
        }

        // The palette case is slightly more difficult - the palette and, if present, the tRNS data must be read.
        PNG_COLOR_TYPE_PALETTE => {
            let index = component(row, x, 0, bit_depth, 1);
            let plte = png.get_PLTE(info);
            match plte {
                Some((palette, num_palette)) if num_palette > 0 && !palette.is_empty() => {
                    // The C indexes the 256-entry palette buffer (zero filled past num_palette).
                    let col = palette.get(index as usize).copied().unwrap_or_default();
                    match png.get_tRNS(info) {
                        Some(t) if t.num_trans > 0 && t.trans_alpha.is_some() => {
                            let ta = t.trans_alpha.unwrap_or(&[]);
                            let a = if (index as i32) < t.num_trans {
                                ta.get(index as usize).copied().unwrap_or(0) as i32
                            } else {
                                255
                            };
                            out!(
                                "INDEXED {} = {} {} {} {}\n",
                                index,
                                col.red,
                                col.green,
                                col.blue,
                                a
                            );
                        }
                        // no transparency
                        _ => out!(
                            "INDEXED {} = {} {} {}\n",
                            index,
                            col.red,
                            col.green,
                            col.blue
                        ),
                    }
                }
                _ => out!("INDEXED {} = invalid index\n", index),
            }
        }

        PNG_COLOR_TYPE_RGB => {
            out!(
                "RGB {} {} {}\n",
                component(row, x, 0, bit_depth, 3),
                component(row, x, 1, bit_depth, 3),
                component(row, x, 2, bit_depth, 3)
            );
        }

        PNG_COLOR_TYPE_GRAY_ALPHA => {
            out!(
                "GRAY+ALPHA {} {}\n",
                component(row, x, 0, bit_depth, 2),
                component(row, x, 1, bit_depth, 2)
            );
        }

        PNG_COLOR_TYPE_RGB_ALPHA => {
            out!(
                "RGBA {} {} {} {}\n",
                component(row, x, 0, bit_depth, 4),
                component(row, x, 1, bit_depth, 4),
                component(row, x, 2, bit_depth, 4),
                component(row, x, 3, bit_depth, 4)
            );
        }

        _ => return Err(png.error("pngpixel: invalid color type")),
    }
    Ok(())
}

/// The body between `setjmp(png_jmpbuf(png_ptr)) == 0` and the matching `else`.
// C: pngpixel.c:main (the setjmp == 0 branch)
fn read_pixel(png: &mut Png, info: &mut Info, f: std::fs::File, x: i64, y: i64) -> Result<()> {
    png.init_io_read(Box::new(f));

    // And read the first part of the PNG file - the header and all the information up to the first pixel.
    png.read_info(info)?;

    // row = png_malloc(png_ptr, png_get_rowbytes(png_ptr, info_ptr));
    let rowbytes = png.get_rowbytes(info);
    let mut row = png.malloc(rowbytes)?;

    // All the information we need is in the header returned by png_get_IHDR.
    let ihdr = png.get_IHDR(info)?;
    let (width, height) = (ihdr.width, ihdr.height);

    let passes = match ihdr.interlace_type {
        PNG_INTERLACE_NONE => 1,
        PNG_INTERLACE_ADAM7 => PNG_INTERLACE_ADAM7_PASSES as u32,
        _ => return Err(png.error("pngpixel: unknown interlace")),
    };

    // Now read the pixels, pass-by-pass, row-by-row:
    png.start_read_image()?;

    'pass_loop: for pass in 0..passes {
        let (ystart, xstart, ystep, xstep);

        if ihdr.interlace_type == PNG_INTERLACE_ADAM7 {
            // Sometimes the whole pass is empty because the image is too narrow or too short.
            if png_pass_cols(width, pass) == 0 {
                continue;
            }
            xstart = png_pass_start_col(pass);
            ystart = png_pass_start_row(pass);
            xstep = png_pass_col_offset(pass);
            ystep = png_pass_row_offset(pass);
        } else {
            ystart = 0;
            xstart = 0;
            ystep = 1;
            xstep = 1;
        }

        // To find the pixel, loop over 'py' for each pass reading a row and then checking to see if it contains the
        // pixel.
        let mut py = ystart;
        while py < height {
            png.read_row(Some(&mut row), None)?;

            // Now find the pixel if it is in this row.
            if y == py as i64 {
                let mut px = xstart;
                let mut ppx = 0u32;
                while px < width {
                    if x == px as i64 {
                        // 'ppx' is the index of the pixel in the row buffer.
                        print_pixel(png, info, &row, ppx)?;

                        // Now terminate the loops early - we have found and handled the required data.
                        break 'pass_loop;
                    }
                    px = px.wrapping_add(xstep);
                    ppx += 1;
                }
            }
            py = py.wrapping_add(ystep);
        }
    }
    Ok(())
}

fn main() {
    // `result` is never changed in the C program: the exit status is always 1.
    let result = 1;
    let argv = argv_bytes();

    if argv.len() == 4 {
        let x = atol(&argv[1]);
        let y = atol(&argv[2]);

        match std::fs::File::open(path_of(&argv[3])) {
            Ok(f) => match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
                Some(mut png) => {
                    match png.create_info_struct() {
                        Some(mut info) => {
                            // Errors: the message has already been printed by the default handler; the C branch
                            // only releases `row`.
                            let _ = read_pixel(&mut png, &mut info, f, x, y);
                        }
                        None => err!("pngpixel: out of memory allocating png_info\n"),
                    }
                    Png::destroy_read_struct(png, None, None);
                }
                None => err!("pngpixel: out of memory allocating png_struct\n"),
            },
            Err(_) => err_parts(&[b"pngpixel: ", &argv[3], b": could not open file\n"]),
        }
    } else {
        // Wrong number of arguments
        err!("pngpixel: usage: pngpixel x y png-file\n");
    }

    common::exit(result);
}
