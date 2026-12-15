//! pngset.c: the `png_set_*` setters. Methods are `Png::set_xxx(&mut self, info: &mut Info, ..)`; a setter returns
//! `Result` iff the C can raise an error through it (png_error, png_app_error, png_chunk_report, png_fixed, ...).
// C: pngset.c

use crate::consts::*;
use crate::types::*;

impl Png {
    // C: pngset.c:png_set_bKGD
    pub fn set_bKGD(&mut self, info: &mut Info, background: &Color16) {
        todo!()
    }

    // C: pngset.c:png_set_cHRM_fixed
    pub fn set_cHRM_fixed(&mut self, info: &mut Info, white_x: i32, white_y: i32, red_x: i32, red_y: i32, green_x: i32, green_y: i32, blue_x: i32, blue_y: i32) {
        todo!()
    }

    // C: pngset.c:png_set_cHRM_XYZ_fixed
    pub fn set_cHRM_XYZ_fixed(&mut self, info: &mut Info, red_x: i32, red_y: i32, red_z: i32, green_x: i32, green_y: i32, green_z: i32, blue_x: i32, blue_y: i32, blue_z: i32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_cHRM
    pub fn set_cHRM(&mut self, info: &mut Info, white_x: f64, white_y: f64, red_x: f64, red_y: f64, green_x: f64, green_y: f64, blue_x: f64, blue_y: f64) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_cHRM_XYZ
    pub fn set_cHRM_XYZ(&mut self, info: &mut Info, red_x: f64, red_y: f64, red_z: f64, green_x: f64, green_y: f64, green_z: f64, blue_x: f64, blue_y: f64, blue_z: f64) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_cICP
    pub fn set_cICP(&mut self, info: &mut Info, colour_primaries: u8, transfer_function: u8, matrix_coefficients: u8, video_full_range_flag: u8) {
        todo!()
    }

    // C: pngset.c:png_set_cLLI_fixed
    pub fn set_cLLI_fixed(&mut self, info: &mut Info, max_cll: u32, max_fall: u32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_cLLI
    pub fn set_cLLI(&mut self, info: &mut Info, max_cll: f64, max_fall: f64) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_mDCV_fixed
    pub fn set_mDCV_fixed(&mut self, info: &mut Info, white_x: i32, white_y: i32, red_x: i32, red_y: i32, green_x: i32, green_y: i32, blue_x: i32, blue_y: i32, max_dl: u32, min_dl: u32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_mDCV
    pub fn set_mDCV(&mut self, info: &mut Info, white_x: f64, white_y: f64, red_x: f64, red_y: f64, green_x: f64, green_y: f64, blue_x: f64, blue_y: f64, max_dl: f64, min_dl: f64) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_eXIf
    pub fn set_eXIf(&mut self) {
        todo!()
    }

    // C: pngset.c:png_set_eXIf_1
    pub fn set_eXIf_1(&mut self, info: &mut Info, exif: &[u8]) {
        todo!()
    }

    // C: pngset.c:png_set_gAMA_fixed
    pub fn set_gAMA_fixed(&mut self, info: &mut Info, file_gamma: i32) {
        todo!()
    }

    // C: pngset.c:png_set_gAMA
    pub fn set_gAMA(&mut self, info: &mut Info, file_gamma: f64) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_hIST
    pub fn set_hIST(&mut self, info: &mut Info, hist: &[u16]) {
        todo!()
    }

    // C: pngset.c:png_set_IHDR
    pub fn set_IHDR(&mut self, info: &mut Info, width: u32, height: u32, bit_depth: i32, color_type: i32, interlace_type: i32, compression_type: i32, filter_type: i32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_oFFs
    pub fn set_oFFs(&mut self, info: &mut Info, offset_x: i32, offset_y: i32, unit_type: i32) {
        todo!()
    }

    // C: pngset.c:png_set_pCAL
    pub fn set_pCAL(&mut self, info: &mut Info, purpose: &[u8], x0: i32, x1: i32, pcal_type: i32, nparams: i32, units: &[u8], params: &[&[u8]]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_sCAL_s
    pub fn set_sCAL_s(&mut self, info: &mut Info, unit: i32, swidth: &[u8], sheight: &[u8]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_sCAL
    pub fn set_sCAL(&mut self, info: &mut Info, unit: i32, width: f64, height: f64) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_sCAL_fixed
    pub fn set_sCAL_fixed(&mut self, info: &mut Info, unit: i32, width: i32, height: i32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_pHYs
    pub fn set_pHYs(&mut self, info: &mut Info, res_x: u32, res_y: u32, unit_type: i32) {
        todo!()
    }

    // C: pngset.c:png_set_PLTE
    pub fn set_PLTE(&mut self, info: &mut Info, palette: &[Color], num_palette: i32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_sBIT
    pub fn set_sBIT(&mut self, info: &mut Info, sig_bit: &Color8) {
        todo!()
    }

    // C: pngset.c:png_set_sRGB
    pub fn set_sRGB(&mut self, info: &mut Info, srgb_intent: i32) {
        todo!()
    }

    // C: pngset.c:png_set_sRGB_gAMA_and_cHRM
    pub fn set_sRGB_gAMA_and_cHRM(&mut self, info: &mut Info, srgb_intent: i32) {
        todo!()
    }

    // C: pngset.c:png_set_iCCP
    pub fn set_iCCP(&mut self, info: &mut Info, name: &[u8], compression_type: i32, profile: &[u8]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_text
    pub fn set_text(&mut self, info: &mut Info, text: &[Text]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_text_opt
    pub fn set_text_opt(&mut self, info: &mut Info, text: &[Option<&Text>]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_text_2
    pub fn set_text_2(&mut self, info: &mut Info, text: &[Text]) -> Result<i32> {
        todo!()
    }

    // C: pngset.c:png_set_text_2_opt
    pub fn set_text_2_opt(&mut self, info: &mut Info, text: &[Option<&Text>]) -> Result<i32> {
        todo!()
    }

    // C: pngset.c:png_set_tIME
    pub fn set_tIME(&mut self, info: &mut Info, mod_time: &Time) {
        todo!()
    }

    // C: pngset.c:png_set_tRNS
    pub fn set_tRNS(&mut self, info: &mut Info, trans_alpha: Option<&[u8]>, num_trans: i32, trans_color: Option<&Color16>) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_sPLT
    pub fn set_sPLT(&mut self, info: &mut Info, entries: &[SPlt]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_sPLT_opt
    pub fn set_sPLT_opt(&mut self, info: &mut Info, entries: &[Option<&SPlt>]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_unknown_chunks
    pub fn set_unknown_chunks(&mut self, info: &mut Info, unknowns: &[UnknownChunk]) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_unknown_chunk_location
    pub fn set_unknown_chunk_location(&mut self, info: &mut Info, chunk: i32, location: i32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_permit_mng_features
    pub fn permit_mng_features(&mut self, mng_features: u32) -> u32 {
        todo!()
    }

    // C: pngset.c:png_set_keep_unknown_chunks
    pub fn set_keep_unknown_chunks(&mut self, keep: i32, chunk_list: Option<&[u8]>, num_chunks_in: i32) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_read_user_chunk_fn
    pub fn set_read_user_chunk_fn(&mut self, user_chunk_ptr: usize, read_user_chunk_fn: Option<UserChunkFn>) {
        todo!()
    }

    // C: pngset.c:png_set_rows
    pub fn set_rows(&mut self, info: &mut Info, row_pointers: Option<Vec<Vec<u8>>>) {
        todo!()
    }

    // C: pngset.c:png_set_compression_buffer_size
    pub fn set_compression_buffer_size(&mut self, size: usize) -> Result<()> {
        todo!()
    }

    // C: pngset.c:png_set_invalid
    pub fn set_invalid(&mut self, info: &mut Info, mask: i32) {
        todo!()
    }

    // C: pngset.c:png_set_user_limits
    pub fn set_user_limits(&mut self, user_width_max: u32, user_height_max: u32) {
        todo!()
    }

    // C: pngset.c:png_set_chunk_cache_max
    pub fn set_chunk_cache_max(&mut self, user_chunk_cache_max: u32) {
        todo!()
    }

    // C: pngset.c:png_set_chunk_malloc_max
    pub fn set_chunk_malloc_max(&mut self, user_chunk_malloc_max: usize) {
        todo!()
    }

    // C: pngset.c:png_set_benign_errors
    pub fn set_benign_errors(&mut self, allowed: i32) {
        todo!()
    }

    // C: pngset.c:png_set_check_for_invalid_index
    pub fn set_check_for_invalid_index(&mut self, allowed: i32) {
        todo!()
    }

    // C: pngset.c:png_check_keyword
    pub fn check_keyword(&mut self, key: Option<&[u8]>, new_key: &mut [u8; 80]) -> u32 {
        todo!()
    }

}
