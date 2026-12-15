//! Pure-Rust port of libpng 1.6.59 (`pnggroup/libpng` tag v1.6.59, commit cd952f49f95bb27154ae77dbb103032d95f6e580),
//! on top of `rs-zlib`. Module paths mirror the C files (see PORTING.md): `png.c` -> [`png`], `pngrutil.c` ->
//! [`rutil`], ... `png_struct` is [`Png`], `png_info` is [`Info`]. Errors that libpng raises with `png_error()` (a
//! `longjmp` in C) are `Err(PngError)` here.
#![forbid(unsafe_code)]
#![allow(
    non_upper_case_globals,
    non_snake_case,
    clippy::manual_range_contains,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::needless_range_loop,
    clippy::manual_is_multiple_of,
    clippy::needless_late_init,
    clippy::collapsible_else_if,
    clippy::identity_op
)]

pub mod consts;
pub mod error;
pub mod types;

pub mod get;
pub mod mem;
pub mod png;
pub mod pread;
pub mod read;
pub mod rio;
pub mod rrow;
pub mod rtran;
pub mod rutil;
pub mod set;
pub mod simd;
pub mod simplified;
pub mod trans;
pub mod wio;
pub mod write;
pub mod wtran;
pub mod wutil;

pub use consts::*;
pub use error::*;
pub use types::*;
