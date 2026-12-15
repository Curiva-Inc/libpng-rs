//! `contrib/pngminim/encoder` smoke program: `pngminim_encoder W H COLOR DEPTH XFORMS OUT` writes a test pattern with
//! the minimal encoder's feature set (write, invert_mono `i`, packing `p`; no ancillary chunks, no interlace).
// C: contrib/pngminim/encoder
use png_progs::common;
use png_progs::exutil::{argv_bytes, atol};
use png_progs::pngminim::encoder;

fn main() {
    let argv = argv_bytes();
    let code = if argv.len() == 7 {
        let xf = String::from_utf8_lossy(&argv[5]).into_owned();
        match encoder(
            &argv[6],
            atol(&argv[1]) as u32,
            atol(&argv[2]) as u32,
            atol(&argv[3]) as i32,
            atol(&argv[4]) as i32,
            &xf,
        ) {
            Ok(()) => 0,
            Err(_) => 1,
        }
    } else {
        png_progs::err!("usage: pngminim_encoder W H COLOR DEPTH XFORMS out.png\n");
        2
    };
    common::exit(code);
}
