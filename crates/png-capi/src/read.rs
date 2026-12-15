//! pngread.c exports: `png_read_info`, `png_read_update_info`, `png_start_read_image`, `png_read_row(s)`,
//! `png_read_image`, `png_read_end`, `png_read_png`.
//!
//! Row buffers are application memory. A slice is only built from a non-NULL row pointer and the exact length the C
//! contract promises (`png_get_rowbytes()` of the transformed image, see [`out_rowbytes`]); a NULL pointer stays
//! `None` and is skipped like C does. Every local with a destructor is gone before an error is raised (see `util::api`).
use crate::ffi::*;
use crate::util::*;
use rs_libpng::{
    png_rowbytes, Png, PNG_FLAG_ROW_INIT, PNG_FREE_ROWS, PNG_INFO_IDAT, PNG_INTERLACE,
};

/// Number of bytes of one row of the output image (`png_get_rowbytes()` after `png_read_update_info`).
///
/// `info_rowbytes` is set by `png_read_update_info`; an application that reads rows without calling it can only be
/// reading an untransformed image, whose row size is that of the IHDR.
pub(crate) fn out_rowbytes(p: &Png) -> usize {
    if p.info_rowbytes != 0 {
        p.info_rowbytes
    } else if p.transformed_pixel_depth != 0 {
        png_rowbytes(usize::from(p.transformed_pixel_depth), p.width as usize)
    } else {
        png_rowbytes(usize::from(p.pixel_depth), p.width as usize)
    }
}

/// The writable row at `row` (`None` for NULL).
pub(crate) unsafe fn row_mut<'a>(row: *mut u8, len: usize) -> Option<&'a mut [u8]> {
    if row.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts_mut(row, len))
    }
}

/// Entry `i` of a row pointer table (NULL table: NULL row).
pub(crate) unsafe fn table_entry(table: *mut *mut u8, i: usize) -> *mut u8 {
    if table.is_null() {
        std::ptr::null_mut()
    } else {
        *table.add(i)
    }
}

// C: pngread.c:png_read_info
#[no_mangle]
pub unsafe extern "C" fn png_read_info(png_ptr: png_structp, info_ptr: png_infop) {
    api_info(png_ptr, info_ptr, (), |png, i| {
        let r = png.read_info(&mut i.info);
        i.touch();
        r
    })
}

// C: pngread.c:png_read_update_info
#[no_mangle]
pub unsafe extern "C" fn png_read_update_info(png_ptr: png_structp, info_ptr: png_infop) {
    api_info(png_ptr, info_ptr, (), |png, i| {
        let r = png.read_update_info(&mut i.info);
        i.touch();
        r
    })
}

// C: pngread.c:png_start_read_image
#[no_mangle]
pub unsafe extern "C" fn png_start_read_image(png_ptr: png_structp) {
    api(png_ptr, (), |s| s.png.start_read_image())
}

// C: pngread.c:png_read_row
#[no_mangle]
pub unsafe extern "C" fn png_read_row(png_ptr: png_structp, row: *mut u8, display_row: *mut u8) {
    api(png_ptr, (), |s| {
        let len = out_rowbytes(&s.png);
        // SAFETY: the application's row buffers hold one output row (png_get_rowbytes()).
        let (r, d) = unsafe { (row_mut(row, len), row_mut(display_row, len)) };
        s.png.read_row(r, d)
    })
}

// C: pngread.c:png_read_rows
#[no_mangle]
pub unsafe extern "C" fn png_read_rows(
    png_ptr: png_structp,
    row: *mut *mut u8,
    display_row: *mut *mut u8,
    num_rows: u32,
) {
    api(png_ptr, (), |s| {
        if row.is_null() && display_row.is_null() {
            return Ok(());
        }
        for i in 0..num_rows as usize {
            let len = out_rowbytes(&s.png);
            // SAFETY: the tables hold `num_rows` pointers to output-row buffers.
            let (r, d) = unsafe {
                (
                    row_mut(table_entry(row, i), len),
                    row_mut(table_entry(display_row, i), len),
                )
            };
            s.png.read_row(r, d)?;
        }
        Ok(())
    })
}

// C: pngread.c:png_read_image
#[no_mangle]
pub unsafe extern "C" fn png_read_image(png_ptr: png_structp, image: *mut *mut u8) {
    api(png_ptr, (), |s| {
        let png = &mut s.png;
        // Mirrors Png::read_image, which takes safe slices only (and cannot express a NULL row).
        let pass;
        if png.flags & PNG_FLAG_ROW_INIT == 0 {
            pass = png.set_interlace_handling();
            // And make sure transforms are initialized.
            png.start_read_image()?;
        } else {
            if png.interlaced != 0 && png.transformations & PNG_INTERLACE == 0 {
                png.warning("Interlace handling should be turned on when using png_read_image");
                png.num_rows = png.height;
            }
            pass = png.set_interlace_handling();
        }
        let image_height = png.height as usize;
        for _ in 0..pass {
            for i in 0..image_height {
                let len = out_rowbytes(png);
                // SAFETY: `image` holds `height` pointers to output-row buffers.
                let rp = unsafe { row_mut(table_entry(image, i), len) };
                png.read_row(rp, None)?;
            }
        }
        Ok(())
    })
}

// C: pngread.c:png_read_end
#[no_mangle]
pub unsafe extern "C" fn png_read_end(png_ptr: png_structp, info_ptr: png_infop) {
    api(png_ptr, (), |s| {
        if info_ptr.is_null() {
            return s.png.read_end(None);
        }
        // SAFETY: `info_ptr` is the application's live png_info.
        let i = unsafe { &mut *info_ptr };
        let r = s.png.read_end(Some(&mut i.info));
        i.touch();
        r
    })
}

// C: pngread.c:png_read_png
#[no_mangle]
pub unsafe extern "C" fn png_read_png(
    png_ptr: png_structp,
    info_ptr: png_infop,
    transforms: i32,
    _params: *mut std::os::raw::c_void,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    // png_free_data(PNG_FREE_ROWS) first: rows the application installed with png_set_rows() and asked libpng to free.
    crate::create::free_user_rows(png_ptr, info_ptr, PNG_FREE_ROWS);
    // Rows installed by the application that it still owns are filled in place (C reads into `row_pointers` when it is
    // not NULL): the core reads into rows it owns, which are then copied over.
    let user_rows = std::mem::replace(&mut (*info_ptr).user_rows, std::ptr::null_mut());
    api_info(png_ptr, info_ptr, (), |png, i| {
        let r = png.read_png(&mut i.info, transforms);
        if r.is_ok() && !user_rows.is_null() {
            let rb = i.info.rowbytes;
            if let Some(rows) = i.info.row_pointers.as_ref() {
                for (n, src) in rows.iter().enumerate() {
                    // SAFETY: the application's table holds `height` row buffers of `rowbytes` bytes.
                    let dst = unsafe { *user_rows.add(n) };
                    if !dst.is_null() {
                        unsafe {
                            std::ptr::copy_nonoverlapping(src.as_ptr(), dst, rb.min(src.len()))
                        };
                    }
                }
            }
            png.free_data(&mut i.info, PNG_FREE_ROWS, 0);
            i.info.valid |= PNG_INFO_IDAT;
        }
        if !user_rows.is_null() {
            i.user_rows = user_rows;
        }
        i.touch();
        r
    })
}
