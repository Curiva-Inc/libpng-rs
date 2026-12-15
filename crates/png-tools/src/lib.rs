//! Rust ports of the programs in libpng's `contrib/tools`, `contrib/pngminus` and `contrib/gregbook`.
//! Each program is a binary in `src/bin/`; this library holds the helpers they share.
#![forbid(unsafe_code)]

pub mod cfile;
pub mod cutil;
pub mod fuzzers;
pub mod gregbook;
pub mod pngfix;
mod pngfix_usage;
pub mod pngminus;
pub mod srgb;
