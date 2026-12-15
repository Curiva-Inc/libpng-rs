//! pngtrans.c: transforms shared by read and write (swap, invert, bgr, packing, shift, interlace, filler, user transform info).
//! Owner: worker "rtran".
use crate::consts::*;
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct TransState {}

impl Png {
    // C: pngtrans.c:png_set_bgr
    pub fn set_bgr(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_set_swap
    pub fn set_swap(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_set_packing
    pub fn set_packing(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_set_packswap
    pub fn set_packswap(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_set_shift
    pub fn set_shift(&mut self, true_bits: Option<&Color8>) -> Result<()> {
        todo!()
    }
    // C: pngtrans.c:png_set_interlace_handling
    pub fn set_interlace_handling(&mut self) -> i32 {
        todo!()
    }
    // C: pngtrans.c:png_set_filler
    pub fn set_filler(&mut self, filler: u32, filler_loc: i32) -> Result<()> {
        todo!()
    }
    // C: pngtrans.c:png_set_add_alpha
    pub fn set_add_alpha(&mut self, filler: u32, filler_loc: i32) -> Result<()> {
        todo!()
    }
    // C: pngtrans.c:png_set_swap_alpha
    pub fn set_swap_alpha(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_set_invert_alpha
    pub fn set_invert_alpha(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_set_invert_mono
    pub fn set_invert_mono(&mut self) {
        todo!()
    }
    // C: pngtrans.c:png_do_check_palette_indexes
    pub fn do_check_palette_indexes(&mut self, row_info: &RowInfo) {
        todo!()
    }
    // C: pngtrans.c:png_set_user_transform_info
    pub fn set_user_transform_info(
        &mut self,
        user_transform_ptr: usize,
        user_transform_depth: i32,
        user_transform_channels: i32,
    ) -> Result<()> {
        todo!()
    }
    // C: pngtrans.c:png_get_user_transform_ptr
    pub fn get_user_transform_ptr(&self) -> usize {
        todo!()
    }
    // C: pngtrans.c:png_get_current_row_number
    pub fn get_current_row_number(&self) -> u32 {
        todo!()
    }
    // C: pngtrans.c:png_get_current_pass_number
    pub fn get_current_pass_number(&self) -> u8 {
        todo!()
    }
}

// C: pngtrans.c:png_do_invert
pub fn do_invert(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngtrans.c:png_do_swap
pub fn do_swap(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngtrans.c:png_do_packswap
pub fn do_packswap(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngtrans.c:png_do_strip_channel
pub fn do_strip_channel(row_info: &mut RowInfo, row: &mut [u8], at_start: i32) {
    todo!()
}

// C: pngtrans.c:png_do_bgr
pub fn do_bgr(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}
