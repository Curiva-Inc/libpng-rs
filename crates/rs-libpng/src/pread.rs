//! pngpread.c: the progressive reader. Owner: worker "pread".
// C: pngpread.c
use crate::types::*;

/// Worker-owned extra `png_struct` state (the progressive fields of pngstruct.h).
#[derive(Default)]
pub struct ProgState {
    /// `save_buffer` (always `save_buffer_max` bytes long once allocated); `save_buffer_ptr` is an offset into it.
    pub save_buffer: Vec<u8>,
    pub save_buffer_ptr: usize,
    /// `current_buffer`: an owned copy of the buffer given to `png_process_data`; `current_buffer_ptr` is an offset.
    pub current_buffer: Vec<u8>,
    pub current_buffer_ptr: usize,
    pub push_length: u32,
    pub skip_length: u32,
    pub save_buffer_size: usize,
    pub save_buffer_max: usize,
    pub buffer_size: usize,
    pub current_buffer_size: usize,
    pub process_mode: i32,
    pub cur_palette: i32,
    /// `zstream.next_out` as an offset into `row_buf` and `zstream.avail_out` of the progressive IDAT inflate.
    pub out_pos: usize,
    pub avail_out: usize,
    /// Address of the row copy handed to the row callback (see `progressive_combine_row`).
    pub cb_row_addr: usize,
}

/// Push model modes
pub const PNG_READ_SIG_MODE: i32 = 0;
pub const PNG_READ_CHUNK_MODE: i32 = 1;
pub const PNG_READ_IDAT_MODE: i32 = 2;
pub const PNG_READ_tEXt_MODE: i32 = 4;
pub const PNG_READ_zTXt_MODE: i32 = 5;
pub const PNG_READ_DONE_MODE: i32 = 6;
pub const PNG_READ_iTXt_MODE: i32 = 7;
pub const PNG_ERROR_MODE: i32 = 8;

impl Png {
    // C: pngpread.c:png_process_data
    pub fn process_data(&mut self, info: &mut Info, buffer: &[u8]) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_process_data_pause
    pub fn process_data_pause(&mut self, save: bool) -> Result<usize> {
        todo!()
    }

    // C: pngpread.c:png_process_data_skip
    pub fn process_data_skip(&mut self) -> Result<u32> {
        todo!()
    }

    // C: pngpread.c:png_process_some_data
    pub fn process_some_data(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_read_sig
    pub fn push_read_sig(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_read_chunk
    pub fn push_read_chunk(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_fill_buffer
    pub fn push_fill_buffer(&mut self, buffer: &mut [u8]) {
        todo!()
    }

    // C: pngpread.c:png_push_save_buffer
    pub fn push_save_buffer(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_restore_buffer
    pub fn push_restore_buffer(&mut self, buffer: &[u8]) {
        todo!()
    }

    // C: pngpread.c:png_push_read_IDAT
    pub fn push_read_idat(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_process_IDAT_data
    pub fn process_idat_data(&mut self, buffer: &[u8]) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_process_row
    pub fn push_process_row(&mut self) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_read_push_finish_row
    pub fn read_push_finish_row(&mut self) {
        todo!()
    }

    // C: pngpread.c:png_push_have_info
    pub fn push_have_info(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_have_end
    pub fn push_have_end(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_push_have_row
    pub fn push_have_row(&mut self, row: bool) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_progressive_combine_row
    pub fn progressive_combine_row(&self, old_row: &mut [u8], new_row: Option<&[u8]>) -> Result<()> {
        todo!()
    }

    // C: pngpread.c:png_set_progressive_read_fn
    pub fn set_progressive_read_fn(
        &mut self,
        progressive_ptr: usize,
        info_fn: Option<ProgInfoFn>,
        row_fn: Option<ProgRowFn>,
        end_fn: Option<ProgInfoFn>,
    ) {
        todo!()
    }

    // C: pngpread.c:png_get_progressive_ptr
    pub fn get_progressive_ptr(&self) -> usize {
        todo!()
    }
}
