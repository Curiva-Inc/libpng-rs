//! pngpread.c exports: `png_process_data*`, `png_progressive_combine_row`, `png_set_progressive_read_fn`,
//! `png_get_progressive_ptr`. The info/row/end callbacks are invoked through the shim guards (see `callbacks`), so a
//! callback that longjmps (`png_error`, or its own `longjmp`) unwinds the push reader like in C: the error comes back
//! to the application's `setjmp` from `png_process_data`.
use crate::callbacks::*;
use crate::ffi::*;
use crate::read::{out_rowbytes, row_mut};
use crate::util::*;
use rs_libpng::ROW_OFF;
use std::os::raw::{c_int, c_void};

// C: pngpread.c:png_process_data
#[no_mangle]
pub unsafe extern "C" fn png_process_data(
    png_ptr: png_structp,
    info_ptr: png_infop,
    buffer: *mut u8,
    buffer_size: usize,
) {
    api_info(png_ptr, info_ptr, (), |png, i| {
        let r = png.process_data(&mut i.info, unsafe { slice_of(buffer, buffer_size) });
        i.touch();
        r
    })
}

// C: pngpread.c:png_process_data_pause
#[no_mangle]
pub unsafe extern "C" fn png_process_data_pause(png_ptr: png_structp, save: c_int) -> usize {
    api(png_ptr, 0, |s| s.png.process_data_pause(save != 0))
}

// C: pngpread.c:png_process_data_skip
#[no_mangle]
pub unsafe extern "C" fn png_process_data_skip(png_ptr: png_structp) -> u32 {
    api(png_ptr, 0, |s| s.png.process_data_skip())
}

// C: pngpread.c:png_progressive_combine_row
#[no_mangle]
pub unsafe extern "C" fn png_progressive_combine_row(
    png_ptr: png_structp,
    old_row: *mut u8,
    new_row: *const u8,
) {
    api(png_ptr, (), |s| {
        let png = &mut s.png;
        let len = out_rowbytes(png);
        // SAFETY: `old_row` is the application's display buffer of one output row.
        let old = match unsafe { row_mut(old_row, len) } {
            Some(o) => o,
            None => return Ok(()),
        };
        // `new_row` is a flag in C (the row callback's row, or NULL when it was called for an empty row). The only
        // pointer whose extent is known is the row copy that was handed to the callback; anything else is just "present".
        let cb = png.pr.cb_row_addr;
        let new: Option<&[u8]> = if new_row.is_null() {
            None
        } else if cb != 0 && new_row as usize == cb {
            let n = png.big_row_buf.len().saturating_sub(ROW_OFF + 1);
            // SAFETY: the callback's row copy is `big_row_buf.len() - ROW_OFF - 1` bytes (see `push_have_row`).
            Some(unsafe { std::slice::from_raw_parts(new_row, n) })
        } else {
            Some(&[])
        };
        png.progressive_combine_row(old, new)
    })
}

// C: pngpread.c:png_set_progressive_read_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_progressive_read_fn(
    png_ptr: png_structp,
    progressive_ptr: *mut c_void,
    info_fn: png_progressive_info_ptr,
    row_fn: png_progressive_row_ptr,
    end_fn: png_progressive_info_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    let i = info_fn.map(|f| info_closure(f, png_ptr));
    let r = row_fn.map(|f| row_closure(f, png_ptr));
    let e = end_fn.map(|f| info_closure(f, png_ptr));
    (*png_ptr)
        .png
        .set_progressive_read_fn(progressive_ptr as usize, i, r, e);
}

// C: pngpread.c:png_get_progressive_ptr
#[no_mangle]
pub unsafe extern "C" fn png_get_progressive_ptr(png_ptr: png_structp) -> *mut c_void {
    get(png_ptr, std::ptr::null_mut(), |p| {
        p.get_progressive_ptr() as *mut c_void
    })
}
