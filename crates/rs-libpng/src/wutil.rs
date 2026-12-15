//! pngwutil.c: chunk writers, row filtering, deflate driver. Owner: worker "wutil".
use crate::types::*;

/// Worker-owned extra `png_struct` state (write side).
#[derive(Default)]
pub struct WriteState {
    /// `png_ptr->zbuffer_list`: the compression buffers (each `zbuffer_size` bytes); entry 0 is the IDAT output buffer.
    pub zbuffer_list: Vec<Vec<u8>>,
    /// IDAT output position in `zbuffer_list[0]` (`zbuffer_size - zstream.avail_out`).
    pub zout_pos: usize,
    /// `FILE *io_ptr` analogue installed by `Png::init_io_write`.
    pub writer: Option<Box<dyn std::io::Write>>,
}

/// `png_save_uint_32`
// C: pngwutil.c:png_save_uint_32
pub fn save_uint_32(buf: &mut [u8], i: u32) {
    let _ = (buf, i);
    todo!()
}

/// `png_save_uint_16`
// C: pngwutil.c:png_save_uint_16
pub fn save_uint_16(buf: &mut [u8], i: u32) {
    let _ = (buf, i);
    todo!()
}

/// `optimize_cmf`
// C: pngwutil.c:optimize_cmf
pub fn optimize_cmf(data: &mut [u8], data_size: usize) {
    let _ = (data, data_size);
    todo!()
}

/// `png_do_write_interlace`
// C: pngwutil.c:png_do_write_interlace
pub fn do_write_interlace(row_info: &mut RowInfo, row: &mut [u8], pass: i32) {
    let _ = (row_info, row, pass);
    todo!()
}

