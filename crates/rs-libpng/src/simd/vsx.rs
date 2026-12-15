//! Port of powerpc/filter_vsx_intrinsics.c (see module docs of `simd`).
use crate::types::*;

/// C: png_read_filter_row_up_vsx
pub fn png_read_filter_row_up_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub3_vsx
pub fn png_read_filter_row_sub3_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub4_vsx
pub fn png_read_filter_row_sub4_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg3_vsx
pub fn png_read_filter_row_avg3_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg4_vsx
pub fn png_read_filter_row_avg4_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth3_vsx
pub fn png_read_filter_row_paeth3_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth4_vsx
pub fn png_read_filter_row_paeth4_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: init function of the architecture (png_init_filter_functions_vsx)
pub fn init_filter_functions_vsx(table: &mut super::FilterTable, bpp: u32, options: u32) {
    todo!()
}
