//! pngwrite.c / pngwutil.c exports: `png_write_info*`, `png_write_row(s)`, `png_write_image`, `png_write_end`,
//! `png_write_png`, `png_write_chunk*`, `png_write_sig`, `png_set_filter`, `png_set_compression_*`,
//! `png_set_text_compression_*`, `png_set_flush`/`png_write_flush`, `png_convert_from_*`.
//!
//! Input rows are application memory of `PNG_ROWBYTES(usr_channels * usr_bit_depth, usr_width)` bytes (the user format
//! the write transforms start from); a NULL row pointer becomes an empty slice, which the core only reads when the row
//! is not skipped by interlace handling (C would crash there).
use crate::ffi::*;
use crate::util::*;
use rs_libpng::write::Tm;
use rs_libpng::{png_rowbytes, Png, Time};
use std::os::raw::{c_int, c_void};

/// Bytes of one input row of the writer.
fn usr_rowbytes(p: &Png) -> usize {
    png_rowbytes(usize::from(p.usr_channels).wrapping_mul(usize::from(p.usr_bit_depth)), p.usr_width as usize)
}

/// The application's input row at `row` (empty for NULL).
unsafe fn row_ref<'a>(row: *const u8, len: usize) -> &'a [u8] {
    if row.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(row, len)
    }
}

/// `png_write_image` over a row pointer table (the rows are written once per interlace pass).
fn write_table(png: &mut Png, image: *mut *mut u8) -> rs_libpng::Result<()> {
    let num_pass = png.set_interlace_handling();
    for _ in 0..num_pass {
        for i in 0..png.height as usize {
            let len = usr_rowbytes(png);
            // SAFETY: `image` holds `height` pointers to input-row buffers.
            let rp = unsafe { row_ref(crate::read::table_entry(image, i), len) };
            png.write_row(rp)?;
        }
    }
    Ok(())
}

// C: pngwrite.c:png_write_info_before_PLTE
#[no_mangle]
pub unsafe extern "C" fn png_write_info_before_PLTE(png_ptr: png_structp, info_ptr: png_infop) {
    api_info(png_ptr, info_ptr, (), |png, i| png.write_info_before_plte(&i.info))
}

// C: pngwrite.c:png_write_info
#[no_mangle]
pub unsafe extern "C" fn png_write_info(png_ptr: png_structp, info_ptr: png_infop) {
    api_info(png_ptr, info_ptr, (), |png, i| png.write_info(&mut i.info))
}

// C: pngwrite.c:png_write_end
#[no_mangle]
pub unsafe extern "C" fn png_write_end(png_ptr: png_structp, info_ptr: png_infop) {
    api(png_ptr, (), |s| {
        if info_ptr.is_null() {
            return s.png.write_end(None);
        }
        // SAFETY: `info_ptr` is the application's live png_info.
        s.png.write_end(Some(unsafe { &mut (*info_ptr).info }))
    })
}

// C: pngwrite.c:png_convert_from_struct_tm
#[no_mangle]
pub unsafe extern "C" fn png_convert_from_struct_tm(ptime: *mut Time, ttime: *const libc::tm) {
    if ptime.is_null() || ttime.is_null() {
        return;
    }
    let t = &*ttime;
    let tm = Tm { tm_sec: t.tm_sec, tm_min: t.tm_min, tm_hour: t.tm_hour, tm_mday: t.tm_mday, tm_mon: t.tm_mon, tm_year: t.tm_year, tm_wday: t.tm_wday, tm_yday: t.tm_yday, tm_isdst: t.tm_isdst };
    rs_libpng::write::convert_from_struct_tm(&mut *ptime, &tm);
}

// C: pngwrite.c:png_convert_from_time_t
#[no_mangle]
pub unsafe extern "C" fn png_convert_from_time_t(ptime: *mut Time, ttime: libc::time_t) {
    if ptime.is_null() {
        return;
    }
    rs_libpng::write::convert_from_time_t(&mut *ptime, ttime as i64);
}

// C: pngwrite.c:png_write_rows
#[no_mangle]
pub unsafe extern "C" fn png_write_rows(png_ptr: png_structp, row: *mut *mut u8, num_rows: u32) {
    api(png_ptr, (), |s| {
        for i in 0..num_rows as usize {
            let len = usr_rowbytes(&s.png);
            // SAFETY: `row` holds `num_rows` pointers to input-row buffers.
            let rp = unsafe { row_ref(crate::read::table_entry(row, i), len) };
            s.png.write_row(rp)?;
        }
        Ok(())
    })
}

// C: pngwrite.c:png_write_row
#[no_mangle]
pub unsafe extern "C" fn png_write_row(png_ptr: png_structp, row: *const u8) {
    api(png_ptr, (), |s| {
        let len = usr_rowbytes(&s.png);
        // SAFETY: the application's row buffer holds one input row.
        let rp = unsafe { row_ref(row, len) };
        s.png.write_row(rp)
    })
}

// C: pngwrite.c:png_write_image
#[no_mangle]
pub unsafe extern "C" fn png_write_image(png_ptr: png_structp, image: *mut *mut u8) {
    api(png_ptr, (), |s| write_table(&mut s.png, image))
}

