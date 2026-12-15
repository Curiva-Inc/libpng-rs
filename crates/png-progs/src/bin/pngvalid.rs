//! Rust port of `contrib/libtests/pngvalid.c`; see `png_progs::pngvalid`.
fn main() {
    let code = png_progs::pngvalid::run::main();
    png_progs::common::exit(code);
}
