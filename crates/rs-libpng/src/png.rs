//! png.c: struct creation/destruction, CRC, IHDR checks, colour-space, gamma helper maths. Owner: worker "png".
//! (`png_image_free*` / `png_image_error` live in `simplified`.)
//!
//! Layout: this file holds everything of png.c that is not a large self-contained block; the ICC / chromaticity code,
//! the ASCII float helpers, the gamma maths and tables and the sRGB tables are submodules re-exported here, so every
//! function is reachable as `crate::png::<name>` (free functions) or `Png::<name>` (methods).
use crate::consts::*;
use crate::error::*;
use crate::types::*;

pub mod fp;
pub mod gamma;
pub mod icc;
pub mod srgb;

pub use fp::*;
pub use gamma::*;
pub use icc::*;
pub use srgb::*;

/// `PNG_LIBPNG_VER_STRING`
pub const PNG_LIBPNG_VER_STRING: &str = "1.6.59";
/// `PNG_HEADER_VERSION_STRING`
pub const PNG_HEADER_VERSION_STRING: &str = " libpng version 1.6.59\n";

/// `png_sig_cmp`: memcmp-style comparison of `sig[start..]` against the PNG signature.
// C: png.c:png_sig_cmp
pub fn sig_cmp(sig: &[u8], start: usize, num_to_check: usize) -> i32 {
    todo!()
}

/// `png_get_copyright`
// C: png.c:png_get_copyright
pub fn get_copyright() -> &'static str {
    todo!()
}
/// `png_get_libpng_ver`
// C: png.c:png_get_libpng_ver
pub fn get_libpng_ver() -> &'static str {
    todo!()
}
/// `png_get_header_ver`
// C: png.c:png_get_header_ver
pub fn get_header_ver() -> &'static str {
    todo!()
}
/// `png_get_header_version`
// C: png.c:png_get_header_version
pub fn get_header_version() -> &'static str {
    todo!()
}
/// `png_access_version_number`
// C: png.c:png_access_version_number
pub fn access_version_number() -> u32 {
    todo!()
}

/// `png_save_uint_32` (pngwutil.c in C, listed in the png.c assignment): big-endian store.
// C: pngwutil.c:png_save_uint_32
pub fn save_uint_32(buf: &mut [u8], i: u32) {
    todo!()
}
/// `png_save_uint_16`
// C: pngwutil.c:png_save_uint_16
pub fn save_uint_16(buf: &mut [u8], i: u32) {
    todo!()
}
/// `png_save_int_32`
// C: png.c:png_save_int_32
pub fn save_int_32(buf: &mut [u8], i: i32) {
    todo!()
}

/// `png_convert_to_rfc1123_buffer`: writes the NUL-terminated string into `out`, false on an invalid time.
// C: png.c:png_convert_to_rfc1123_buffer
pub fn convert_to_rfc1123_buffer(out: &mut [u8; 29], ptime: &Time) -> bool {
    todo!()
}

/// `png_build_grayscale_palette`
// C: png.c:png_build_grayscale_palette
pub fn build_grayscale_palette(bit_depth: i32, palette: &mut [Color]) {
    todo!()
}

/// `png_info_init_3` (the C compares `sizeof(png_info)` with the caller's struct size; the C-ABI crate passes the
/// size of the C struct it was built against as `sizeof_png_info`).
// C: png.c:png_info_init_3
pub fn info_init_3(info: &mut Option<Box<Info>>, png_info_struct_size: usize, sizeof_png_info: usize) {
    todo!()
}
/// The `memset(info_ptr, 0, sizeof *info_ptr)` part of `png_info_init_3`.
// C: png.c:png_info_init_3
pub fn info_init(info: &mut Info) {
    todo!()
}

impl Png {
    /// `png_set_sig_bytes`
    // C: png.c:png_set_sig_bytes
    pub fn set_sig_bytes(&mut self, num_bytes: i32) -> Result<()> {
        todo!()
    }

    /// `png_zalloc` (zlib allocator): `None` on overflow or allocation failure.
    // C: png.c:png_zalloc
    pub fn zalloc(&mut self, items: u32, size: u32) -> Option<Vec<u8>> {
        todo!()
    }

    /// `png_reset_crc`
    // C: png.c:png_reset_crc
    pub fn reset_crc(&mut self) {
        todo!()
    }

    /// `png_calculate_crc`
    // C: png.c:png_calculate_crc
    pub fn calculate_crc(&mut self, ptr: &[u8]) {
        todo!()
    }

