//! pngrtran.c: read transforms. Owner: worker "rtran".
use crate::consts::*;
use crate::types::*;

/// `PNG_BACKGROUND_GAMMA_FILE` (png.h; missing from the generated consts.rs).
pub const PNG_BACKGROUND_GAMMA_FILE: i32 = 2;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct RtranState {}

impl Png {
    // C: pngrtran.c:png_set_crc_action
    pub fn set_crc_action(&mut self, crit_action: i32, ancil_action: i32) {
        todo!()
    }

    // C: pngrtran.c:png_rtran_ok
    pub fn rtran_ok(&mut self, need_ihdr: bool) -> Result<bool> {
        todo!()
    }

    // C: pngrtran.c:png_set_background_fixed
    pub fn set_background_fixed(
        &mut self,
        background_color: Option<&Color16>,
        background_gamma_code: i32,
        need_expand: i32,
        background_gamma: i32,
    ) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_background
    pub fn set_background(
        &mut self,
        background_color: Option<&Color16>,
        background_gamma_code: i32,
        need_expand: i32,
        background_gamma: f64,
    ) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_scale_16
    pub fn set_scale_16(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_strip_16
    pub fn set_strip_16(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_strip_alpha
    pub fn set_strip_alpha(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_alpha_mode_fixed
    pub fn set_alpha_mode_fixed(&mut self, mode: i32, output_gamma: i32) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_alpha_mode
    pub fn set_alpha_mode(&mut self, mode: i32, output_gamma: f64) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_quantize
    pub fn set_quantize(
        &mut self,
        palette: &mut [Color],
        num_palette: i32,
        maximum_colors: i32,
        histogram: Option<&[u16]>,
        full_quantize: i32,
    ) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_gamma_fixed
    pub fn set_gamma_fixed(&mut self, scrn_gamma: i32, file_gamma: i32) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_gamma
    pub fn set_gamma(&mut self, scrn_gamma: f64, file_gamma: f64) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_expand
    pub fn set_expand(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_palette_to_rgb
    pub fn set_palette_to_rgb(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_expand_gray_1_2_4_to_8
    pub fn set_expand_gray_1_2_4_to_8(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_tRNS_to_alpha
    pub fn set_tRNS_to_alpha(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_expand_16
    pub fn set_expand_16(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_gray_to_rgb
    pub fn set_gray_to_rgb(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_rgb_to_gray_fixed
    pub fn set_rgb_to_gray_fixed(&mut self, error_action: i32, red: i32, green: i32) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_rgb_to_gray
    pub fn set_rgb_to_gray(&mut self, error_action: i32, red: f64, green: f64) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_set_read_user_transform_fn
    pub fn set_read_user_transform_fn(&mut self, read_user_transform_fn: Option<UserTransformFn>) {
        todo!()
    }

    // C: pngrtran.c:png_resolve_file_gamma
    pub fn resolve_file_gamma(&self) -> i32 {
        todo!()
    }

    // C: pngrtran.c:png_init_read_transformations
    pub fn init_read_transformations(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_read_transform_info
    pub fn read_transform_info(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    // C: pngrtran.c:png_do_read_transformations
    pub fn do_read_transformations(&mut self, row_info: &mut RowInfo) -> Result<()> {
        todo!()
    }
}

// C: pngrtran.c:png_do_unpack
pub fn do_unpack(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_unshift
pub fn do_unshift(row_info: &mut RowInfo, row: &mut [u8], sig_bits: &Color8) {
    todo!()
}

// C: pngrtran.c:png_do_scale_16_to_8
pub fn do_scale_16_to_8(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_chop
pub fn do_chop(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_read_swap_alpha
pub fn do_read_swap_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_read_invert_alpha
pub fn do_read_invert_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_read_filler
pub fn do_read_filler(row_info: &mut RowInfo, row: &mut [u8], filler: u32, flags: u32) {
    todo!()
}

// C: pngrtran.c:png_do_gray_to_rgb
pub fn do_gray_to_rgb(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_rgb_to_gray
pub fn do_rgb_to_gray(png: &Png, row_info: &mut RowInfo, row: &mut [u8]) -> i32 {
    todo!()
}

// C: pngrtran.c:png_do_compose
pub fn do_compose(row_info: &mut RowInfo, row: &mut [u8], png: &Png) {
    todo!()
}

// C: pngrtran.c:png_do_gamma
pub fn do_gamma(row_info: &mut RowInfo, row: &mut [u8], png: &Png) {
    todo!()
}

// C: pngrtran.c:png_do_encode_alpha
pub fn do_encode_alpha(row_info: &mut RowInfo, row: &mut [u8], png: &mut Png) {
    todo!()
}

// C: pngrtran.c:png_do_expand_palette
pub fn do_expand_palette(
    png: &Png,
    row_info: &mut RowInfo,
    row: &mut [u8],
    palette: &[Color],
    trans_alpha: &[u8],
    num_trans: i32,
) {
    todo!()
}

// C: pngrtran.c:png_do_expand
pub fn do_expand(row_info: &mut RowInfo, row: &mut [u8], trans_color: Option<&Color16>) {
    todo!()
}

// C: pngrtran.c:png_do_expand_16
pub fn do_expand_16(row_info: &mut RowInfo, row: &mut [u8]) {
    todo!()
}

// C: pngrtran.c:png_do_quantize
pub fn do_quantize(row_info: &mut RowInfo, row: &mut [u8], palette_lookup: &[u8], quantize_lookup: &[u8]) {
    todo!()
}
