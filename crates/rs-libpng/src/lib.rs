//! Pure-Rust port of libpng 1.6.59 (`pnggroup/libpng` tag v1.6.59, commit cd952f49f95bb27154ae77dbb103032d95f6e580),
//! on top of `rs-zlib`. Module paths mirror the C files (see PORTING.md): `png.c` -> [`png`], `pngrutil.c` ->
//! [`rutil`], ... `png_struct` is [`Png`], `png_info` is [`Info`]. Errors that libpng raises with `png_error()` (a
//! `longjmp` in C) are `Err(PngError)` here.
//!
//! The API is libpng's own, with the `png_` prefix dropped: `png_read_info(png_ptr, info_ptr)` is
//! [`Png::read_info`], `png_set_IHDR` is [`Png::set_IHDR`], `png_image_finish_read` is
//! [`simplified::Image::finish_read`]. The libpng manual applies; constants keep their C names (`PNG_COLOR_TYPE_RGB`,
//! `PNG_TRANSFORM_EXPAND`, ...) and are exported at the crate root.
//!
//! # Quick start
//!
//! The simplified API reads and writes whole images in a pixel layout of your choice:
//!
//! ```
//! use rs_libpng::simplified::{image_size, Image};
//! use rs_libpng::PNG_FORMAT_RGBA;
//!
//! let (width, height) = (4u32, 2u32);
//! let rgba: Vec<u8> = (0..width * height * 4).map(|i| (i * 7) as u8).collect();
//!
//! // write
//! let mut image = Image::new();
//! image.width = width;
//! image.height = height;
//! image.format = PNG_FORMAT_RGBA as u32;
//! let file: Vec<u8> = image.write_to_memory(false, &rgba, 0, None).expect("encode");
//! assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
//!
//! // read: the header first, then the pixels in the format asked for
//! let mut image = Image::new();
//! assert!(image.begin_read_from_memory(&file));
//! assert_eq!((image.width, image.height), (width, height));
//! image.format = PNG_FORMAT_RGBA as u32;
//! let mut pixels = vec![0u8; image_size(&image) as usize];
//! assert!(image.finish_read(&mut pixels, 0, None));
//! assert_eq!(pixels, rgba);
//!
//! // bad input is a message, not a panic
//! let mut image = Image::new();
//! assert!(!image.begin_read_from_memory(b"not a PNG"));
//! assert!(image.failed());
//! ```
//!
//! # Where things are
//!
//! | Task | Entry points |
//! |---|---|
//! | Read or write a whole image in one call, with format conversion | [`simplified::Image`]: `begin_read_from_memory` / `_file` / `_reader`, `finish_read`, `write_to_memory`, `write_to_file` |
//! | Read row by row, with full control | [`Png::create_read_struct`], [`Png::init_io_read`] or [`Png::set_read_fn`], [`Png::read_info`], [`Png::read_update_info`], [`Png::read_image`] or [`Png::read_row`], [`Png::read_end`] (module [`read`]) |
//! | Read everything into `Info` in one call | [`Png::read_png`], then [`Png::get_rows`] |
//! | Read as the bytes arrive | [`Png::set_progressive_read_fn`], [`Png::process_data`] (module [`pread`]) |
//! | Change what the reader delivers (8-bit, RGBA, BGR, gamma, background) | the `set_*` methods of [`rtran`] and [`trans`], called between `read_info` and `read_update_info` |
//! | Write row by row | [`Png::create_write_struct`], [`Png::init_io_write`] or [`Png::set_write_fn`], [`Png::set_IHDR`], [`Png::write_info`], [`Png::write_image`] or [`Png::write_row`], [`Png::write_end`] (module [`mod@write`]) |
//! | Write from `Info` in one call | [`Png::set_rows`], [`Png::write_png`] |
//! | Filters and compression | [`Png::set_filter`], [`Png::set_compression_level`] and the other `set_compression_*` |
//! | Metadata chunks (text, gamma, ICC, resolution, time, EXIF, ...) | `Png::set_*` in [`set`], `Png::get_*` in [`get`] |
//! | Unknown and private chunks | [`Png::set_keep_unknown_chunks`], [`Png::set_read_user_chunk_fn`], [`Png::set_unknown_chunks`] |
//! | Errors, warnings, limits | [`PngError`], [`Png::set_error_fn`], [`Png::set_user_limits`], [`Png::set_benign_errors`] |
//!
//! `crates/rs-libpng/tests/api_roundtrip.rs` uses each of these end to end, and `crates/rs-libpng/examples` has
//! runnable programs.
//!
//! # Conventions
//!
//! - A function that can raise a libpng error returns [`Result`]; the message is in [`PngError::message`]. The
//!   error handler given to `create_*_struct` (default: print `libpng error: ...` to stderr) has already run.
//!   Malformed input is an error, never a panic.
//! - Rows are byte slices in PNG layout: samples below 8 bits are packed, most significant bits first, and 16-bit
//!   samples are big-endian, unless a transform says otherwise.
//! - Callbacks are boxed closures ([`ReadFn`], [`WriteFn`], [`ProgRowFn`], ...) that receive the `Png` they belong
//!   to. The C user pointers (`io_ptr`, `error_ptr`, ...) are opaque `usize` tokens; pass 0.
//! - Functions with a status flag and out-parameters in C (`png_get_gAMA`) return `Option`.
#![deny(unsafe_code)]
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