    /// `png_user_version_check`: false when the library versions mismatch (a warning has been issued).
    // C: png.c:png_user_version_check
    pub fn user_version_check(&mut self, user_png_ver: Option<&str>) -> bool {
        todo!()
    }

    /// `png_create_png_struct` (`user_png_ver` NULL is [`Png::create_png_struct_opt`]).
    // C: png.c:png_create_png_struct
    pub fn create_png_struct(
        is_read: bool,
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Box<Png>> {
        todo!()
    }
    /// `png_create_png_struct` with a possibly NULL version string.
    // C: png.c:png_create_png_struct
    pub fn create_png_struct_opt(
        is_read: bool,
        user_png_ver: Option<&str>,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Box<Png>> {
        todo!()
    }

    /// `png_destroy_png_struct`
    // C: png.c (pngmem.c:png_destroy_png_struct)
    pub fn destroy_png_struct(self: Box<Png>) {
        todo!()
    }

    /// `png_create_info_struct`
    // C: png.c:png_create_info_struct
    pub fn create_info_struct(&self) -> Option<Box<Info>> {
        todo!()
    }

    /// `png_destroy_info_struct`
    // C: png.c:png_destroy_info_struct
    pub fn destroy_info_struct(&self, info: &mut Option<Box<Info>>) {
        todo!()
    }

    /// `png_data_freer`
    // C: png.c:png_data_freer
    pub fn data_freer(&mut self, info: &mut Info, freer: i32, mask: u32) -> Result<()> {
        todo!()
    }

    /// `png_free_data` (`num == -1`: all items).
    // C: png.c:png_free_data
    pub fn free_data(&self, info: &mut Info, mask: u32, num: i32) {
        todo!()
    }

    /// `png_get_io_ptr`
    // C: png.c:png_get_io_ptr
    pub fn get_io_ptr(&self) -> usize {
        todo!()
    }

    /// `png_init_io`: only the non-stdio part (stores the opaque io token).
    // C: png.c:png_init_io
    pub fn init_io(&mut self, io_ptr: usize) {
        todo!()
    }

    /// `png_convert_to_rfc1123` (deprecated API): the string without NUL, `None` for an invalid time (after a warning).
    // C: png.c:png_convert_to_rfc1123
    pub fn convert_to_rfc1123(&mut self, ptime: &Time) -> Option<Vec<u8>> {
        todo!()
    }

    /// `png_get_copyright` etc. as methods.
    pub fn get_copyright(&self) -> &'static str {
        get_copyright()
    }
    pub fn get_libpng_ver(&self) -> &'static str {
        get_libpng_ver()
    }
    pub fn get_header_ver(&self) -> &'static str {
        get_header_ver()
    }
    pub fn get_header_version(&self) -> &'static str {
        get_header_version()
    }

    /// `png_handle_as_unknown`: the "keep" value of `chunk_name` (first 4 bytes) or `PNG_HANDLE_CHUNK_AS_DEFAULT`.
    // C: png.c:png_handle_as_unknown
    pub fn handle_as_unknown(&self, chunk_name: &[u8]) -> i32 {
        todo!()
    }

    /// `png_chunk_unknown_handling`
    // C: png.c:png_chunk_unknown_handling
    pub fn chunk_unknown_handling(&self, chunk_name: u32) -> i32 {
        todo!()
    }

    /// `png_reset_zstream`: `inflateReset` of the embedded stream (`Z_STREAM_ERROR` when not initialised).
    // C: png.c:png_reset_zstream
    pub fn reset_zstream(&mut self) -> i32 {
        todo!()
    }

    /// `png_zstream_error`: make `zstream.msg` hold a message for `ret`.
    // C: png.c:png_zstream_error
    pub fn zstream_error(&mut self, ret: i32) {
        todo!()
    }

    /// `png_check_IHDR`
    // C: png.c:png_check_IHDR
    pub fn check_ihdr(
        &mut self,
        width: u32,
        height: u32,
        bit_depth: i32,
        color_type: i32,
        interlace_type: i32,
        compression_type: i32,
        filter_type: i32,
    ) -> Result<()> {
        todo!()
    }

    /// `png_set_option`: returns the previous setting (`PNG_OPTION_*`) or `PNG_OPTION_INVALID`.
    // C: png.c:png_set_option
    pub fn set_option(&mut self, option: i32, onoff: i32) -> i32 {
        todo!()
    }
}
