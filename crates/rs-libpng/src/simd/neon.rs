//! Port of arm/filter_neon_intrinsics.c (see module docs of `simd`).
use crate::types::*;

/// C: png_read_filter_row_up_neon
pub fn png_read_filter_row_up_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub3_neon
pub fn png_read_filter_row_sub3_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub4_neon
pub fn png_read_filter_row_sub4_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg3_neon
pub fn png_read_filter_row_avg3_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg4_neon
pub fn png_read_filter_row_avg4_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth3_neon
pub fn png_read_filter_row_paeth3_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth4_neon
pub fn png_read_filter_row_paeth4_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: arm/arm_init.c:png_init_filter_functions_neon
pub fn init_filter_functions_neon(table: &mut super::FilterTable, bpp: u32, options: u32) {
    let _ = (table, bpp, options);
    todo!()
}
