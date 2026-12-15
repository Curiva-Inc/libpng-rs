//! Port of mips/filter_msa_intrinsics.c (see module docs of `simd`).
use crate::types::*;

/// C: png_read_filter_row_up_msa
pub fn png_read_filter_row_up_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub3_msa
pub fn png_read_filter_row_sub3_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_sub4_msa
pub fn png_read_filter_row_sub4_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg3_msa
pub fn png_read_filter_row_avg3_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_avg4_msa
pub fn png_read_filter_row_avg4_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth3_msa
pub fn png_read_filter_row_paeth3_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: png_read_filter_row_paeth4_msa
pub fn png_read_filter_row_paeth4_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let _ = (row_info, row, prev_row);
    todo!()
}

/// C: init function of the architecture (png_init_filter_functions_mips)
pub fn init_filter_functions_mips(table: &mut super::FilterTable, bpp: u32, options: u32) {
    todo!()
}