// C: pngwrite.c:png_set_flush
#[no_mangle]
pub unsafe extern "C" fn png_set_flush(png_ptr: png_structp, nrows: c_int) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_flush(nrows);
}

// C: pngwrite.c:png_write_flush
#[no_mangle]
pub unsafe extern "C" fn png_write_flush(png_ptr: png_structp) {
    api(png_ptr, (), |s| s.png.write_flush())
}

// C: pngwrite.c:png_set_filter
#[no_mangle]
pub unsafe extern "C" fn png_set_filter(png_ptr: png_structp, method: c_int, filters: c_int) {
    api(png_ptr, (), |s| s.png.set_filter(method, filters))
}

macro_rules! zlib_setter {
    ($name:ident, $method:ident, $c:literal) => {
        #[doc = $c]
        #[no_mangle]
        pub unsafe extern "C" fn $name(png_ptr: png_structp, value: c_int) {
            // (the window bits / method setters may warn, and the warning handler may longjmp)
            api(png_ptr, (), |s| {
                s.png.$method(value);
                Ok(())
            })
        }
    };
}
zlib_setter!(png_set_compression_level, set_compression_level, "C: pngwrite.c:png_set_compression_level");
zlib_setter!(png_set_compression_mem_level, set_compression_mem_level, "C: pngwrite.c:png_set_compression_mem_level");
zlib_setter!(png_set_compression_strategy, set_compression_strategy, "C: pngwrite.c:png_set_compression_strategy");
zlib_setter!(png_set_compression_window_bits, set_compression_window_bits, "C: pngwrite.c:png_set_compression_window_bits");
zlib_setter!(png_set_compression_method, set_compression_method, "C: pngwrite.c:png_set_compression_method");
zlib_setter!(png_set_text_compression_level, set_text_compression_level, "C: pngwrite.c:png_set_text_compression_level");
zlib_setter!(png_set_text_compression_mem_level, set_text_compression_mem_level, "C: pngwrite.c:png_set_text_compression_mem_level");
zlib_setter!(png_set_text_compression_strategy, set_text_compression_strategy, "C: pngwrite.c:png_set_text_compression_strategy");
zlib_setter!(png_set_text_compression_window_bits, set_text_compression_window_bits, "C: pngwrite.c:png_set_text_compression_window_bits");
zlib_setter!(png_set_text_compression_method, set_text_compression_method, "C: pngwrite.c:png_set_text_compression_method");

// C: pngwrite.c:png_write_png
#[no_mangle]
pub unsafe extern "C" fn png_write_png(png_ptr: png_structp, info_ptr: png_infop, transforms: c_int, _params: *mut c_void) {
    api_info(png_ptr, info_ptr, (), |png, i| {
        if !png.write_png_begin(&mut i.info, transforms)? {
            return Ok(());
        }
        if i.user_rows.is_null() {
            // rows owned by the info (core `Vec`s, e.g. filled by png_read_png)
            return png.write_png_rows_and_end(&mut i.info);
        }
        // png_write_image(png_ptr, info_ptr->row_pointers) over the application's rows, then png_write_end().
        write_table(png, i.user_rows)?;
        png.write_end(Some(&mut i.info))
    })
}

// C: pngwutil.c:png_write_sig
#[no_mangle]
pub unsafe extern "C" fn png_write_sig(png_ptr: png_structp) {
    api(png_ptr, (), |s| s.png.write_sig())
}

/// The 4 chunk-name bytes at `name` (all zero for NULL; C would crash).
unsafe fn chunk_name(name: *const u8) -> [u8; 4] {
    if name.is_null() {
        [0; 4]
    } else {
        [*name, *name.add(1), *name.add(2), *name.add(3)]
    }
}

// C: pngwutil.c:png_write_chunk
#[no_mangle]
pub unsafe extern "C" fn png_write_chunk(png_ptr: png_structp, name: *const u8, data: *const u8, length: usize) {
    api(png_ptr, (), |s| {
        let n = unsafe { chunk_name(name) };
        s.png.write_chunk(&n, unsafe { slice_of(data, length) })
    })
}

// C: pngwutil.c:png_write_chunk_start
#[no_mangle]
pub unsafe extern "C" fn png_write_chunk_start(png_ptr: png_structp, name: *const u8, length: u32) {
    api(png_ptr, (), |s| {
        let n = unsafe { chunk_name(name) };
        s.png.write_chunk_start(&n, length)
    })
}

// C: pngwutil.c:png_write_chunk_data
#[no_mangle]
pub unsafe extern "C" fn png_write_chunk_data(png_ptr: png_structp, data: *const u8, length: usize) {
    api(png_ptr, (), |s| s.png.write_chunk_data(unsafe { slice_of(data, length) }))
}

// C: pngwutil.c:png_write_chunk_end
#[no_mangle]
pub unsafe extern "C" fn png_write_chunk_end(png_ptr: png_structp) {
    api(png_ptr, (), |s| s.png.write_chunk_end())
}
