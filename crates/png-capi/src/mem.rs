//! pngmem.c / png.c memory exports: `png_malloc*`, `png_free*`, `png_free_data`, `png_data_freer`.
use crate::create::free_user_rows;
use crate::errors::{png_error, png_warning};
use crate::ffi::*;
use crate::handles::*;
use crate::util::*;
use std::os::raw::{c_char, c_int, c_void};

/// `png_malloc_base`: NULL for a zero size or on failure (including a callback that longjmps: the pending jump is
/// raised afterwards by the caller through the error path).
unsafe fn malloc_base(png_ptr: png_structp, size: usize) -> *mut c_void {
    if size == 0 || size > isize::MAX as usize {
        return std::ptr::null_mut();
    }
    let mut jv = 0;
    let r = user_malloc(png_ptr, size, &mut jv);
    if jv != 0 {
        raise(png_ptr, jv);
    }
    r
}

// C: pngmem.c:png_malloc
#[no_mangle]
pub unsafe extern "C" fn png_malloc(png_ptr: png_structp, size: usize) -> *mut c_void {
    let ret = malloc_base(png_ptr, size);
    if ret.is_null() {
        png_error(png_ptr, b"Out of memory\0".as_ptr() as *const c_char);
    }
    ret
}

// C: pngmem.c:png_calloc
#[no_mangle]
pub unsafe extern "C" fn png_calloc(png_ptr: png_structp, size: usize) -> *mut c_void {
    let ret = png_malloc(png_ptr, size);
    if !ret.is_null() {
        std::ptr::write_bytes(ret as *mut u8, 0, size);
    }
    ret
}

// C: pngmem.c:png_malloc_warn
#[no_mangle]
pub unsafe extern "C" fn png_malloc_warn(png_ptr: png_structp, size: usize) -> *mut c_void {
    let ret = malloc_base(png_ptr, size);
    if ret.is_null() {
        png_warning(png_ptr, b"Out of memory\0".as_ptr() as *const c_char);
    }
    ret
}

// C: pngmem.c:png_malloc_default
#[no_mangle]
pub unsafe extern "C" fn png_malloc_default(png_ptr: png_structp, size: usize) -> *mut c_void {
    let ret = if size == 0 || size > isize::MAX as usize {
        std::ptr::null_mut()
    } else {
        libc::malloc(size)
    };
    if ret.is_null() {
        png_error(png_ptr, b"Out of Memory\0".as_ptr() as *const c_char);
    }
    ret
}

// C: pngmem.c:png_free
#[no_mangle]
pub unsafe extern "C" fn png_free(png_ptr: png_structp, ptr: *mut c_void) {
    if png_ptr.is_null() || ptr.is_null() {
        return;
    }
    let jv = user_free(png_ptr, ptr);
    if jv != 0 {
        raise(png_ptr, jv);
    }
}

// C: pngmem.c:png_free_default
#[no_mangle]
pub unsafe extern "C" fn png_free_default(png_ptr: png_structp, ptr: *mut c_void) {
    if png_ptr.is_null() || ptr.is_null() {
        return;
    }
    libc::free(ptr);
}

// C: png.c:png_free_data
#[no_mangle]
pub unsafe extern "C" fn png_free_data(
    png_ptr: png_structp,
    info_ptr: png_infop,
    free_me: u32,
    num: c_int,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    free_user_rows(png_ptr, info_ptr, free_me);
    api_info(png_ptr, info_ptr, (), |png, i| {
        i.touch();
        png.free_data(&mut i.info, free_me, num);
        Ok(())
    })
}

// C: png.c:png_data_freer
#[no_mangle]
pub unsafe extern "C" fn png_data_freer(
    png_ptr: png_structp,
    info_ptr: png_infop,
    freer: c_int,
    mask: u32,
) {
    api_info(png_ptr, info_ptr, (), |png, i| {
        png.data_freer(&mut i.info, freer, mask)
    })
}
