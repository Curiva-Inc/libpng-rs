//! Bindings to `csrc/png_rs_shim.c` (setjmp/longjmp plumbing). The C side declares the handles as `void *`; the ABI is
//! identical to the typed pointers used here.
use crate::ffi::*;
use std::os::raw::{c_char, c_int, c_void};

#[allow(improper_ctypes)]
extern "C" {
    /// `png_longjmp` semantics: jump to the guard of `png` if a user callback is running, else call
    /// `longjmp_fn(buf, val)`, else `abort()`.  Never returns.
    pub fn png_rs_raise(
        png: png_structp,
        longjmp_fn: png_longjmp_ptr,
        buf: *mut c_void,
        val: c_int,
    ) -> !;
    pub fn png_rs_jmp_buf_size() -> usize;
    /// Drop guards of wrapper frames that a direct application `longjmp` skipped (frames below `sp`).
    pub fn png_rs_trim(sp: *const c_void);
    pub fn png_rs_call_error(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, *const c_char),
        msg: *const c_char,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_rw(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, *mut u8, usize),
        buf: *mut u8,
        n: usize,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_flush(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp),
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_status(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, u32, c_int),
        row: u32,
        pass: c_int,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_transform(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, *mut CRowInfo, *mut u8),
        row_info: *mut CRowInfo,
        row: *mut u8,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_chunk(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, *mut CUnknownChunk) -> c_int,
        chunk: *mut CUnknownChunk,
        ret: *mut c_int,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_info(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, png_infop),
        info: png_infop,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_row(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, *mut u8, u32, c_int),
        row: *mut u8,
        row_num: u32,
        pass: c_int,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_malloc(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, usize) -> *mut c_void,
        n: usize,
        ret: *mut *mut c_void,
        jv: *mut c_int,
    ) -> c_int;
    pub fn png_rs_call_free(
        png: png_structp,
        f: unsafe extern "C" fn(png_structp, *mut c_void),
        p: *mut c_void,
        jv: *mut c_int,
    ) -> c_int;
}
