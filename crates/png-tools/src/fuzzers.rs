//! Ports of the libFuzzer harness bodies of `contrib/oss-fuzz/*.cc` as plain `fn fuzz_one(data: &[u8])` entry points
//! (no libFuzzer, no `nalloc` allocation-failure injection). Each harness lives in its own module; [`fuzz_all`] runs
//! every one of them. Like the C they never report anything: a libpng error is the normal "reject" outcome, a Rust
//! panic is a bug (the `fuzz_corpus` binary exits non-zero for it).
// C: contrib/oss-fuzz/libpng_{read,readapi,colormap,transformations}_fuzzer.cc

use rs_libpng::simplified::Image;
use rs_libpng::*;

/// `PNG_IMAGE_SIZE(image)` as the `size_t` the C macro evaluates to on LP64 (component size is a `sizeof`).
fn image_size_t(image: &Image) -> u64 {
    let comp = rs_libpng::simplified::image_pixel_component_size(image.format) as u64;
    let stride =
        rs_libpng::simplified::image_pixel_channels(image.format).wrapping_mul(image.width) as u64;
    comp.wrapping_mul(image.height as u64).wrapping_mul(stride)
}

/// `std::vector<png_byte> buffer(n)`: `None` where the C++ would throw `std::bad_alloc` (and abort the fuzzer).
fn alloc_zeroed(n: u64) -> Option<Vec<u8>> {
    if n > usize::MAX as u64 {
        return None;
    }
    let mut v: Vec<u8> = Vec::new();
    v.try_reserve_exact(n as usize).ok()?;
    v.resize(n as usize, 0);
    Some(v)
}

/// The memory-buffer read callback shared by the harnesses (`BufState` / `png_mem_buffer`): a request beyond the
/// remaining data is `png_error (png_ptr, <msg>)`.
fn buffer_reader(data: Vec<u8>, start: usize, msg: &'static str) -> ReadFn {
    let mut pos = start;
    Box::new(move |png: &mut Png, out: &mut [u8]| -> Result<()> {
        let length = out.len();
        if length > data.len() - pos.min(data.len()) {
            return Err(png.error(msg));
        }
        out.copy_from_slice(&data[pos..pos + length]);
        pos += length;
        Ok(())
    })
}

/// `libpng_read_fuzzer.cc`
pub mod read_fuzzer {
    use super::*;

    const PNG_HEADER_SIZE: usize = 8;

    // C: libpng_read_fuzzer.cc:LLVMFuzzerTestOneInput
    pub fn fuzz_one(data: &[u8]) {
        if data.len() < PNG_HEADER_SIZE {
            return;
        }
        if rs_libpng::png::sig_cmp(data, 0, PNG_HEADER_SIZE) != 0 {
            // not a PNG.
            return;
        }
        let mut png = match Png::create_read_struct(rs_libpng::png::get_libpng_ver(), 0, None, None)
        {
            Some(p) => p,
            None => return,
        };
        let mut info = match png.create_info_struct() {
            Some(i) => i,
            None => return,
        };
        let mut end_info = match png.create_info_struct() {
            Some(i) => i,
            None => return,
        };

        // Use a custom allocator that fails for large allocations to avoid OOM (`limited_malloc`: size > 8000000).
        png.alloc_limit = 8_000_000;

        png.set_crc_action(PNG_CRC_QUIET_USE, PNG_CRC_QUIET_USE);
        // PNG_IGNORE_ADLER32 is defined with PNG_SET_OPTION_SUPPORTED (on in the default configuration)
        png.set_option(PNG_IGNORE_ADLER32 as i32, PNG_OPTION_ON);

        // Setting up reading from buffer.
        png.set_read_fn(
            0,
            Some(buffer_reader(data.to_vec(), PNG_HEADER_SIZE, "read error")),
        );

        let ok = (|| -> Result<bool> {
            if png.set_sig_bytes(PNG_HEADER_SIZE as i32).is_err() {
                return Ok(false);
            }
            // Reading.
            png.read_info(&mut info)?;

            let ihdr = png.get_IHDR(&info)?;
            let (width, height) = (ihdr.width, ihdr.height);

            // This is going to be too slow.
            if width != 0 && height > 100000000 / width {
                return Ok(false);
            }

            // Set several transforms that browsers typically use:
            png.set_gray_to_rgb()?;
            png.set_expand()?;
            png.set_packing();
            png.set_scale_16()?;
            png.set_tRNS_to_alpha()?;

            let passes = png.set_interlace_handling();

            png.read_update_info(&mut info)?;

            let mut row = png.malloc(png.get_rowbytes(&info))?;

            for _pass in 0..passes {
                for _y in 0..height {
                    png.read_row(Some(&mut row), None)?;
                }
            }

            png.read_end(Some(&mut end_info))?;
            Ok(true)
        })();
        drop((info, end_info));
        drop(png);
        if !matches!(ok, Ok(true)) {
            return;
        }

        // Simplified READ API
        let mut image = Image::new();
        image.version = PNG_IMAGE_VERSION as u32;
        if !image.begin_read_from_memory(data) {
            return;
        }
        image.format = PNG_FORMAT_RGBA as u32;
        if let Some(mut buffer) = alloc_zeroed(image_size_t(&image)) {
            image.finish_read(&mut buffer, 0, None);
        }
    }
}

