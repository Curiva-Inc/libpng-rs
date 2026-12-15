//! png.c exports that no other capi module owns: `png_set_sig_bytes`, `png_reset_zstream`.
use crate::ffi::*;
use crate::util::*;
use std::os::raw::c_int;

// C: png.c:png_set_sig_bytes
#[no_mangle]
pub unsafe extern "C" fn png_set_sig_bytes(png_ptr: png_structp, num_bytes: c_int) {
    api(png_ptr, (), |s| s.png.set_sig_bytes(num_bytes))
}

// C: png.c:png_reset_zstream
#[no_mangle]
pub unsafe extern "C" fn png_reset_zstream(png_ptr: png_structp) -> c_int {
    api(png_ptr, rs_zlib::Z_STREAM_ERROR, |s| {
        Ok(s.png.reset_zstream())
    })
}
