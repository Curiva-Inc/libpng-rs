//! Exports of png.c / pngset.c / pngtrans.c that no other capi module owns: `png_set_sig_bytes`, `png_set_option`,
//! `png_reset_zstream`, `png_handle_as_unknown`, `png_build_grayscale_palette`, `png_set_interlace_handling`,
//! `png_set_user_limits`, `png_set_compression_buffer_size`.
use crate::ffi::*;
use crate::util::*;
use rs_libpng::Color;
use std::os::raw::c_int;

// C: png.c:png_set_sig_bytes
#[no_mangle]
pub unsafe extern "C" fn png_set_sig_bytes(png_ptr: png_structp, num_bytes: c_int) {
    api(png_ptr, (), |s| s.png.set_sig_bytes(num_bytes))
}

// C: png.c:png_set_option
#[no_mangle]
pub unsafe extern "C" fn png_set_option(png_ptr: png_structp, option: c_int, onoff: c_int) -> c_int {
    api(png_ptr, rs_libpng::PNG_OPTION_INVALID, |s| Ok(s.png.set_option(option, onoff)))
}

// C: png.c:png_reset_zstream
#[no_mangle]
pub unsafe extern "C" fn png_reset_zstream(png_ptr: png_structp) -> c_int {
    api(png_ptr, rs_zlib::Z_STREAM_ERROR, |s| Ok(s.png.reset_zstream()))
}

// C: png.c:png_handle_as_unknown
#[no_mangle]
pub unsafe extern "C" fn png_handle_as_unknown(png_ptr: png_structp, chunk_name: *const u8) -> c_int {
    if png_ptr.is_null() || chunk_name.is_null() {
        return rs_libpng::PNG_HANDLE_CHUNK_AS_DEFAULT;
    }
    let name = std::slice::from_raw_parts(chunk_name, 4);
    (*png_ptr).png.handle_as_unknown(name)
}

// C: png.c:png_build_grayscale_palette
#[no_mangle]
pub unsafe extern "C" fn png_build_grayscale_palette(bit_depth: c_int, palette: *mut Color) {
    if palette.is_null() {
        return;
    }
    let n = match bit_depth {
        1 => 2,
        2 => 4,
        4 => 16,
        8 => 256,
        _ => return,
    };
    // SAFETY: the application's palette has `1 << bit_depth` entries (png.h).
    rs_libpng::png::build_grayscale_palette(bit_depth, std::slice::from_raw_parts_mut(palette, n));
}

// C: pngtrans.c:png_set_interlace_handling
#[no_mangle]
pub unsafe extern "C" fn png_set_interlace_handling(png_ptr: png_structp) -> c_int {
    if png_ptr.is_null() {
        return 1;
    }
    (*png_ptr).png.set_interlace_handling()
}

// C: pngset.c:png_set_user_limits
#[no_mangle]
pub unsafe extern "C" fn png_set_user_limits(png_ptr: png_structp, user_width_max: u32, user_height_max: u32) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_user_limits(user_width_max, user_height_max);
}

// C: pngset.c:png_set_compression_buffer_size
#[no_mangle]
pub unsafe extern "C" fn png_set_compression_buffer_size(png_ptr: png_structp, size: usize) {
    api(png_ptr, (), |s| s.png.set_compression_buffer_size(size))
}
