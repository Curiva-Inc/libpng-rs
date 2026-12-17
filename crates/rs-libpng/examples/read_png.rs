//! Read a PNG with the row API (`png_read_*` in C) and turn whatever is in the file (palette, grey, 16-bit,
//! interlaced, with or without transparency) into plain 8-bit RGBA using read transforms.
//!
//! ```text
//! cargo run --release -p libpng-rs --example read_png [input.png [output.pam]]
//! ```
//!
//! Without an input file a small interlaced palette image with transparency is made in memory. With an output
//! path the RGBA pixels are written as a PAM file (`P7`), which most image tools open.

use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A 4-bit palette image, Adam7 interlaced, where palette entry 0 is fully transparent.
fn test_file() -> Result<Vec<u8>> {
    let (width, height) = (64u32, 48u32);
    let mut png =
        Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();
    let out = Rc::new(RefCell::new(Vec::new()));
    let sink = out.clone();
    let write: WriteFn = Box::new(move |_: &mut Png, bytes: &[u8]| {
        sink.borrow_mut().extend_from_slice(bytes);
        Ok(())
    });
    png.set_write_fn(0, Some(write), None);
    png.set_IHDR(
        &mut info,
        width,
        height,
        4,
        PNG_COLOR_TYPE_PALETTE as i32,
        PNG_INTERLACE_ADAM7,
        0,
        0,
    )?;
    let palette: Vec<Color> = (0..16u8)
        .map(|i| Color {
            red: i * 17,
            green: 255 - i * 17,
            blue: (i % 4) * 85,
        })
        .collect();
    png.set_PLTE(&mut info, &palette, 16)?;
    png.set_tRNS(&mut info, Some(&[0]), 1, None)?;
    png.write_info(&mut info)?;
    png.set_packing(); // rows below hold one palette index per byte; the library packs them to 4 bits
    let rows: Vec<Vec<u8>> = (0..height)
        .map(|y| (0..width).map(|x| ((x / 4 + y / 4) % 16) as u8).collect())
        .collect();
    let refs: Vec<&[u8]> = rows.iter().map(|r| r.as_slice()).collect();
    png.write_image(&refs)?;
    png.write_end(None)?;
    let file = out.borrow().clone();
    Ok(file)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let file = match args.next() {
        Some(path) => std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")),
        None => test_file()?,
    };

    // `None, None`: errors and warnings are printed to stderr; an error also comes back as `Err`.
    let mut png =
        Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();
    // Any `std::io::Read` works here (a `File`, a socket); `set_read_fn` takes a callback instead.
    png.init_io_read(Box::new(std::io::Cursor::new(file)));

    // 1. Everything before the image data: IHDR and the chunks in front of IDAT.
    png.read_info(&mut info)?;
    let ihdr = png.get_IHDR(&info)?;
    let (color_type, bit_depth) = (ihdr.color_type as u8, ihdr.bit_depth);
    let kind = match color_type {
        PNG_COLOR_TYPE_GRAY => "grey",
        PNG_COLOR_TYPE_GRAY_ALPHA => "grey + alpha",
        PNG_COLOR_TYPE_PALETTE => "palette",
        PNG_COLOR_TYPE_RGB => "RGB",
        _ => "RGB + alpha",
    };
    let interlaced = if ihdr.interlace_type == PNG_INTERLACE_ADAM7 {
        ", interlaced"
    } else {
        ""
    };
    println!(
        "{}x{}, {kind}, {bit_depth} bits{interlaced}",
        ihdr.width, ihdr.height
    );
    if let Some(gamma) = png.get_gAMA(&info) {
        println!("gamma {gamma}");
    }
    let has_trns = png.get_valid(&info, PNG_INFO_tRNS) != 0;

    // 2. Ask for 8-bit RGBA whatever the file holds.
    if color_type == PNG_COLOR_TYPE_PALETTE {
        png.set_palette_to_rgb()?;
    }
    if color_type == PNG_COLOR_TYPE_GRAY && bit_depth < 8 {
        png.set_expand_gray_1_2_4_to_8()?;
    }
    if has_trns {
        png.set_tRNS_to_alpha()?; // a transparent colour or palette alpha becomes an alpha channel
    }
    if bit_depth == 16 {
        png.set_scale_16()?;
    }
    if color_type == PNG_COLOR_TYPE_GRAY || color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
        png.set_gray_to_rgb()?;
    }
    if color_type & PNG_COLOR_MASK_ALPHA == 0 && !has_trns {
        png.set_add_alpha(0xff, PNG_FILLER_AFTER)?; // opaque
    }
    png.set_interlace_handling(); // let the library assemble the seven Adam7 passes
    png.read_update_info(&mut info)?;
    // `info` now describes the rows as they will be delivered.
    assert_eq!((png.get_channels(&info), png.get_bit_depth(&info)), (4, 8));
    let rowbytes = png.get_rowbytes(&info);
    assert_eq!(rowbytes, ihdr.width as usize * 4);

    // 3. The pixels. `read_image` wants one buffer per row; `read_row` reads them one at a time.
    let mut rows = vec![vec![0u8; rowbytes]; ihdr.height as usize];
    let mut refs: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
    png.read_image(&mut refs)?;

    // 4. The chunks after the image data (late text, time), and the check of the file's end.
    png.read_end(Some(&mut info))?;
    for text in png.get_text(&info) {
        let value = text.text.as_deref().unwrap_or_default();
        println!(
            "text {:?}: {:?}",
            String::from_utf8_lossy(&text.key),
            String::from_utf8_lossy(value)
        );
    }

    let transparent = rows
        .iter()
        .flat_map(|r| r.as_chunks::<4>().0)
        .filter(|p| p[3] == 0)
        .count();
    println!(
        "decoded {} rows of RGBA; first pixel {:?}; {transparent} fully transparent pixels",
        rows.len(),
        &rows[0][..4]
    );

    if let Some(path) = args.next() {
        let mut pam = format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            ihdr.width, ihdr.height
        )
        .into_bytes();
        pam.extend(rows.iter().flatten());
        std::fs::write(&path, pam).expect("write");
        println!("wrote {path}");
    }
    Ok(())
}
