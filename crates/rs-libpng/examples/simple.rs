//! Write an RGBA image to a PNG and read it back with the simplified API (`png_image_*` in C): one struct,
//! one call each way, and the library converts to whatever pixel layout you ask for.
//!
//! ```text
//! cargo run --release -p libpng-rs --example simple [output.png]
//! ```

use rs_libpng::simplified::{image_size, Image};
use rs_libpng::{PNG_FORMAT_GRAY, PNG_FORMAT_RGBA};

fn main() {
    // A 256x160 RGBA gradient, rows tightly packed, with a transparency ramp on the right.
    let (width, height) = (256u32, 160u32);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let alpha = if x < 128 { 255 } else { 255 - (x - 128) * 2 };
            rgba.extend_from_slice(&[
                x as u8,
                (y * 255 / (height - 1)) as u8,
                ((x + y) / 2) as u8,
                alpha as u8,
            ]);
        }
    }

    // Write: describe the buffer, then one call. `row_stride` 0 means "rows are width * channels apart".
    let mut image = Image::new();
    image.width = width;
    image.height = height;
    image.format = PNG_FORMAT_RGBA as u32;
    let png = match image.write_to_memory(false, &rgba, 0, None) {
        Some(bytes) => bytes,
        None => panic!(
            "write failed: {}",
            String::from_utf8_lossy(image.message_bytes())
        ),
    };
    println!("raw {} bytes, PNG {} bytes", rgba.len(), png.len());

    // Read: the first call reads the header, the second decodes into the format chosen in between.
    let mut image = Image::new();
    if !image.begin_read_from_memory(&png) {
        panic!(
            "not a PNG: {}",
            String::from_utf8_lossy(image.message_bytes())
        );
    }
    println!(
        "{}x{}, file format {:#x}",
        image.width, image.height, image.format
    );
    image.format = PNG_FORMAT_RGBA as u32;
    let mut back = vec![0u8; image_size(&image) as usize];
    if !image.finish_read(&mut back, 0, None) {
        panic!(
            "decode failed: {}",
            String::from_utf8_lossy(image.message_bytes())
        );
    }
    assert_eq!(back, rgba, "PNG is lossless");
    println!("round trip is exact");

    // The same file as 8-bit grey: colour is converted and the alpha channel is removed by compositing
    // (`Image::finish_read_with_background` takes the colour to composite onto).
    let mut image = Image::new();
    assert!(image.begin_read_from_memory(&png));
    image.format = PNG_FORMAT_GRAY as u32;
    let mut gray = vec![0u8; image_size(&image) as usize];
    assert!(image.finish_read(&mut gray, 0, None));
    println!(
        "as grey: {} bytes, first row starts {:?}",
        gray.len(),
        &gray[..4]
    );

    if let Some(path) = std::env::args().nth(1) {
        std::fs::write(&path, &png).expect("write");
        println!("wrote {path}");
    }
}
