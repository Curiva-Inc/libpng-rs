//! Rust port of `contrib/libtests/readpng.c`: read a PNG from stdin, row by row (trashing the row buffer each
//! time, for speed testing), then read to the end of the file.  Exit status 0 on success.
// C: contrib/libtests/readpng.c
#![forbid(unsafe_code)]

use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;

/// `read_png`: 1 on success, 0 on a libpng error (the message was already printed by the default handler).
// C: readpng.c:read_png
fn read_png(input: Box<dyn std::io::Read>) -> bool {
    let mut png = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => return false,
    };
    let mut info = None;

    // The `setjmp` branch: destroy the structures and return 0.
    let result = (|| -> Result<()> {
        png.init_io_read(input);

        info = png.create_info_struct();
        let info_ptr = match info.as_mut() {
            Some(i) => i,
            None => return Err(png.error("OOM allocating info structure")),
        };

        png.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0)?;

        png.read_info(info_ptr)?;

        {
            let rowbytes = png.get_rowbytes(info_ptr);

            // Failure to initialize these is harmless
            let mut row = vec![0u8; rowbytes];
            let mut display = vec![0u8; rowbytes];

            let height = png.get_image_height(info_ptr);
            let passes = png.set_interlace_handling();

            png.start_read_image()?;

            for _pass in 0..passes {
                let mut y = height;

                // NOTE: this trashes the row each time; interlace handling won't work, but this avoids memory
                // thrashing for speed testing.
                while y > 0 {
                    y -= 1;
                    png.read_row(Some(&mut row), Some(&mut display))?;
                }
            }
        }

        // Make sure to read to the end of the file:
        png.read_end(Some(info_ptr))?;
        Ok(())
    })();

    Png::destroy_read_struct(png, info, None);
    result.is_ok()
}

fn main() {
    // Exit code 0 on success.
    let ok = read_png(Box::new(std::io::stdin()));
    std::process::exit(if ok { 0 } else { 1 });
}
