//! png.c: ICC profile checks, chromaticity <-> XYZ conversion, rgb-to-gray coefficients.
use crate::consts::*;
use crate::types::*;

// C: png.c:png_xy_from_XYZ. Returns 0 on success, 1 on error (like the C).
pub fn xy_from_xyz(xy: &mut Xy, xyz: &Xyz) -> i32 {
    todo!()
}
// C: png.c:png_XYZ_from_xy. Returns 0 on success, 1 on error (like the C).
pub fn xyz_from_xy(xyz: &mut Xyz, xy: &Xy) -> i32 {
    todo!()
}

impl Png {
    // C: png.c:png_icc_check_length. `Ok(false)` is the C 0 return (after a benign error/warning).
    pub fn icc_check_length(&mut self, name: &[u8], profile_length: u32) -> Result<bool> {
        todo!()
    }
    // C: png.c:png_icc_check_header (`profile`: at least the first 132 bytes)
    pub fn icc_check_header(
        &mut self,
        name: &[u8],
        profile_length: u32,
        profile: &[u8],
        color_type: i32,
    ) -> Result<bool> {
        todo!()
    }
    // C: png.c:png_icc_check_tag_table (`profile`: header plus whole tag table)
    pub fn icc_check_tag_table(&mut self, name: &[u8], profile_length: u32, profile: &[u8]) -> Result<bool> {
        todo!()
    }
    // C: png.c:png_set_rgb_coefficients
    pub fn set_rgb_coefficients(&mut self) -> Result<()> {
        todo!()
    }
}
