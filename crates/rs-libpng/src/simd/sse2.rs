//! Port of intel/filter_sse2_intrinsics.c (see module docs of `simd`).
use crate::types::*;


/// C: png_read_filter_row_sub3_sse2
pub fn png_read_filter_row_sub3_sse2(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub4_sse2
pub fn png_read_filter_row_sub4_sse2(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg3_sse2
pub fn png_read_filter_row_avg3_sse2(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg4_sse2
pub fn png_read_filter_row_avg4_sse2(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth3_sse2
pub fn png_read_filter_row_paeth3_sse2(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth4_sse2
pub fn png_read_filter_row_paeth4_sse2(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: intel/intel_init.c:png_init_filter_functions_sse2
pub fn init_filter_functions_sse2(table: &mut super::FilterTable, bpp: u32) {
    let _ = (table, bpp);
    todo!()
}
