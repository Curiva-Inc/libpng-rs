//! Port of arm/palette_neon_intrinsics.c.
use crate::types::*;

/// C: png_riffle_palette_neon
pub fn png_riffle_palette_neon(png: &mut Png) {
    let _ = png;
    todo!()
}

/// C: png_do_expand_palette_rgba8_neon
pub fn png_do_expand_palette_rgba8_neon(png: &Png, row_info: &RowInfo, row: &mut [u8], ssp: &mut isize, ddp: &mut isize) -> u32 {
    let _ = (png, row_info, row, ssp, ddp);
    todo!()
}

/// C: png_do_expand_palette_rgb8_neon
pub fn png_do_expand_palette_rgb8_neon(png: &Png, row_info: &RowInfo, row: &mut [u8], ssp: &mut isize, ddp: &mut isize) -> u32 {
    let _ = (png, row_info, row, ssp, ddp);
    todo!()
}
