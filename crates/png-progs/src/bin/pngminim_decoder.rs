//! `contrib/pngminim/decoder` smoke program: `pngminim_decoder IN OUT` reads IN with the minimal decoder's
//! feature set (sequential read, expand, strip 16, default limits) and dumps the decoded rows to OUT.
// C: contrib/pngminim/decoder
use png_progs::common;
use png_progs::example::dump_bytes;
use png_progs::exutil::{argv_bytes, path_of};
use png_progs::pngminim::decoder;

fn main() {
    let argv = argv_bytes();
    let code = if argv.len() == 3 {
        match decoder(&argv[1]) {
            Ok(im) => match std::fs::write(path_of(&argv[2]), dump_bytes(&im)) {
                Ok(()) => 0,
                Err(_) => 3,
            },
            Err(_) => 1,
        }
    } else {
        png_progs::err!("usage: pngminim_decoder in.png out.dump\n");
        2
    };
    common::exit(code);
}
