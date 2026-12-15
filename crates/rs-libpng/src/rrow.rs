//! pngrutil.c row side: IDAT reading (`png_read_IDAT_data`), `png_read_filter_row` (scalar), `png_read_start_row`,
//! `png_read_finish_row`, `png_combine_row`, `png_do_read_interlace`, `png_read_finish_IDAT`. Owner: worker "read".
use crate::consts::*;
use crate::types::*;

/// `png_struct.read_filter[]` entry: `(row_info, row, prev_row)`; `row`/`prev_row` start at the first data byte.
pub type ReadFilterFn = fn(&RowInfo, &mut [u8], &[u8]);

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct RrowState {
    /// `png_struct.read_filter[PNG_FILTER_VALUE_SUB-1 ..= PNG_FILTER_VALUE_PAETH-1]`; `None` = NULL (not yet
    /// initialised). The simd worker may overwrite entries after `init_filter_functions` (PNG_FILTER_OPTIMIZATIONS).
    pub read_filter: [Option<ReadFilterFn>; 4],
}

// C: pngrutil.c:png_combine_row
impl Png {
    /// `png_combine_row(png_ptr, dp, display)`: combines `row_buf + 1` into `dp`.
    // C: pngrutil.c:png_combine_row
    pub fn combine_row(&mut self, dp: &mut [u8], display: i32) -> Result<()> {
        let _ = (dp, display);
        todo!()
    }

    /// `png_read_IDAT_data(png_ptr, output, avail_out)`; `output == None` is the NULL "check for end" form.
    // C: pngrutil.c:png_read_IDAT_data
    pub fn read_idat_data(&mut self, output: Option<&mut [u8]>, avail_out: usize) -> Result<()> {
        let _ = (output, avail_out);
        todo!()
    }

    /// `png_read_finish_IDAT`
    // C: pngrutil.c:png_read_finish_IDAT
    pub fn read_finish_idat(&mut self) -> Result<()> {
        todo!()
    }

    /// `png_read_finish_row`
    // C: pngrutil.c:png_read_finish_row
    pub fn read_finish_row(&mut self) -> Result<()> {
        todo!()
    }

    /// `png_read_start_row`
    // C: pngrutil.c:png_read_start_row
    pub fn read_start_row(&mut self) -> Result<()> {
        todo!()
    }
}

/// `png_do_read_interlace(row_info, row, pass, transformations)`
// C: pngrutil.c:png_do_read_interlace
pub fn do_read_interlace(row_info: &mut RowInfo, row: &mut [u8], pass: i32, transformations: u32) {
    let _ = (row_info, row, pass, transformations);
    todo!()
}

/// `png_read_filter_row_sub`
// C: pngrutil.c:png_read_filter_row_sub
pub fn read_filter_row_sub(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// `png_read_filter_row_up`
// C: pngrutil.c:png_read_filter_row_up
pub fn read_filter_row_up(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// `png_read_filter_row_avg`
// C: pngrutil.c:png_read_filter_row_avg
pub fn read_filter_row_avg(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// `png_read_filter_row_paeth_1byte_pixel`
// C: pngrutil.c:png_read_filter_row_paeth_1byte_pixel
pub fn read_filter_row_paeth_1byte_pixel(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// `png_read_filter_row_paeth_multibyte_pixel`
// C: pngrutil.c:png_read_filter_row_paeth_multibyte_pixel
pub fn read_filter_row_paeth_multibyte_pixel(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// `png_init_filter_functions`: fill `png.rr.read_filter` (scalar), then (SIMD HOOK) let the simd module override.
// C: pngrutil.c:png_init_filter_functions
pub fn init_filter_functions(png: &mut Png) {
    let _ = png;
    todo!()
}

/// `png_read_filter_row(pp, row_info, row, prev_row, filter)`; `row`/`prev_row` start at the first data byte.
// C: pngrutil.c:png_read_filter_row
pub fn read_filter_row(png: &mut Png, row_info: &RowInfo, row: &mut [u8], prev_row: &[u8], filter: u8) {
    let _ = (png, row_info, row, prev_row, filter);
    todo!()
}

#[allow(dead_code)]
const _: u32 = PNG_HAVE_IDAT;