/// `libpng_readapi_fuzzer.cc`
pub mod readapi_fuzzer {
    use super::*;

    // C: libpng_readapi_fuzzer.cc:test_png_read_png_api
    fn test_png_read_png_api(data: &[u8]) {
        let mut png = match Png::create_read_struct(rs_libpng::png::get_libpng_ver(), 0, None, None)
        {
            Some(p) => p,
            None => return,
        };
        let mut info = match png.create_info_struct() {
            Some(i) => i,
            None => return,
        };
        png.set_read_fn(0, Some(buffer_reader(data.to_vec(), 0, "Read error")));
        // Use png_read_png with transform flags
        let _ = png.read_png(
            &mut info,
            PNG_TRANSFORM_SCALE_16 | PNG_TRANSFORM_PACKING | PNG_TRANSFORM_EXPAND,
        );
    }

    // C: libpng_readapi_fuzzer.cc:LLVMFuzzerTestOneInput
    pub fn fuzz_one(data: &[u8]) {
        if data.len() < 8 {
            return;
        }
        test_png_read_png_api(data);
    }
}

/// `libpng_colormap_fuzzer.cc`
pub mod colormap_fuzzer {
    use super::*;

    // C: libpng_colormap_fuzzer.cc:test_png_image_colormap
    fn test_png_image_colormap(data: &[u8]) {
        let mut image = Image::new();
        image.version = PNG_IMAGE_VERSION as u32;

        if !image.begin_read_from_memory(data) {
            return;
        }

        // Limit image size for performance
        if image.width > 1024 || image.height > 1024 {
            image.free();
            return;
        }

        // Test different colormap formats to trigger uncovered functions
        let formats: [i32; 6] = [
            PNG_FORMAT_GRAY,
            PNG_FORMAT_GA,
            PNG_FORMAT_RGB,
            PNG_FORMAT_RGBA,
            PNG_FORMAT_RGB_COLORMAP,
            PNG_FORMAT_RGBA_COLORMAP,
        ];

        for (i, fmt) in formats.iter().enumerate() {
            image.format = *fmt as u32;

            let buffer_size = image_size_t(&image);
            if buffer_size > 0 && buffer_size < 5 * 1024 * 1024 {
                // Limit to 5MB
                let mut img_buffer = vec![0u8; buffer_size as usize];
                if image.format & PNG_FORMAT_FLAG_COLORMAP as u32 != 0 {
                    let cm_size = rs_libpng::simplified::image_colormap_size(&image) as usize;
                    let mut colormap = vec![0u8; cm_size];
                    // This triggers png_image_finish_read and colormap generation
                    image.finish_read(&mut img_buffer, 0, Some(&mut colormap));
                } else {
                    image.finish_read(&mut img_buffer, 0, None);
                }
            }

            // Reset for next format
            if i < 5 {
                image.free();
                image = Image::new();
                image.version = PNG_IMAGE_VERSION as u32;
                if !image.begin_read_from_memory(data) {
                    break;
                }
            }
        }

        image.free();
    }

