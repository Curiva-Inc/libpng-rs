//! Rust port of `contrib/gregbook/wpng.c`.
#![forbid(unsafe_code)]

fn main() {
    png_tools::gregbook::wpng::run_wpng()
}
