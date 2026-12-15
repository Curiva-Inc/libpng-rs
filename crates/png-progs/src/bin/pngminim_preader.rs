//! `contrib/pngminim/preader` smoke program: `pngminim_preader CHUNK IN OUT` progressively reads IN (CHUNK bytes at a
//! time) with the minimal progressive reader's feature set (expand, strip 16, gray to RGB, gamma, bKGD) and dumps the
//! rows to OUT.
// C: contrib/pngminim/preader
use png_progs::common;
use png_progs::exutil::{argv_bytes, atol, path_of};
use png_progs::pngminim::{preader, preader_dump};

fn main() {
    let argv = argv_bytes();
    let code = if argv.len() == 4 {
        match preader(&argv[2], atol(&argv[1]).max(0) as usize) {
            Ok((im, bg)) => match std::fs::write(path_of(&argv[3]), preader_dump(&im, bg)) {
                Ok(()) => 0,
                Err(_) => 3,
            },
            Err(_) => 1,
        }
    } else {
        png_progs::err!("usage: pngminim_preader chunk in.png out.dump\n");
        2
    };
    common::exit(code);
}
