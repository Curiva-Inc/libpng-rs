//! png.c: ASCII floating point checking and formatting, `png_fixed`.
use crate::consts::*;
use crate::types::*;

// C: png.c:png_check_fp_number. `string[..size]` is examined; returns true iff a digit was seen.
pub fn check_fp_number(string: &[u8], size: usize, statep: &mut i32, whereami: &mut usize) -> bool {
    todo!()
}
// C: png.c:png_check_fp_string. Returns the state (non-zero) or 0.
pub fn check_fp_string(string: &[u8], size: usize) -> i32 {
    todo!()
}

impl Png {
    // C: png.c:png_ascii_from_fp. Writes a NUL-terminated string into `ascii[..size]`.
    pub fn ascii_from_fp(&mut self, ascii: &mut [u8], size: usize, fp: f64, precision: u32) -> Result<()> {
        todo!()
    }
    // C: png.c:png_ascii_from_fixed
    pub fn ascii_from_fixed(&mut self, ascii: &mut [u8], size: usize, fp: i32) -> Result<()> {
        todo!()
    }
    // C: png.c:png_fixed
    pub fn fixed(&mut self, fp: f64, text: &str) -> Result<i32> {
        todo!()
    }
    // C: png.c:png_fixed_ITU
    pub fn fixed_itu(&mut self, fp: f64, text: &str) -> Result<u32> {
        todo!()
    }
}
