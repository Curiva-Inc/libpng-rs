//! png.c: fixed-point maths and gamma correction / tables.
use crate::consts::*;
use crate::types::*;

// C: png.c:png_muldiv. `Some(a * times / divisor rounded)`, `None` on a zero divisor or overflow.
pub fn muldiv(a: i32, times: i32, divisor: i32) -> Option<i32> {
    todo!()
}
// C: png.c:png_reciprocal
pub fn reciprocal(a: i32) -> i32 {
    todo!()
}
// C: png.c:png_reciprocal2
pub fn reciprocal2(a: i32, b: i32) -> i32 {
    todo!()
}
// C: png.c:png_gamma_significant
pub fn gamma_significant(gamma_val: i32) -> bool {
    todo!()
}
// C: png.c:png_gamma_8bit_correct
pub fn gamma_8bit_correct(value: u32, gamma_val: i32) -> u8 {
    todo!()
}
// C: png.c:png_gamma_16bit_correct
pub fn gamma_16bit_correct(value: u32, gamma_val: i32) -> u16 {
    todo!()
}

impl Png {
    // C: png.c:png_gamma_correct
    pub fn gamma_correct(&self, value: u32, gamma_val: i32) -> u16 {
        todo!()
    }
    // C: png.c:png_destroy_gamma_table
    pub fn destroy_gamma_table(&mut self) {
        todo!()
    }
    // C: png.c:png_build_gamma_table
    pub fn build_gamma_table(&mut self, bit_depth: i32) -> Result<()> {
        todo!()
    }
}
