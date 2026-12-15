//! pngwrite.c (non-simplified): `png_write_info`, `png_write_row(s)`, `png_write_png`, ... Owner: worker "write".
//!
//! Rust entry points used by tools and the C-ABI crate:
//! [`Png::create_write_struct`], [`Png::write_info`], [`Png::write_row`] (`row` is the user's row, at least
//! `PNG_ROWBYTES(usr_channels * usr_bit_depth, usr_width)` bytes), [`Png::write_rows`], [`Png::write_image`] (one slice
//! per image row), [`Png::write_end`], [`Png::write_png`], [`Png::destroy_write_struct`].
use crate::consts::*;
use crate::types::*;

/// `struct tm` (the fields `png_convert_from_struct_tm` reads, plus the rest for completeness).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tm {
    pub tm_sec: i32,
    pub tm_min: i32,
    pub tm_hour: i32,
    pub tm_mday: i32,
    pub tm_mon: i32,
    pub tm_year: i32,
    pub tm_wday: i32,
    pub tm_yday: i32,
    pub tm_isdst: i32,
}

// C: pngwrite.c:png_convert_from_struct_tm
pub fn convert_from_struct_tm(ptime: &mut Time, ttime: &Tm) {
    let _ = (ptime, ttime);
    todo!()
}

// C: pngwrite.c:png_convert_from_time_t
pub fn convert_from_time_t(ptime: &mut Time, ttime: i64) {
    let _ = (ptime, ttime);
    todo!()
}

// C: pngwrite.c:png_do_write_intrapixel
pub(crate) fn do_write_intrapixel(row_info: &RowInfo, row: &mut [u8]) {
    let _ = (row_info, row);
    todo!()
}

impl Png {
    // C: pngwrite.c:png_create_write_struct
    pub fn create_write_struct(
        user_png_ver: &[u8],
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Png> {
        let _ = (user_png_ver, error_ptr, error_fn, warn_fn);
        todo!()
    }

    // C: pngwrite.c:png_create_write_struct_2 (`mem_ptr` is the opaque user token for the memory callbacks)
    pub fn create_write_struct_2(
        user_png_ver: &[u8],
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
        mem_ptr: usize,
    ) -> Option<Png> {
        let _ = (user_png_ver, error_ptr, error_fn, warn_fn, mem_ptr);
        todo!()
    }

    // C: pngwrite.c:write_unknown_chunks
    fn write_unknown_chunks(&mut self, info: &Info, wh: u32) -> Result<()> {
        let _ = (info, wh);
        todo!()
    }

    // C: pngwrite.c:png_write_info_before_PLTE
    pub fn write_info_before_plte(&mut self, info: &Info) -> Result<()> {
        let _ = info;
        todo!()
    }

    // C: pngwrite.c:png_write_info
    pub fn write_info(&mut self, info: &mut Info) -> Result<()> {
        let _ = info;
        todo!()
    }

    // C: pngwrite.c:png_write_end
    pub fn write_end(&mut self, info: Option<&mut Info>) -> Result<()> {
        let _ = info;
        todo!()
    }

    // C: pngwrite.c:png_write_rows
    pub fn write_rows(&mut self, rows: &[&[u8]]) -> Result<()> {
        let _ = rows;
        todo!()
    }

    // C: pngwrite.c:png_write_image
    pub fn write_image(&mut self, image: &[&[u8]]) -> Result<()> {
        let _ = image;
        todo!()
    }

    // C: pngwrite.c:png_write_row
    pub fn write_row(&mut self, row: &[u8]) -> Result<()> {
        let _ = row;
        todo!()
    }

    // C: pngwrite.c:png_set_flush
    pub fn set_flush(&mut self, nrows: i32) {
        let _ = nrows;
        todo!()
    }

    // C: pngwrite.c:png_write_flush
    pub fn write_flush(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngwrite.c:png_write_destroy
    pub fn write_destroy(&mut self) {
        todo!()
    }

    // C: pngwrite.c:png_destroy_write_struct (the struct itself is freed by dropping it)
    pub fn destroy_write_struct(self, info: Option<&mut Info>) {
        let _ = info;
        todo!()
    }

    // C: pngwrite.c:png_set_filter
    pub fn set_filter(&mut self, method: i32, filters: i32) -> Result<()> {
        let _ = (method, filters);
        todo!()
    }

    // C: pngwrite.c:png_set_filter_heuristics
    pub fn set_filter_heuristics(
        &mut self,
        heuristic_method: i32,
        num_weights: i32,
        filter_weights: &[f64],
        filter_costs: &[f64],
    ) {
        let _ = (heuristic_method, num_weights, filter_weights, filter_costs);
        todo!()
    }

    // C: pngwrite.c:png_set_filter_heuristics_fixed
    pub fn set_filter_heuristics_fixed(
        &mut self,
        heuristic_method: i32,
        num_weights: i32,
        filter_weights: &[i32],
        filter_costs: &[i32],
    ) {
        let _ = (heuristic_method, num_weights, filter_weights, filter_costs);
        todo!()
    }

    // C: pngwrite.c:png_set_compression_level
    pub fn set_compression_level(&mut self, level: i32) {
        let _ = level;
        todo!()
    }

    // C: pngwrite.c:png_set_compression_mem_level
    pub fn set_compression_mem_level(&mut self, mem_level: i32) {
        let _ = mem_level;
        todo!()
    }

    // C: pngwrite.c:png_set_compression_strategy
    pub fn set_compression_strategy(&mut self, strategy: i32) {
        let _ = strategy;
        todo!()
    }

    // C: pngwrite.c:png_set_compression_window_bits
    pub fn set_compression_window_bits(&mut self, window_bits: i32) {
        let _ = window_bits;
        todo!()
    }

    // C: pngwrite.c:png_set_compression_method
    pub fn set_compression_method(&mut self, method: i32) {
        let _ = method;
        todo!()
    }

    // C: pngwrite.c:png_set_text_compression_level
    pub fn set_text_compression_level(&mut self, level: i32) {
        let _ = level;
        todo!()
    }

    // C: pngwrite.c:png_set_text_compression_mem_level
    pub fn set_text_compression_mem_level(&mut self, mem_level: i32) {
        let _ = mem_level;
        todo!()
    }

    // C: pngwrite.c:png_set_text_compression_strategy
    pub fn set_text_compression_strategy(&mut self, strategy: i32) {
        let _ = strategy;
        todo!()
    }

    // C: pngwrite.c:png_set_text_compression_window_bits
    pub fn set_text_compression_window_bits(&mut self, window_bits: i32) {
        let _ = window_bits;
        todo!()
    }

    // C: pngwrite.c:png_set_text_compression_method
    pub fn set_text_compression_method(&mut self, method: i32) {
        let _ = method;
        todo!()
    }

    // C: pngwrite.c:png_set_write_status_fn
    pub fn set_write_status_fn(&mut self, write_row_fn: Option<StatusFn>) {
        let _ = write_row_fn;
        todo!()
    }

    // C: pngwrite.c:png_set_write_user_transform_fn
    pub fn set_write_user_transform_fn(&mut self, write_user_transform_fn: Option<UserTransformFn>) {
        let _ = write_user_transform_fn;
        todo!()
    }

    // C: pngwrite.c:png_write_png (`params` is unused in C and omitted)
    pub fn write_png(&mut self, info: &mut Info, transforms: i32) -> Result<()> {
        let _ = (info, transforms);
        todo!()
    }
}
