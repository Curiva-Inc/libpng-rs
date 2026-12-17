//! Store and read the metadata chunks of a PNG: text (plain, compressed, international), modification time,
//! resolution, gamma, sRGB, background colour, EXIF and a private chunk of your own.
//!
//! ```text
//! cargo run --release -p rs-libpng --example metadata [input.png]
//! ```
//!
//! Without an input file a small PNG carrying all of these is made in memory and then inspected.

use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

fn text(compression: i32, key: &str, value: &str) -> Text {
    Text {
        compression,
        key: key.into(),
        text: Some(value.into()),
        ..Default::default()
    }
}

fn test_file() -> Result<Vec<u8>> {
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
        16,
        16,
        8,
        PNG_COLOR_TYPE_RGB as i32,
        PNG_INTERLACE_NONE,
        0,
        0,
    )?;

    // Everything set on `info` before write_info goes in front of the image data.
    png.set_sRGB_gAMA_and_cHRM(&mut info, PNG_sRGB_INTENT_PERCEPTUAL);
    png.set_pHYs(&mut info, 11811, 11811, PNG_RESOLUTION_METER as i32); // 300 dpi
    png.set_bKGD(
        &mut info,
        &Color16 {
            red: 255,
            green: 255,
            blue: 255,
            ..Default::default()
        },
    );
    let mut time = Time::default();
    rs_libpng::write::convert_from_time_t(&mut time, 1_700_000_000);
    png.set_tIME(&mut info, &time);
    png.set_eXIf_1(&mut info, b"MM\0\x2a\0\0\0\x08\0\0"); // an empty big-endian TIFF directory
    let mut title = text(PNG_ITXT_COMPRESSION_NONE, "Title", "Grüße aus Zürich");
    title.lang = Some("de".into());
    title.lang_key = Some("Titel".into());
    png.set_text(
        &mut info,
        &[
            text(
                PNG_TEXT_COMPRESSION_NONE,
                "Software",
                "rs-libpng metadata example",
            ),
            text(
                PNG_TEXT_COMPRESSION_zTXt,
                "Description",
                &"compressed text ".repeat(20),
            ),
            title,
        ],
    )?;
    // A chunk type of your own: lower-case first letter = ancillary, lower-case second = private.
    let private = UnknownChunk {
        name: *b"exMp\0",
        data: b"application data".to_vec(),
        location: PNG_HAVE_IHDR as u8,
    };
    png.set_unknown_chunks(&mut info, &[private])?;
    png.write_info(&mut info)?;

    for y in 0..16u8 {
        let row: Vec<u8> = (0..16u8).flat_map(|x| [x * 16, y * 16, 128]).collect();
        png.write_row(&row)?;
    }

    // Chunks set on a second `Info` and passed to write_end go after the image data.
    let mut end_info = Info::new();
    png.set_text(
        &mut end_info,
        &[text(
            PNG_TEXT_COMPRESSION_NONE,
            "Comment",
            "written after the pixels",
        )],
    )?;
    png.write_end(Some(&mut end_info))?;
    let file = out.borrow().clone();
    Ok(file)
}

fn main() -> Result<()> {
    let file = match std::env::args().nth(1) {
        Some(path) => std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")),
        None => test_file()?,
    };

    let mut png =
        Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();
    png.init_io_read(Box::new(std::io::Cursor::new(file)));
    // Chunks the library does not know are dropped unless it is told to keep them.
    png.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0)?;
    // read_png = read_info + read_image + read_end: afterwards `info` holds every chunk of the file.
    png.read_png(&mut info, PNG_TRANSFORM_IDENTITY)?;

    let ihdr = png.get_IHDR(&info)?;
    println!(
        "{}x{}, colour type {}, {} bits",
        ihdr.width, ihdr.height, ihdr.color_type, ihdr.bit_depth
    );

    // Each getter returns `None` when the file has no such chunk.
    if let Some(intent) = png.get_sRGB(&info) {
        println!("sRGB, rendering intent {intent}");
    }
    if let Some(gamma) = png.get_gAMA(&info) {
        println!("gamma {gamma:.5}");
    }
    if let Some(c) = png.get_cHRM(&info) {
        println!("white point ({:.4}, {:.4})", c.whitex, c.whitey);
    }
    if let Some((x, y, unit)) = png.get_pHYs(&info) {
        let unit = if unit == PNG_RESOLUTION_METER as i32 {
            "metre"
        } else {
            "unit"
        };
        println!(
            "{x} x {y} pixels per {unit} ({} dpi)",
            png.get_x_pixels_per_inch(&info)
        );
    }
    if let Some(bg) = png.get_bKGD(&info) {
        println!("background ({}, {}, {})", bg.red, bg.green, bg.blue);
    }
    if let Some(t) = png.get_tIME(&info) {
        println!(
            "modified {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        );
    }
    if let Some((len, _exif)) = png.get_eXIf_1(&info) {
        println!("EXIF, {len} bytes");
    }
    if let Some(icc) = png.get_iCCP(&info) {
        println!(
            "ICC profile {:?}, {} bytes",
            String::from_utf8_lossy(icc.name),
            icc.proflen
        );
    }
    for t in png.get_text(&info) {
        let kind = if t.compression == PNG_TEXT_COMPRESSION_NONE {
            "tEXt"
        } else if t.compression == PNG_TEXT_COMPRESSION_zTXt {
            "zTXt"
        } else {
            "iTXt"
        };
        let value = String::from_utf8_lossy(t.text.as_deref().unwrap_or_default());
        let short: String = value.chars().take(40).collect();
        let more = if value.chars().count() > 40 {
            "..."
        } else {
            ""
        };
        let lang = t.lang.as_deref().filter(|l| !l.is_empty());
        let lang = lang
            .map(|l| format!(" [{}]", String::from_utf8_lossy(l)))
            .unwrap_or_default();
        println!(
            "{kind} {}{lang}: {short}{more}",
            String::from_utf8_lossy(&t.key)
        );
    }
    for chunk in png.get_unknown_chunks(&info) {
        println!(
            "unknown chunk {}, {} bytes",
            String::from_utf8_lossy(&chunk.name[..4]),
            chunk.data.len()
        );
    }
    Ok(())
}