    // C: libpng_colormap_fuzzer.cc:LLVMFuzzerTestOneInput
    pub fn fuzz_one(data: &[u8]) {
        if data.len() < 8 {
            return;
        }
        // Test 2: PNG image API with colormap processing
        test_png_image_colormap(data);
    }
}

/// `libpng_transformations_fuzzer.cc`
pub mod transformations_fuzzer {
    use super::*;

    // C: libpng_transformations_fuzzer.cc:test_png_transformations
    fn test_png_transformations(data: &[u8]) {
        let mut png = match Png::create_read_struct(rs_libpng::png::get_libpng_ver(), 0, None, None)
        {
            Some(p) => p,
            None => return,
        };
        let mut info = match png.create_info_struct() {
            Some(i) => i,
            None => return,
        };
        png.set_read_fn(0, Some(buffer_reader(data.to_vec(), 0, "Read error")));

        let _ = (|| -> Result<()> {
            png.read_info(&mut info)?;

            let width = png.get_image_width(&info) as i32;
            let height = png.get_image_height(&info) as i32;
            let color_type = png.get_color_type(&info) as i32;
            let bit_depth = png.get_bit_depth(&info) as i32;

            // Sanity check dimensions
            if width <= 0 || height <= 0 || width > 2048 || height > 2048 {
                return Ok(());
            }

            // Target 1: 16-bit depth processing (triggers png_do_chop)
            if bit_depth == 16 {
                png.set_scale_16()?;
            }

            // Target 2: Color quantization (triggers png_do_quantize)
            if color_type == PNG_COLOR_TYPE_RGB as i32
                || color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32
            {
                let mut palette: Vec<Color> = (0..256)
                    .map(|i| Color {
                        red: i as u8,
                        green: i as u8,
                        blue: i as u8,
                    })
                    .collect();
                png.set_quantize(&mut palette, 256, 256, None, 0)?;
            }

            // Target 3: Alpha channel transformations
            if color_type & PNG_COLOR_MASK_ALPHA as i32 != 0 {
                png.set_invert_alpha(); // png_do_read_invert_alpha
                png.set_swap_alpha(); // png_do_read_swap_alpha
            }

            // Target 4: Bit shifting (triggers png_do_unshift)
            if bit_depth < 8 {
                png.set_packing();
            }

            // Target 5: Alpha encoding (triggers png_do_encode_alpha)
            png.set_alpha_mode(PNG_ALPHA_STANDARD, PNG_GAMMA_LINEAR as f64)?;

            // Update transformations
            png.read_update_info(&mut info)?;

            // Read image data to execute transformations
            let rowbytes = png.get_rowbytes(&info);
            let mut row: Vec<u8> = Vec::new();
            if row.try_reserve_exact(rowbytes).is_ok() {
                row.resize(rowbytes, 0);
                let mut y = 0;
                while y < height && y < 100 {
                    // Limit rows for performance
                    png.read_row(Some(&mut row), None)?;
                    y += 1;
                }
            }
            Ok(())
        })();
    }

    // C: libpng_transformations_fuzzer.cc:LLVMFuzzerTestOneInput
    pub fn fuzz_one(data: &[u8]) {
        if data.len() < 8 {
            return;
        }
        // Test 1: Standard PNG reading with transformations
        test_png_transformations(data);
    }
}

/// A harness entry point.
pub type HarnessFn = fn(&[u8]);

/// The four harnesses by name (`read`, `readapi`, `colormap`, `transformations`).
pub const HARNESSES: [(&str, HarnessFn); 4] = [
    ("read", read_fuzzer::fuzz_one),
    ("readapi", readapi_fuzzer::fuzz_one),
    ("colormap", colormap_fuzzer::fuzz_one),
    ("transformations", transformations_fuzzer::fuzz_one),
];

/// Runs every harness on `data`.
pub fn fuzz_all(data: &[u8]) {
    for (_, f) in HARNESSES {
        f(data);
    }
}
