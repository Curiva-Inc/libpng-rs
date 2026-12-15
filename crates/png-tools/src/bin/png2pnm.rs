//! Rust port of `contrib/pngminus/png2pnm.c`.
#![forbid(unsafe_code)]

fn main() {
    png_tools::pngminus::run_png2pnm()
}
