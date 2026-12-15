//! Rust port of `contrib/pngminus/pnm2png.c`.
#![forbid(unsafe_code)]

fn main() {
    png_tools::pngminus::run_pnm2png()
}
