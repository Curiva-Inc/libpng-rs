//! Port of loongarch/filter_lsx_intrinsics.c (see module docs of `simd`).
use crate::types::*;

/// C: png_read_filter_row_up_lsx
pub fn png_read_filter_row_up_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub3_lsx
pub fn png_read_filter_row_sub3_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub4_lsx
pub fn png_read_filter_row_sub4_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg3_lsx
pub fn png_read_filter_row_avg3_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg4_lsx
pub fn png_read_filter_row_avg4_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth3_lsx
pub fn png_read_filter_row_paeth3_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth4_lsx
pub fn png_read_filter_row_paeth4_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: init function of the architecture (png_init_filter_functions_lsx)
pub fn init_filter_functions_lsx(table: &mut super::FilterTable, bpp: u32) {
    todo!()
}
