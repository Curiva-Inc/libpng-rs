//! Write a PNG with the row API (`png_write_*` in C): choose the colour type, bit depth, interlacing, filters
//! and compression level, then hand over the rows.
//!
//! ```text
//! cargo run --release -p rs-libpng --example write_png [output.png]
//! ```
//!
//! Without an output path the file is written to memory and only its size is printed.

use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Writes 16-bit RGB rows (big-endian samples, as PNG stores them) and returns the file.
fn write(
    width: u32,
    height: u32,
    rows: &[Vec<u8>],
    interlace: i32,
    filters: u32,
    level: i32,
) -> Result<Vec<u8>> {
    // `None, None`: errors and warnings are printed to stderr, and errors come back as `Err`.
    let mut png =
        Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();

    // Where the bytes go: a callback, or any `std::io::Write` through `png.init_io_write(Box::new(file))`.
    let out = Rc::new(RefCell::new(Vec::new()));
    let sink = out.clone();
    png.set_write_fn(
        0,
        Some(Box::new(move |_: &mut Png, bytes: &[u8]| {
            sink.borrow_mut().extend_from_slice(bytes);
            Ok(())
        })),
        None,
    );

    png.set_IHDR(
        &mut info,
        width,
        height,
        16,
        PNG_COLOR_TYPE_RGB as i32,
        interlace,
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;
    // Encoder settings go before write_info.
    png.set_filter(PNG_FILTER_TYPE_BASE as i32, filters as i32)?;
    png.set_compression_level(level);
    png.write_info(&mut info)?;

    // write_image handles the seven passes of an interlaced file itself. To write row by row instead, call
    // `set_interlace_handling()` and then `write_row` for every row, once per pass it returned.
    let refs: Vec<&[u8]> = rows.iter().map(|r| r.as_slice()).collect();
    png.write_image(&refs)?;
    png.write_end(None)?;
    let file = out.borrow().clone();
    Ok(file)
}

fn main() -> Result<()> {
    // A 320x200 picture with 16 bits per sample.
    let (width, height) = (320u32, 200u32);
    let rows: Vec<Vec<u8>> = (0..height)
        .map(|y| {
            let mut row = Vec::with_capacity(width as usize * 6);
            for x in 0..width {
                let (r, g, b) = (
                    x * 65535 / (width - 1),
                    y * 65535 / (height - 1),
                    (x + y) * 65535 / (width + height - 2),
                );
                for sample in [r, g, b] {
                    row.extend_from_slice(&(sample as u16).to_be_bytes());
                }
            }
            row
        })
        .collect();
    let raw = (width * height * 6) as usize;

    println!("{width}x{height} 16-bit RGB, {raw} bytes raw");
    let mut smallest = Vec::new();
    for (name, interlace, filters, level) in [
        ("no filter, level 1", PNG_INTERLACE_NONE, PNG_FILTER_NONE, 1),
        ("no filter, level 9", PNG_INTERLACE_NONE, PNG_FILTER_NONE, 9),
        (
            "adaptive filters, level 6",
            PNG_INTERLACE_NONE,
            PNG_ALL_FILTERS,
            6,
        ),
        (
            "adaptive filters, level 9",
            PNG_INTERLACE_NONE,
            PNG_ALL_FILTERS,
            9,
        ),
        (
            "adaptive filters, level 9, Adam7",
            PNG_INTERLACE_ADAM7,
            PNG_ALL_FILTERS,
            9,
        ),
    ] {
        let file = write(width, height, &rows, interlace, filters, level)?;
        println!("  {name:34} {:7} bytes", file.len());
        if smallest.is_empty() || file.len() < smallest.len() {
            smallest = file;
        }
    }

    if let Some(path) = std::env::args().nth(1) {
        std::fs::write(&path, &smallest).expect("write");
        println!("wrote the smallest one to {path}");
    }
    Ok(())
}
