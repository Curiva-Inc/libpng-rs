//! Port of riscv/filter_rvv_intrinsics.c (see module docs of `simd`).
use crate::types::*;

/// C: png_read_filter_row_up_rvv
pub fn png_read_filter_row_up_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub3_rvv
pub fn png_read_filter_row_sub3_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub4_rvv
pub fn png_read_filter_row_sub4_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg3_rvv
pub fn png_read_filter_row_avg3_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg4_rvv
pub fn png_read_filter_row_avg4_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth3_rvv
pub fn png_read_filter_row_paeth3_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth4_rvv
pub fn png_read_filter_row_paeth4_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: init function of the architecture (png_init_filter_functions_rvv)
pub fn init_filter_functions_rvv(table: &mut super::FilterTable, bpp: u32) {
    todo!()
}
