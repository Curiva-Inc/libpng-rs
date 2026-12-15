//! I/O and callback registration: `png_init_io`, `png_set_{read,write}_fn`, status/transform/user-chunk hooks.
use crate::callbacks::*;
use crate::ffi::*;
use crate::util::*;
use rs_libpng::{FlushFn, Png, ReadFn, WriteFn};
use std::os::raw::{c_int, c_void};

/// `png_default_read_data`: `fread` on `png_ptr->io_ptr`, "Read Error" on a short read.
// C: pngrio.c:png_default_read_data
pub fn default_read_closure() -> ReadFn {
    Box::new(|png: &mut Png, data: &mut [u8]| -> rs_libpng::Result<()> {
        let fp = png.io_ptr as *mut FILE;
        if data.is_empty() {
            return Ok(());
        }
        // SAFETY: `io_ptr` is the application's `FILE*` (png_init_io); fread writes at most `data.len()` bytes.
        let check = if fp.is_null() {
            0
        } else {
            unsafe { libc::fread(data.as_mut_ptr() as *mut c_void, 1, data.len(), fp) }
        };
        if check != data.len() {
            return Err(png.error("Read Error"));
        }
        Ok(())
    })
}

/// `png_default_write_data`: `fwrite` on `png_ptr->io_ptr`, "Write Error" on a short write.
// C: pngwio.c:png_default_write_data
pub fn default_write_closure() -> WriteFn {
    Box::new(|png: &mut Png, data: &[u8]| -> rs_libpng::Result<()> {
        let fp = png.io_ptr as *mut FILE;
        if data.is_empty() {
            return Ok(());
        }
        // SAFETY: `io_ptr` is the application's `FILE*`; fwrite reads `data.len()` bytes.
        let check = if fp.is_null() {
            0
        } else {
            unsafe { libc::fwrite(data.as_ptr() as *const c_void, 1, data.len(), fp) }
        };
        if check != data.len() {
            return Err(png.error("Write Error"));
        }
        Ok(())
    })
}

/// `png_default_flush`: `fflush(io_ptr)` when `io_ptr` is not NULL.
// C: pngwio.c:png_default_flush
pub fn default_flush_closure() -> FlushFn {
    Box::new(|png: &mut Png| -> rs_libpng::Result<()> {
        let fp = png.io_ptr as *mut FILE;
        if !fp.is_null() {
            // SAFETY: application `FILE*`.
            unsafe { libc::fflush(fp) };
        }
        Ok(())
    })
}

// C: png.c:png_init_io
#[no_mangle]
pub unsafe extern "C" fn png_init_io(png_ptr: png_structp, fp: *mut FILE) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.init_io(fp as usize);
}

// C: pngwio.c:png_set_write_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_write_fn(
    png_ptr: png_structp,
    io_ptr: *mut c_void,
    write_data_fn: png_rw_ptr,
    output_flush_fn: png_flush_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    let w = match write_data_fn {
        Some(f) => write_closure(f, png_ptr),
        None => default_write_closure(),
    };
    let fl = match output_flush_fn {
        Some(f) => flush_closure(f, png_ptr),
        None => default_flush_closure(),
    };
    api(png_ptr, (), |s| {
        s.png.set_write_fn(io_ptr as usize, Some(w), Some(fl));
        Ok(())
    })
}

// C: pngrio.c:png_set_read_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_read_fn(
    png_ptr: png_structp,
    io_ptr: *mut c_void,
    read_data_fn: png_rw_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    let r = match read_data_fn {
        Some(f) => read_closure(f, png_ptr),
        None => default_read_closure(),
    };
    api(png_ptr, (), |s| {
        s.png.set_read_fn(io_ptr as usize, Some(r));
        Ok(())
    })
}

// C: png.c:png_get_io_ptr
#[no_mangle]
pub unsafe extern "C" fn png_get_io_ptr(png_ptr: png_structp) -> *mut c_void {
    if png_ptr.is_null() {
        return std::ptr::null_mut();
    }
    (*png_ptr).png.get_io_ptr() as *mut c_void
}

// C: pngread.c:png_set_read_status_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_read_status_fn(png_ptr: png_structp, read_row_fn: png_status_ptr) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr)
        .png
        .set_read_status_fn(read_row_fn.map(|f| status_closure(f, png_ptr)));
}

// C: pngwrite.c:png_set_write_status_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_write_status_fn(
    png_ptr: png_structp,
    write_row_fn: png_status_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr)
        .png
        .set_write_status_fn(write_row_fn.map(|f| status_closure(f, png_ptr)));
}

// C: pngrtran.c:png_set_read_user_transform_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_read_user_transform_fn(
    png_ptr: png_structp,
    read_user_transform_fn: png_user_transform_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr)
        .png
        .set_read_user_transform_fn(read_user_transform_fn.map(|f| transform_closure(f, png_ptr)));
}

// C: pngwrite.c:png_set_write_user_transform_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_write_user_transform_fn(
    png_ptr: png_structp,
    write_user_transform_fn: png_user_transform_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_write_user_transform_fn(
        write_user_transform_fn.map(|f| transform_closure(f, png_ptr)),
    );
}

// C: pngtrans.c:png_set_user_transform_info
#[no_mangle]
pub unsafe extern "C" fn png_set_user_transform_info(
    png_ptr: png_structp,
    user_transform_ptr: *mut c_void,
    user_transform_depth: c_int,
    user_transform_channels: c_int,
) {
    api(png_ptr, (), |s| {
        s.png.set_user_transform_info(
            user_transform_ptr as usize,
            user_transform_depth,
            user_transform_channels,
        )
    })
}

// C: pngtrans.c:png_get_user_transform_ptr
#[no_mangle]
pub unsafe extern "C" fn png_get_user_transform_ptr(png_ptr: png_structp) -> *mut c_void {
    get(png_ptr, std::ptr::null_mut(), |p| {
        p.get_user_transform_ptr() as *mut c_void
    })
}

// C: pngtrans.c:png_get_current_row_number
#[no_mangle]
pub unsafe extern "C" fn png_get_current_row_number(png_ptr: png_structp) -> u32 {
    get(png_ptr, u32::MAX, |p| p.get_current_row_number())
}

// C: pngtrans.c:png_get_current_pass_number
#[no_mangle]
pub unsafe extern "C" fn png_get_current_pass_number(png_ptr: png_structp) -> u8 {
    get(png_ptr, 8, |p| p.get_current_pass_number())
}

// C: pngset.c:png_set_read_user_chunk_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_read_user_chunk_fn(
    png_ptr: png_structp,
    user_chunk_ptr: *mut c_void,
    read_user_chunk_fn: png_user_chunk_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_read_user_chunk_fn(
        user_chunk_ptr as usize,
        read_user_chunk_fn.map(|f| user_chunk_closure(f, png_ptr)),
    );
}

// C: pngget.c:png_get_user_chunk_ptr
#[no_mangle]
pub unsafe extern "C" fn png_get_user_chunk_ptr(png_ptr: png_structp) -> *mut c_void {
    get(png_ptr, std::ptr::null_mut(), |p| {
        p.get_user_chunk_ptr() as *mut c_void
    })
}
