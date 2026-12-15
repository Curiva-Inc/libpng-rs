//! pngrutil.c, chunk side: signature and chunk header reading, CRC handling, the zlib read helpers, every
//! `png_handle_*` chunk handler, `png_handle_unknown` and the chunk dispatch table. The row side of pngrutil.c
//! (`png_read_IDAT_data`, `png_read_filter_row*`, `png_read_start_row`, ...) lives in `rrow.rs`. Owner: worker "rutil".
// C: pngrutil.c

use crate::consts::*;
use crate::types::*;

/// Worker-owned extra `png_struct` state (`png.rd`).
#[derive(Default)]
pub struct ReadState {}

/// `png_handle_result_code`: the order is significant, `>= Saved` means the chunk was handled.
// C: pngpriv.h:png_handle_result_code
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HandleResult {
    /// bad crc or known and bad format or too long
    Error = 0,
    /// not saved in the unknown chunk list
    Discarded = 1,
    /// saved in the unknown chunk list
    Saved = 2,
    /// known, supported and handled without error
    Ok = 3,
}

/// `png_get_uint_32`: big-endian u32 from the first four bytes of `buf`.
// C: pngrutil.c:png_get_uint_32
pub fn get_uint_32(buf: &[u8]) -> u32 {
    todo!()
}
/// `png_get_int_32`: big-endian two's complement; `0x80000000` maps to 0 like the C.
// C: pngrutil.c:png_get_int_32
pub fn get_int_32(buf: &[u8]) -> i32 {
    todo!()
}
/// `png_get_uint_16`
// C: pngrutil.c:png_get_uint_16
pub fn get_uint_16(buf: &[u8]) -> u16 {
    todo!()
}

impl Png {
    /// `png_get_uint_31`: like [`get_uint_32`] but "PNG unsigned integer out of range" if above 2^31-1.
    // C: pngrutil.c:png_get_uint_31
    pub fn get_uint_31(&mut self, buf: &[u8]) -> Result<u32> {
        todo!()
    }

    /// `png_read_sig`: read and check the 8 byte signature (the rest of it when `sig_bytes` were already consumed).
    // C: pngrutil.c:png_read_sig
    pub fn read_sig(&mut self, info: &mut Info) -> Result<()> {
        todo!()
    }

    /// `png_read_chunk_header`: read length + name, reset and prime the CRC, set `chunk_name`.
    /// Returns `(length, chunk_name)`; the same `chunk_name` is in `self.chunk_name`.
    // C: pngrutil.c:png_read_chunk_header
    pub fn read_chunk_header(&mut self) -> Result<(u32, u32)> {
        todo!()
    }

    /// `png_crc_read`: read `buf.len()` bytes through the read callback and CRC them.
    // C: pngrutil.c:png_crc_read
    pub fn crc_read(&mut self, buf: &mut [u8]) -> Result<()> {
        todo!()
    }

    /// `png_crc_finish_critical`: skip `skip` bytes, read the CRC. `Ok(true)` = CRC error that was only a warning.
    // C: pngrutil.c:png_crc_finish_critical
    pub fn crc_finish_critical(&mut self, skip: u32, handle_as_ancillary: bool) -> Result<bool> {
        todo!()
    }

    /// `png_crc_finish`: skip `skip` bytes, read and check the CRC. `Ok(true)` = CRC error that was only a warning.
    // C: pngrutil.c:png_crc_finish
    pub fn crc_finish(&mut self, skip: u32) -> Result<bool> {
        todo!()
    }

    /// `png_read_buffer`: make `self.read_buffer` at least `new_size` bytes; `false` = the C NULL return.
    // C: pngrutil.c:png_read_buffer
    pub fn read_buffer(&mut self, new_size: usize) -> bool {
        todo!()
    }

    /// `png_inflate_detach_buffers`
    // C: pngrutil.c:png_inflate_detach_buffers
    pub fn inflate_detach_buffers(&mut self) {
        todo!()
    }

    /// `png_inflate_claim`: claim the zstream for `owner`; returns the zlib code (`Z_OK` on success).
    // C: pngrutil.c:png_inflate_claim
    pub fn inflate_claim(&mut self, owner: u32) -> i32 {
        todo!()
    }

    /// `png_zlib_inflate` (`PNG_INFLATE`): inflate from `zstream.input[in_pos..]` into `out`;
    /// returns `(zlib code, bytes written to out)` and advances `zstream.in_pos`.
    // C: pngrutil.c:png_zlib_inflate
    pub fn zlib_inflate(&mut self, out: &mut [u8], flush: i32) -> (i32, usize) {
        todo!()
    }

    /// `png_handle_chunk`: dispatch the current chunk (`self.chunk_name`, `length` bytes of data still unread) to
    /// its handler, applying the position / duplicate / length rules of the `read_chunks` table. Used by
    /// `png_read_info`, `png_read_end` and the progressive reader.
    // C: pngrutil.c:png_handle_chunk
    pub fn handle_chunk(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        todo!()
    }

    /// `png_handle_unknown`: unknown (or known-but-disabled) chunk handling; `keep` is the
    /// `png_chunk_unknown_handling` value. Runs the user callback, saves into `info.unknown_chunks`, errors on
    /// unhandled critical chunks.
    // C: pngrutil.c:png_handle_unknown
    pub fn handle_unknown(&mut self, info: &mut Info, length: u32, keep: i32) -> Result<HandleResult> {
        todo!()
    }
}
