//! Rust port of `contrib/examples/pngtopng.c`: read a PNG and write it out as 8-bit sRGB RGBA, with the simplified
//! API.
// C: contrib/examples/pngtopng.c

use png_progs::exutil::{argv_bytes, err_parts, path_of, try_alloc};
use png_progs::{common, err};
use rs_libpng::simplified::{image_size, Image};
use rs_libpng::PNG_FORMAT_RGBA;

fn run(argv: &[Vec<u8>]) -> i32 {
    let mut result = 1;

    if argv.len() == 3 {
        // Only the image structure version number needs to be set.
        let mut image = Image::new();

        if image.begin_read_from_file(&path_of(&argv[1])) {
            // Change this to try different formats!
            image.format = PNG_FORMAT_RGBA as u32;

            match try_alloc(image_size(&image) as usize) {
                Some(mut buffer) => {
                    if image.finish_read(&mut buffer, 0, None) {
                        if image.write_to_file(&path_of(&argv[2]), false, &buffer, 0, None) {
                            result = 0;
                        } else {
                            err_parts(&[
                                b"pngtopng: write ",
                                &argv[2],
                                b": ",
                                image.message_bytes(),
                                b"\n",
                            ]);
                        }
                    } else {
                        err_parts(&[
                            b"pngtopng: read ",
                            &argv[1],
                            b": ",
                            image.message_bytes(),
                            b"\n",
                        ]);
                    }
                }
                None => {
                    err!("pngtopng: out of memory: {} bytes\n", image_size(&image));
                    // libpng has not got to the point where it can do cleanup.
                    image.free();
                }
            }
        } else {
            // Failed to read the first argument:
            err_parts(&[b"pngtopng: ", &argv[1], b": ", image.message_bytes(), b"\n"]);
        }
    } else {
        // Wrong number of arguments
        err!("pngtopng: usage: pngtopng input-file output-file\n");
    }

    result
}

fn main() {
    let argv = argv_bytes();
    let r = run(&argv);
    common::exit(r);
}