impl Png {
    // C: pngwutil.c:png_write_sig
    pub fn write_sig(&mut self) -> Result<()> {
        todo!()
    }
    // C: pngwutil.c:png_write_chunk_header
    pub fn write_chunk_header(&mut self, chunk_name: u32, length: u32) -> Result<()> {
        let _ = (chunk_name, length);
        todo!()
    }
    // C: pngwutil.c:png_write_chunk_start
    pub fn write_chunk_start(&mut self, chunk_string: &[u8], length: u32) -> Result<()> {
        let _ = (chunk_string, length);
        todo!()
    }
    // C: pngwutil.c:png_write_chunk_data
    pub fn write_chunk_data(&mut self, data: &[u8]) -> Result<()> {
        let _ = data;
        todo!()
    }
    // C: pngwutil.c:png_write_chunk_end
    pub fn write_chunk_end(&mut self) -> Result<()> {
        todo!()
    }
    // C: pngwutil.c:png_write_complete_chunk
    pub fn write_complete_chunk(&mut self, chunk_name: u32, data: &[u8]) -> Result<()> {
        let _ = (chunk_name, data);
        todo!()
    }
    // C: pngwutil.c:png_write_chunk
    pub fn write_chunk(&mut self, chunk_string: &[u8], data: &[u8]) -> Result<()> {
        let _ = (chunk_string, data);
        todo!()
    }
    // C: pngwutil.c:png_image_size
    pub fn image_size(&self) -> usize {
        todo!()
    }
    // C: pngwutil.c:png_deflate_claim. Returns the zlib return code (Z_OK on success).
    pub fn deflate_claim(&mut self, owner: u32, data_size: usize) -> Result<i32> {
        let _ = (owner, data_size);
        todo!()
    }
    /// `png_free_buffer_list`: free all but the first `keep` buffers of `zbuffer_list` (0 = free the whole list,
    /// 1 = `&zbuffer_list->next`).
    // C: pngwutil.c:png_free_buffer_list
    pub fn free_buffer_list(&mut self, keep: usize) {
        let _ = keep;
        todo!()
    }
    // C: pngwutil.c:png_compress_IDAT
    pub fn compress_IDAT(&mut self, input: &[u8], flush: i32) -> Result<()> {
        let _ = (input, flush);
        todo!()
    }
    // C: pngwutil.c:png_write_IHDR
    pub fn write_IHDR(
        &mut self,
        width: u32,
        height: u32,
        bit_depth: i32,
        color_type: i32,
        compression_type: i32,
        filter_type: i32,
        interlace_type: i32,
    ) -> Result<()> {
        let _ = (width, height, bit_depth, color_type, compression_type, filter_type, interlace_type);
        todo!()
    }
    // C: pngwutil.c:png_write_PLTE
    pub fn write_PLTE(&mut self, palette: &[Color], num_pal: u32) -> Result<()> {
        let _ = (palette, num_pal);
        todo!()
    }
    // C: pngwutil.c:png_write_IEND
    pub fn write_IEND(&mut self) -> Result<()> {
        todo!()
    }
    // C: pngwutil.c:png_write_gAMA_fixed
    pub fn write_gAMA_fixed(&mut self, file_gamma: i32) -> Result<()> {
        let _ = file_gamma;
        todo!()
    }
    // C: pngwutil.c:png_write_sRGB
    pub fn write_sRGB(&mut self, srgb_intent: i32) -> Result<()> {
        let _ = srgb_intent;
        todo!()
    }
    /// `profile` is the C `profile` pointer (`None` = NULL), `profile_len` the C `profile_len`.
    // C: pngwutil.c:png_write_iCCP
    pub fn write_iCCP(&mut self, name: &[u8], profile: Option<&[u8]>, profile_len: u32) -> Result<()> {
        let _ = (name, profile, profile_len);
        todo!()
    }
    // C: pngwutil.c:png_write_sPLT
    pub fn write_sPLT(&mut self, spalette: &SPlt) -> Result<()> {
        let _ = spalette;
        todo!()
    }
    // C: pngwutil.c:png_write_sBIT
    pub fn write_sBIT(&mut self, sbit: &Color8, color_type: i32) -> Result<()> {
        let _ = (sbit, color_type);
        todo!()
    }
    // C: pngwutil.c:png_write_cHRM_fixed
    pub fn write_cHRM_fixed(&mut self, xy: &Xy) -> Result<()> {
        let _ = xy;
        todo!()
    }
    // C: pngwutil.c:png_write_tRNS
    pub fn write_tRNS(&mut self, trans_alpha: &[u8], tran: &Color16, num_trans: i32, color_type: i32) -> Result<()> {
        let _ = (trans_alpha, tran, num_trans, color_type);
        todo!()
    }
    // C: pngwutil.c:png_write_bKGD
    pub fn write_bKGD(&mut self, back: &Color16, color_type: i32) -> Result<()> {
        let _ = (back, color_type);
        todo!()
    }
    // C: pngwutil.c:png_write_cICP
    pub fn write_cICP(
        &mut self,
        colour_primaries: u8,
        transfer_function: u8,
        matrix_coefficients: u8,
        video_full_range_flag: u8,
    ) -> Result<()> {
        let _ = (colour_primaries, transfer_function, matrix_coefficients, video_full_range_flag);
        todo!()
    }
    // C: pngwutil.c:png_write_cLLI_fixed
    pub fn write_cLLI_fixed(&mut self, max_cll: u32, max_fall: u32) -> Result<()> {
        let _ = (max_cll, max_fall);
        todo!()
    }
    // C: pngwutil.c:png_write_mDCV_fixed
    pub fn write_mDCV_fixed(
        &mut self,
        red_x: u16,
        red_y: u16,
        green_x: u16,
        green_y: u16,
        blue_x: u16,
        blue_y: u16,
        white_x: u16,
        white_y: u16,
        max_dl: u32,
        min_dl: u32,
    ) -> Result<()> {
        let _ = (red_x, red_y, green_x, green_y, blue_x, blue_y, white_x, white_y, max_dl, min_dl);
        todo!()
    }
    // C: pngwutil.c:png_write_eXIf
    pub fn write_eXIf(&mut self, exif: &[u8], num_exif: i32) -> Result<()> {
        let _ = (exif, num_exif);
        todo!()
    }
    // C: pngwutil.c:png_write_hIST
    pub fn write_hIST(&mut self, hist: &[u16], num_hist: i32) -> Result<()> {
        let _ = (hist, num_hist);
        todo!()
    }
    /// `text`: `None` = NULL; the C `text_len` argument is ignored by the C itself (it uses `strlen`).
    // C: pngwutil.c:png_write_tEXt
    pub fn write_tEXt(&mut self, key: &[u8], text: Option<&[u8]>, text_len: usize) -> Result<()> {
        let _ = (key, text, text_len);
        todo!()
    }
    // C: pngwutil.c:png_write_zTXt
    pub fn write_zTXt(&mut self, key: &[u8], text: Option<&[u8]>, compression: i32) -> Result<()> {
        let _ = (key, text, compression);
        todo!()
    }
    // C: pngwutil.c:png_write_iTXt
    pub fn write_iTXt(
        &mut self,
        compression: i32,
        key: &[u8],
        lang: Option<&[u8]>,
        lang_key: Option<&[u8]>,
        text: Option<&[u8]>,
    ) -> Result<()> {
        let _ = (compression, key, lang, lang_key, text);
        todo!()
    }
    // C: pngwutil.c:png_write_oFFs
    pub fn write_oFFs(&mut self, x_offset: i32, y_offset: i32, unit_type: i32) -> Result<()> {
        let _ = (x_offset, y_offset, unit_type);
        todo!()
    }
    // C: pngwutil.c:png_write_pCAL
    pub fn write_pCAL(
        &mut self,
        purpose: &[u8],
        x0: i32,
        x1: i32,
        type_: i32,
        nparams: i32,
        units: &[u8],
        params: &[Vec<u8>],
    ) -> Result<()> {
        let _ = (purpose, x0, x1, type_, nparams, units, params);
        todo!()
    }
    // C: pngwutil.c:png_write_sCAL_s
    pub fn write_sCAL_s(&mut self, unit: i32, width: &[u8], height: &[u8]) -> Result<()> {
        let _ = (unit, width, height);
        todo!()
    }
    // C: pngwutil.c:png_write_pHYs
    pub fn write_pHYs(&mut self, x_pixels_per_unit: u32, y_pixels_per_unit: u32, unit_type: i32) -> Result<()> {
        let _ = (x_pixels_per_unit, y_pixels_per_unit, unit_type);
        todo!()
    }
    // C: pngwutil.c:png_write_tIME
    pub fn write_tIME(&mut self, mod_time: &Time) -> Result<()> {
        let _ = mod_time;
        todo!()
    }
    // C: pngwutil.c:png_write_start_row
    pub fn write_start_row(&mut self) -> Result<()> {
        todo!()
    }
    // C: pngwutil.c:png_write_finish_row
    pub fn write_finish_row(&mut self) -> Result<()> {
        todo!()
    }
    // C: pngwutil.c:png_write_find_filter
    pub fn write_find_filter(&mut self, row_info: &RowInfo) -> Result<()> {
        let _ = row_info;
        todo!()
    }
}
