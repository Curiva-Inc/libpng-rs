//! Rust ports of the programs in libpng's `contrib/tools`, `contrib/pngminus` and `contrib/gregbook`.
//! Each program is a binary in `src/bin/`; this library holds the helpers they share.
#![forbid(unsafe_code)]

pub mod cutil;
pub mod srgb;
pub mod cfile;
pub mod pngminus;
pub mod gregbook;
pub mod fuzzers;
