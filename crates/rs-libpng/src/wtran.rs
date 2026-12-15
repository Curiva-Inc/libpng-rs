//! pngwtran.c: write transforms. Owner: worker "wutil".
use crate::types::*;

/// `png_do_pack`: pack 8-bit-per-pixel gray/palette rows into `bit_depth` bits per pixel.
// C: pngwtran.c:png_do_pack
pub fn do_pack(row_info: &mut RowInfo, row: &mut [u8], bit_depth: u32) {
    let _ = (row_info, row, bit_depth);
    todo!()
}

/// `png_do_shift`
// C: pngwtran.c:png_do_shift
pub fn do_shift(row_info: &mut RowInfo, row: &mut [u8], bit_depth: &Color8) {
    let _ = (row_info, row, bit_depth);
    todo!()
}

/// `png_do_write_swap_alpha`
// C: pngwtran.c:png_do_write_swap_alpha
pub fn do_write_swap_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    let _ = (row_info, row);
    todo!()
}

/// `png_do_write_invert_alpha`
// C: pngwtran.c:png_do_write_invert_alpha
pub fn do_write_invert_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    let _ = (row_info, row);
    todo!()
}

impl Png {
    /// `png_do_write_transformations`: operates on `row_buf + 1` (`big_row_buf[ROW_OFF + 1..]`).
    // C: pngwtran.c:png_do_write_transformations
    pub fn do_write_transformations(&mut self, row_info: &mut RowInfo) -> Result<()> {
        let _ = row_info;
        todo!()
    }
}
