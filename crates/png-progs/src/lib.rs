//! Rust ports of libpng's test programs (`pngtest.c`, `contrib/libtests/*.c`) and `contrib/examples/*.c`.
//! Each program is a binary in `src/bin/`; this library holds the helpers they share.
#![forbid(unsafe_code)]

pub mod common;
pub mod cstd;
pub mod example;
pub mod exutil;
pub mod pngminim;
pub mod pngvalid;
