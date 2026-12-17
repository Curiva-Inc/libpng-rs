//! pngpread.c: the progressive reader. Owner: worker "pread".
//!
//! # Reading as the bytes arrive
//!
//! Instead of the library asking for bytes, the caller pushes whatever has arrived with [`Png::process_data`],
//! and three callbacks report progress: header complete, one row, end of file.
//!
//! ```
//! use rs_libpng::png::PNG_LIBPNG_VER_STRING;
//! use rs_libpng::*;
//! use std::cell::RefCell;
//! use std::rc::Rc;
//!
//! # fn main() -> Result<()> {
//! # let file = {
//! #     let mut image = simplified::Image::new();
//! #     (image.width, image.height, image.format) = (3, 2, PNG_FORMAT_GRAY as u32);
//! #     image.write_to_memory(false, &[10, 20, 30, 40, 50, 60], 0, None).unwrap()
//! # };
//! let rows = Rc::new(RefCell::new(Vec::<Vec<u8>>::new()));
//! let done = Rc::new(RefCell::new(false));
//! let mut png = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version");
//! let mut info = Info::new();
//!
//! let (r1, r2, d) = (rows.clone(), rows.clone(), done.clone());
//! png.set_progressive_read_fn(
//!     0,
//!     // the header is complete: choose transforms, allocate
//!     Some(Box::new(move |png: &mut Png, info: &mut Info| {
//!         png.set_interlace_handling();
//!         png.read_update_info(info)?;
//!         *r1.borrow_mut() = vec![vec![0; png.get_rowbytes(info)]; png.get_image_height(info) as usize];
//!         Ok(())
//!     })),
//!     // one row (of one interlace pass) is ready
//!     Some(Box::new(move |png: &mut Png, new_row: Option<&mut [u8]>, row: u32, _pass: i32| {
//!         png.progressive_combine_row(&mut r2.borrow_mut()[row as usize], new_row.as_deref())
//!     })),
//!     // IEND was read
//!     Some(Box::new(move |_: &mut Png, _: &mut Info| {
//!         *d.borrow_mut() = true;
//!         Ok(())
//!     })),
//! );
//!
//! for piece in file.chunks(16) {
//!     png.process_data(&mut info, piece)?; // `Err`: the data is not a valid PNG
//! }
//! assert!(*done.borrow());
//! assert_eq!(*rows.borrow(), [[10, 20, 30], [40, 50, 60]]);
//! # Ok(())
//! # }
//! ```
//!
//! A file that simply stops is not an error for this reader: the end callback is never called.
// C: pngpread.c
use crate::consts::*;
use crate::png::sig_cmp;
use crate::rrow::{do_read_interlace, read_filter_row};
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
    /// Bumped by `set_progressive_read_fn`; tells the take/restore of a callback slot that the callback replaced it.
    pub cb_gen: u32,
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

const CHUNK_IHDR: u32 = u32::from_be_bytes(*b"IHDR");
const CHUNK_PLTE: u32 = u32::from_be_bytes(*b"PLTE");
const CHUNK_IDAT: u32 = u32::from_be_bytes(*b"IDAT");
const CHUNK_IEND: u32 = u32::from_be_bytes(*b"IEND");

// Arrays to facilitate interlacing - use pass (0 - 6) as index.
/// Start of interlace block
const PNG_PASS_START: [u8; 7] = [0, 4, 0, 2, 0, 1, 0];
/// Offset to next interlace block
const PNG_PASS_INC: [u8; 7] = [8, 8, 4, 4, 2, 2, 1];
/// Start of interlace block in the y direction
const PNG_PASS_YSTART: [u8; 7] = [0, 0, 4, 0, 2, 0, 1];
/// Offset to next interlace block in the y direction
const PNG_PASS_YINC: [u8; 7] = [8, 8, 8, 4, 4, 2, 2];

impl Png {
    /// `PNG_PUSH_SAVE_BUFFER_IF_FULL` condition: `push_length + 4 > buffer_size` (png_uint_32 arithmetic).
    fn push_buffer_full(&self) -> bool {
        (self.pr.push_length.wrapping_add(4) as usize) > self.pr.buffer_size
    }

    /// `png_process_data`: feed the next piece of the file, of any size. The callbacks installed with
    /// [`Png::set_progressive_read_fn`] run from inside this call. `Err` means the data is not a valid PNG.
    // C: pngpread.c:png_process_data
    pub fn process_data(&mut self, info: &mut Info, buffer: &[u8]) -> Result<()> {
        self.push_restore_buffer(buffer);

        while self.pr.buffer_size != 0 {
            self.process_some_data(info)?;
        }
        Ok(())
    }

    // C: pngpread.c:png_process_data_pause
    pub fn process_data_pause(&mut self, save: bool) -> Result<usize> {
        // It's easiest for the caller if we do the save; then the caller doesn't have to supply the same data again.
        if save {
            self.push_save_buffer()?;
        } else {
            // This includes any pending saved bytes:
            let remaining = self.pr.buffer_size;
            self.pr.buffer_size = 0;

            // So subtract the saved buffer size, unless all the data is actually 'saved', in which case we just
            // return 0
            if self.pr.save_buffer_size < remaining {
                return Ok(remaining - self.pr.save_buffer_size);
            }
        }

        Ok(0)
    }

    // C: pngpread.c:png_process_data_skip
    pub fn process_data_skip(&mut self) -> Result<u32> {
        self.app_warning(
            "png_process_data_skip is not implemented in any current version of libpng",
        )?;
        Ok(0)
    }

    // C: pngpread.c:png_process_some_data
    pub fn process_some_data(&mut self, info: &mut Info) -> Result<()> {
        match self.pr.process_mode {
            PNG_READ_SIG_MODE => self.push_read_sig(info),
            PNG_READ_CHUNK_MODE => self.push_read_chunk(info),
            PNG_READ_IDAT_MODE => self.push_read_idat(),
            _ => {
                self.pr.buffer_size = 0;
                Ok(())
            }
        }
    }

    // C: pngpread.c:png_push_read_sig
    pub fn push_read_sig(&mut self, info: &mut Info) -> Result<()> {
        let num_checked = (self.sig_bytes as usize).min(8); // SAFE, does not exceed 8
        let mut num_to_check = 8 - num_checked;

        if self.pr.buffer_size < num_to_check {
            num_to_check = self.pr.buffer_size;
        }

        let mut tmp = vec![0u8; num_to_check];
        self.push_fill_buffer(&mut tmp);
        info.signature[num_checked..num_checked + num_to_check].copy_from_slice(&tmp);
        self.sig_bytes = (self.sig_bytes as usize).wrapping_add(num_to_check) as u8;

        if sig_cmp(&info.signature, num_checked, num_to_check) != 0 {
            // `num_to_check - 4` is a size_t subtraction in C and wraps when num_to_check < 4.
            if num_checked < 4
                && sig_cmp(&info.signature, num_checked, num_to_check.wrapping_sub(4)) != 0
            {
                return Err(self.error("Not a PNG file"));
            } else {
                return Err(self.error("PNG file corrupted by ASCII conversion"));
            }
        } else if self.sig_bytes >= 8 {
            self.pr.process_mode = PNG_READ_CHUNK_MODE;
        }
        Ok(())
    }

    // C: pngpread.c:png_push_read_chunk
    // mirrors the C `else if ((keep = png_chunk_unknown_handling(...)) != 0)` assignment-in-condition.
    #[allow(clippy::blocks_in_conditions)]
    pub fn push_read_chunk(&mut self, info: &mut Info) -> Result<()> {
        // First we make sure we have enough data for the 4-byte chunk name and the 4-byte chunk length before
        // proceeding with decoding the chunk data. To fully decode each of these chunks, we also make sure we have
        // enough data in the buffer for the 4-byte CRC at the end of every chunk (except IDAT, which is handled
        // separately).
        if self.mode & PNG_HAVE_CHUNK_HEADER == 0 {
            if self.pr.buffer_size < 8 {
                return self.push_save_buffer();
            }
            self.pr.push_length = self.read_chunk_header()?.0;
            self.mode |= PNG_HAVE_CHUNK_HEADER;
        }

        let chunk_name = self.chunk_name;

        if chunk_name == CHUNK_IDAT {
            if self.mode & PNG_AFTER_IDAT != 0 {
                self.mode |= PNG_HAVE_CHUNK_AFTER_IDAT;
            }

            // If we reach an IDAT chunk, this means we have read all of the header chunks, and we can start reading
            // the image (or if this is called after the image has been read - we have an error).
            if self.mode & PNG_HAVE_IHDR == 0 {
                return Err(self.error("Missing IHDR before IDAT"));
            } else if self.color_type == PNG_COLOR_TYPE_PALETTE && self.mode & PNG_HAVE_PLTE == 0 {
                return Err(self.error("Missing PLTE before IDAT"));
            }

            self.pr.process_mode = PNG_READ_IDAT_MODE;

            if self.mode & PNG_HAVE_IDAT != 0
                && self.mode & PNG_HAVE_CHUNK_AFTER_IDAT == 0
                && self.pr.push_length == 0
            {
                return Ok(());
            }

            self.mode |= PNG_HAVE_IDAT;

            if self.mode & PNG_AFTER_IDAT != 0 {
                self.benign_error("Too many IDATs found")?;
            }
        } else if self.mode & PNG_HAVE_IDAT != 0 {
            // These flags must be set consistently for all non-IDAT chunks, including the unknown chunks.
            self.mode |= PNG_HAVE_CHUNK_AFTER_IDAT | PNG_AFTER_IDAT;
        }

        let keep;
        if chunk_name == CHUNK_IHDR {
            if self.pr.push_length != 13 {
                return Err(self.error("Invalid IHDR length"));
            }

            if self.push_buffer_full() {
                return self.push_save_buffer();
            }
            let len = self.pr.push_length;
            self.handle_chunk(info, len)?;
        } else if chunk_name == CHUNK_IEND {
            if self.push_buffer_full() {
                return self.push_save_buffer();
            }
            let len = self.pr.push_length;
            self.handle_chunk(info, len)?;

            self.pr.process_mode = PNG_READ_DONE_MODE;
            self.push_have_end(info)?;
        } else if {
            keep = self.chunk_unknown_handling(chunk_name);
            keep != 0
        } {
            if self.push_buffer_full() {
                return self.push_save_buffer();
            }
            let len = self.pr.push_length;
            self.handle_unknown(info, len, keep)?;

            if chunk_name == CHUNK_PLTE {
                self.mode |= PNG_HAVE_PLTE;
            }
        } else if chunk_name == CHUNK_IDAT {
            self.idat_size = self.pr.push_length;
            self.pr.process_mode = PNG_READ_IDAT_MODE;
            self.push_have_info(info)?;
            self.pr.avail_out = png_rowbytes(self.pixel_depth as usize, self.iwidth as usize)
                .wrapping_add(1) as u32 as usize;
            self.pr.out_pos = 0;
            return Ok(());
        } else {
            if self.push_buffer_full() {
                return self.push_save_buffer();
            }
            let len = self.pr.push_length;
            self.handle_chunk(info, len)?;
        }

        self.mode &= !PNG_HAVE_CHUNK_HEADER;
        Ok(())
    }

    // C: pngpread.c:png_push_fill_buffer
    pub fn push_fill_buffer(&mut self, buffer: &mut [u8]) {
        let mut length = buffer.len();
        let mut off = 0usize;
        if self.pr.save_buffer_size != 0 {
            // DEVIATION: clamped to the real buffer (the sizes only disagree after the C's size_t wrap-around, which
            // reads out of bounds there).
            let p = self.pr.save_buffer_ptr;
            let save_size = length
                .min(self.pr.save_buffer_size)
                .min(self.pr.save_buffer.len().saturating_sub(p));

            buffer[off..off + save_size].copy_from_slice(&self.pr.save_buffer[p..p + save_size]);
            length -= save_size;
            off += save_size;
            self.pr.buffer_size = self.pr.buffer_size.wrapping_sub(save_size);
            self.pr.save_buffer_size -= save_size;
            self.pr.save_buffer_ptr += save_size;
        }
        if length != 0 && self.pr.current_buffer_size != 0 {
            let p = self.pr.current_buffer_ptr;
            let save_size = length
                .min(self.pr.current_buffer_size)
                .min(self.pr.current_buffer.len().saturating_sub(p));

            buffer[off..off + save_size].copy_from_slice(&self.pr.current_buffer[p..p + save_size]);
            self.pr.buffer_size = self.pr.buffer_size.wrapping_sub(save_size);
            self.pr.current_buffer_size -= save_size;
            self.pr.current_buffer_ptr += save_size;
        }
    }

    // C: pngpread.c:png_push_save_buffer
    pub fn push_save_buffer(&mut self) -> Result<()> {
        if self.pr.save_buffer_size != 0 && self.pr.save_buffer_ptr != 0 {
            let p = self.pr.save_buffer_ptr;
            let n = self.pr.save_buffer_size;
            self.pr.save_buffer.copy_within(p..p + n, 0);
        }
        if self
            .pr
            .save_buffer_size
            .wrapping_add(self.pr.current_buffer_size)
            > self.pr.save_buffer_max
        {
            if self.pr.save_buffer_size > usize::MAX - self.pr.current_buffer_size.wrapping_add(256)
            {
                return Err(self.error("Potential overflow of save_buffer"));
            }

            let new_max = self.pr.save_buffer_size + self.pr.current_buffer_size + 256;
            // png_malloc_warn: a failed allocation warns "Out of memory" and yields NULL.
            let mut new_buffer: Vec<u8> = Vec::new();
            if new_max > self.alloc_limit || new_buffer.try_reserve_exact(new_max).is_err() {
                self.warning("Out of memory");
                // DEVIATION: the C frees the old buffer here and leaves a dangling state; the old buffer is kept so
                // that a caller that continues after the error cannot cause an out-of-range access.
                return Err(self.error("Insufficient memory for save_buffer"));
            }
            new_buffer.resize(new_max, 0);

            if !self.pr.save_buffer.is_empty() {
                let n = self.pr.save_buffer_size;
                new_buffer[..n].copy_from_slice(&self.pr.save_buffer[..n]);
            } else if self.pr.save_buffer_size != 0 {
                return Err(self.error("save_buffer error"));
            }
            self.pr.save_buffer = new_buffer;
            self.pr.save_buffer_max = new_max;
        }
        if self.pr.current_buffer_size != 0 {
            let dst = self.pr.save_buffer_size;
            let src = self.pr.current_buffer_ptr;
            let n = self.pr.current_buffer_size;
            self.pr.save_buffer[dst..dst + n]
                .copy_from_slice(&self.pr.current_buffer[src..src + n]);
            self.pr.save_buffer_size += n;
            self.pr.current_buffer_size = 0;
        }
        self.pr.save_buffer_ptr = 0;
        self.pr.buffer_size = 0;
        Ok(())
    }

    // C: pngpread.c:png_push_restore_buffer
    pub fn push_restore_buffer(&mut self, buffer: &[u8]) {
        self.pr.current_buffer.clear();
        self.pr.current_buffer.extend_from_slice(buffer);
        self.pr.current_buffer_size = buffer.len();
        self.pr.buffer_size = buffer.len().wrapping_add(self.pr.save_buffer_size);
        self.pr.current_buffer_ptr = 0;
    }

    // C: pngpread.c:png_push_read_IDAT
    pub fn push_read_idat(&mut self) -> Result<()> {
        if self.mode & PNG_HAVE_CHUNK_HEADER == 0 {
            let mut chunk_length = [0u8; 4];
            let mut chunk_tag = [0u8; 4];

            // TODO (C): this code can be commoned up with the same code in push_read
            if self.pr.buffer_size < 8 {
                return self.push_save_buffer();
            }
            self.push_fill_buffer(&mut chunk_length);
            self.pr.push_length = self.get_uint_31(&chunk_length)?;
            self.reset_crc();
            self.crc_read(&mut chunk_tag)?;
            self.chunk_name = u32::from_be_bytes(chunk_tag);
            self.mode |= PNG_HAVE_CHUNK_HEADER;

            if self.chunk_name != CHUNK_IDAT {
                self.pr.process_mode = PNG_READ_CHUNK_MODE;

                if self.flags & PNG_FLAG_ZSTREAM_ENDED == 0 {
                    return Err(self.error("Not enough compressed data"));
                }

                return Ok(());
            }

            self.idat_size = self.pr.push_length;
        }

        if self.idat_size != 0 && self.pr.save_buffer_size != 0 {
            let mut save_size = self.pr.save_buffer_size;
            let mut idat_size = self.idat_size;

            // We want the smaller of 'idat_size' and 'save_buffer_size'.
            if (idat_size as usize) < save_size {
                save_size = idat_size as usize;
            } else {
                idat_size = save_size as u32;
            }

            let p = self.pr.save_buffer_ptr;
            let Some(data) = self
                .pr
                .save_buffer
                .get(p..p.wrapping_add(save_size))
                .map(|d| d.to_vec())
            else {
                return Err(self.error("save_buffer error"));
            };
            self.calculate_crc(&data);

            self.process_idat_data(&data)?;

            self.idat_size -= idat_size;
            self.pr.buffer_size = self.pr.buffer_size.wrapping_sub(save_size);
            self.pr.save_buffer_size = self.pr.save_buffer_size.wrapping_sub(save_size);
            self.pr.save_buffer_ptr = self.pr.save_buffer_ptr.wrapping_add(save_size);
        }

        if self.idat_size != 0 && self.pr.current_buffer_size != 0 {
            let mut save_size = self.pr.current_buffer_size;
            let mut idat_size = self.idat_size;

            // We want the smaller of 'idat_size' and 'current_buffer_size'.
            if (idat_size as usize) < save_size {
                save_size = idat_size as usize;
            } else {
                idat_size = save_size as u32;
            }

            let p = self.pr.current_buffer_ptr;
            let Some(data) = self
                .pr
                .current_buffer
                .get(p..p.wrapping_add(save_size))
                .map(|d| d.to_vec())
            else {
                return Err(self.error("current_buffer error"));
            };
            self.calculate_crc(&data);

            self.process_idat_data(&data)?;

            self.idat_size -= idat_size;
            self.pr.buffer_size = self.pr.buffer_size.wrapping_sub(save_size);
            self.pr.current_buffer_size = self.pr.current_buffer_size.wrapping_sub(save_size);
            self.pr.current_buffer_ptr = self.pr.current_buffer_ptr.wrapping_add(save_size);
        }

        if self.idat_size == 0 {
            if self.pr.buffer_size < 4 {
                return self.push_save_buffer();
            }
            self.crc_finish(0)?;
            self.mode &= !PNG_HAVE_CHUNK_HEADER;
            self.mode |= PNG_AFTER_IDAT;
            self.zowner = 0;
        }
        Ok(())
    }

    /// `PNG_INFLATE(png_ptr, flush)` = `png_zlib_inflate` over `input[in_pos..]` into the progressive output window
    /// (`row_buf[out_pos .. out_pos + avail_out]`).
    // C: pngrutil.c:png_zlib_inflate (as used by pngpread.c)
    fn png_inflate(&mut self, flush: i32) -> Result<i32> {
        let start = ROW_OFF + self.pr.out_pos;
        let end = start + self.pr.avail_out;
        // DEVIATION: the C writes through `row_buf` unconditionally; an application that did not call
        // png_start_read_image()/png_read_update_info() from its info callback has no row buffer (undefined behaviour
        // in C), here that is an error.
        if self.big_row_buf.len() < end {
            return Err(self.error(
                "progressive row buffer is not initialized (png_read_update_info not called)",
            ));
        }
        let mut row = std::mem::take(&mut self.big_row_buf);
        let (ret, used_out) = self.zlib_inflate(&mut row[start..end], flush);
        self.big_row_buf = row;
        self.pr.out_pos += used_out;
        self.pr.avail_out -= used_out;
        Ok(ret)
    }

    // C: pngpread.c:png_process_IDAT_data
    pub fn process_idat_data(&mut self, buffer: &[u8]) -> Result<()> {
        // The caller checks for a non-zero buffer length.
        if buffer.is_empty() {
            return Err(self.error("No IDAT data (internal error)"));
        }

        // This routine must process all the data it has been given before returning, calling the row callback as
        // required to handle the uncompressed results.
        self.zstream.input.clear();
        self.zstream.input.extend_from_slice(buffer);
        self.zstream.in_pos = 0;
        // (uInt) truncation of avail_in is not modelled: the input is processed in full.

        // Keep going until the decompressed data is all processed or the stream marked as finished.
        while self.zstream.input.len() > self.zstream.in_pos
            && self.flags & PNG_FLAG_ZSTREAM_ENDED == 0
        {
            // We have data for zlib, but we must check that zlib has someplace to put the results. It doesn't matter
            // if we don't expect any results -- it may be the input data is just the LZ end code.
            if self.pr.avail_out == 0 {
                self.pr.avail_out = png_rowbytes(self.pixel_depth as usize, self.iwidth as usize)
                    .wrapping_add(1) as u32 as usize;
                self.pr.out_pos = 0;
            }

            // Using Z_SYNC_FLUSH here means that an unterminated LZ stream (a stream with a missing end code) can
            // still be handled.
            let ret = self.png_inflate(rs_zlib::Z_SYNC_FLUSH)?;

            // Check for any failure before proceeding.
            if ret != rs_zlib::Z_OK && ret != rs_zlib::Z_STREAM_END {
                // Terminate the decompression.
                self.flags |= PNG_FLAG_ZSTREAM_ENDED;
                self.zowner = 0;

                // This may be a truncated stream (missing or damaged end code). Treat that as a warning.
                if self.row_number >= self.num_rows || self.pass > 6 {
                    self.warning("Truncated compressed data in IDAT");
                } else if ret == rs_zlib::Z_DATA_ERROR {
                    self.benign_error("IDAT: ADLER32 checksum mismatch")?;
                } else {
                    return Err(self.error("Decompression error in IDAT"));
                }

                // Skip the check on unprocessed input
                return Ok(());
            }

            // Did inflate output any data?
            if self.pr.out_pos != 0 {
                // Is this unexpected data after the last row? If it is, artificially terminate the LZ output here.
                if self.row_number >= self.num_rows || self.pass > 6 {
                    // Extra data.
                    self.warning("Extra compressed data in IDAT");
                    self.flags |= PNG_FLAG_ZSTREAM_ENDED;
                    self.zowner = 0;

                    // Do no more processing; skip the unprocessed input check below.
                    return Ok(());
                }

                // Do we have a complete row?
                if self.pr.avail_out == 0 {
                    self.push_process_row()?;
                }
            }

            // And check for the end of the stream.
            if ret == rs_zlib::Z_STREAM_END {
                self.flags |= PNG_FLAG_ZSTREAM_ENDED;
            }
        }

        // All the data should have been processed, if anything is left at this point we have bytes of IDAT data
        // after the zlib end code.
        if self.zstream.input.len() > self.zstream.in_pos {
            self.warning("Extra compression data in IDAT");
        }
        Ok(())
    }

    /// One `png_push_have_row(); png_read_push_finish_row();` step of `png_push_process_row`.
    fn push_row_step(&mut self, row: bool) -> Result<()> {
        self.push_have_row(row)?;
        self.read_push_finish_row(); // Updates png_ptr->pass
        Ok(())
    }

    // C: pngpread.c:png_push_process_row
    pub fn push_process_row(&mut self) -> Result<()> {
        // 1.5.6: row_info moved out of png_struct to a local here.
        let mut row_info = RowInfo {
            width: self.iwidth, // NOTE: width of current interlaced row
            color_type: self.color_type,
            bit_depth: self.bit_depth,
            channels: self.channels,
            pixel_depth: self.pixel_depth,
            rowbytes: 0,
        };
        row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_info.width as usize);

        // DEVIATION: defensive check, see png_inflate (row buffers are missing only when the application skipped
        // png_read_update_info, which is undefined behaviour in C).
        if self.big_row_buf.len() < ROW_OFF + row_info.rowbytes + 1
            || self.big_prev_row.len() < ROW_OFF + row_info.rowbytes + 1
        {
            return Err(self.error(
                "progressive row buffer is not initialized (png_read_update_info not called)",
            ));
        }

        let filter = self.big_row_buf[ROW_OFF];
        if filter > PNG_FILTER_VALUE_NONE {
            if filter < PNG_FILTER_VALUE_LAST {
                let mut row = std::mem::take(&mut self.big_row_buf);
                let prev = std::mem::take(&mut self.big_prev_row);
                read_filter_row(
                    self,
                    &row_info,
                    &mut row[ROW_OFF + 1..],
                    &prev[ROW_OFF + 1..],
                    filter,
                );
                self.big_row_buf = row;
                self.big_prev_row = prev;
            } else {
                return Err(self.error("bad adaptive filter value"));
            }
        }

        // libpng 1.5.6: the following line was copying png_ptr->rowbytes before 1.5.6, while the buffer really is
        // this big in current versions of libpng it may not be in the future, so this was changed just to copy the
        // interlaced row count:
        let n = row_info.rowbytes + 1;
        self.big_prev_row[ROW_OFF..ROW_OFF + n]
            .copy_from_slice(&self.big_row_buf[ROW_OFF..ROW_OFF + n]);

        if self.transformations != 0 {
            self.do_read_transformations(&mut row_info)?;
        }

        // The transformed pixel depth should match the depth now in row_info.
        if self.transformed_pixel_depth == 0 {
            self.transformed_pixel_depth = row_info.pixel_depth;
            if row_info.pixel_depth > self.maximum_pixel_depth {
                return Err(self.error("progressive row overflow"));
            }
        } else if self.transformed_pixel_depth != row_info.pixel_depth {
            return Err(self.error("internal progressive row size calculation error"));
        }

        // Expand interlaced rows to full size
        if self.interlaced != 0 && self.transformations & PNG_INTERLACE != 0 {
            if self.pass < 6 {
                let pass = self.pass as i32;
                let tr = self.transformations;
                do_read_interlace(
                    &mut row_info,
                    &mut self.big_row_buf[ROW_OFF + 1..],
                    pass,
                    tr,
                );
            }

            match self.pass {
                0 => {
                    let mut i = 0;
                    while i < 8 && self.pass == 0 {
                        self.push_row_step(true)?;
                        i += 1;
                    }

                    if self.pass == 2 {
                        // Pass 1 might be empty
                        let mut i = 0;
                        while i < 4 && self.pass == 2 {
                            self.push_row_step(false)?;
                            i += 1;
                        }
                    }

                    if self.pass == 4 && self.height <= 4 {
                        let mut i = 0;
                        while i < 2 && self.pass == 4 {
                            self.push_row_step(false)?;
                            i += 1;
                        }
                    }

                    if self.pass == 6 && self.height <= 4 {
                        self.push_row_step(false)?;
                    }
                }

                1 => {
                    let mut i = 0;
                    while i < 8 && self.pass == 1 {
                        self.push_row_step(true)?;
                        i += 1;
                    }

                    if self.pass == 2 {
                        // Skip top 4 generated rows
                        let mut i = 0;
                        while i < 4 && self.pass == 2 {
                            self.push_row_step(false)?;
                            i += 1;
                        }
                    }
                }

                2 => {
                    let mut i = 0;
                    while i < 4 && self.pass == 2 {
                        self.push_row_step(true)?;
                        i += 1;
                    }

                    let mut i = 0;
                    while i < 4 && self.pass == 2 {
                        self.push_row_step(false)?;
                        i += 1;
                    }

                    if self.pass == 4 {
                        // Pass 3 might be empty
                        let mut i = 0;
                        while i < 2 && self.pass == 4 {
                            self.push_row_step(false)?;
                            i += 1;
                        }
                    }
                }

                3 => {
                    let mut i = 0;
                    while i < 4 && self.pass == 3 {
                        self.push_row_step(true)?;
                        i += 1;
                    }

                    if self.pass == 4 {
                        // Skip top two generated rows
                        let mut i = 0;
                        while i < 2 && self.pass == 4 {
                            self.push_row_step(false)?;
                            i += 1;
                        }
                    }
                }

                4 => {
                    let mut i = 0;
                    while i < 2 && self.pass == 4 {
                        self.push_row_step(true)?;
                        i += 1;
                    }

                    let mut i = 0;
                    while i < 2 && self.pass == 4 {
                        self.push_row_step(false)?;
                        i += 1;
                    }

                    if self.pass == 6 {
                        // Pass 5 might be empty
                        self.push_row_step(false)?;
                    }
                }

                5 => {
                    let mut i = 0;
                    while i < 2 && self.pass == 5 {
                        self.push_row_step(true)?;
                        i += 1;
                    }

                    if self.pass == 6 {
                        // Skip top generated row
                        self.push_row_step(false)?;
                    }
                }

                _ => {
                    // default: and case 6:
                    self.push_row_step(true)?;

                    if self.pass == 6 {
                        self.push_row_step(false)?;
                    }
                }
            }
        } else {
            self.push_row_step(true)?;
        }
        Ok(())
    }

    // C: pngpread.c:png_read_push_finish_row
    pub fn read_push_finish_row(&mut self) {
        self.row_number = self.row_number.wrapping_add(1);
        if self.row_number < self.num_rows {
            return;
        }

        if self.interlaced != 0 {
            self.row_number = 0;
            let want = self.rowbytes.wrapping_add(1);
            if let Some(prev) = self.big_prev_row.get_mut(ROW_OFF..) {
                let n = want.min(prev.len());
                prev[..n].fill(0);
            }

            loop {
                self.pass = self.pass.wrapping_add(1);
                if (self.pass == 1 && self.width < 5)
                    || (self.pass == 3 && self.width < 3)
                    || (self.pass == 5 && self.width < 2)
                {
                    self.pass = self.pass.wrapping_add(1);
                }

                if self.pass > 7 {
                    self.pass -= 1;
                }

                if self.pass >= 7 {
                    break;
                }

                let p = self.pass as usize;
                self.iwidth = self
                    .width
                    .wrapping_add(PNG_PASS_INC[p] as u32)
                    .wrapping_sub(1)
                    .wrapping_sub(PNG_PASS_START[p] as u32)
                    / PNG_PASS_INC[p] as u32;

                if self.transformations & PNG_INTERLACE != 0 {
                    break;
                }

                self.num_rows = self
                    .height
                    .wrapping_add(PNG_PASS_YINC[p] as u32)
                    .wrapping_sub(1)
                    .wrapping_sub(PNG_PASS_YSTART[p] as u32)
                    / PNG_PASS_YINC[p] as u32;

                if !(self.iwidth == 0 || self.num_rows == 0) {
                    break;
                }
            }
        }
    }

    // C: pngpread.c:png_push_have_info
    pub fn push_have_info(&mut self, info: &mut Info) -> Result<()> {
        if let Some(mut f) = self.info_fn.take() {
            let gen = self.pr.cb_gen;
            let r = f(self, info);
            if self.pr.cb_gen == gen {
                self.info_fn = Some(f);
            }
            return r;
        }
        Ok(())
    }

    // C: pngpread.c:png_push_have_end
    pub fn push_have_end(&mut self, info: &mut Info) -> Result<()> {
        if let Some(mut f) = self.end_fn.take() {
            let gen = self.pr.cb_gen;
            let r = f(self, info);
            if self.pr.cb_gen == gen {
                self.end_fn = Some(f);
            }
            return r;
        }
        Ok(())
    }

    /// `png_push_have_row(png_ptr, row)`: `row` is `true` for `png_ptr->row_buf + 1` and `false` for NULL. The row
    /// callback gets a copy of the row buffer (the library state must stay intact for `png_progressive_combine_row`,
    /// which reads `row_buf`); modifications the callback makes are copied back afterwards.
    // C: pngpread.c:png_push_have_row
    pub fn push_have_row(&mut self, row: bool) -> Result<()> {
        if let Some(mut f) = self.row_fn.take() {
            let gen = self.pr.cb_gen;
            let row_number = self.row_number;
            let pass = self.pass as i32;
            let r = if row && self.big_row_buf.len() > ROW_OFF + 1 {
                let mut tmp = self.big_row_buf[ROW_OFF + 1..].to_vec();
                let saved_addr = self.pr.cb_row_addr;
                self.pr.cb_row_addr = tmp.as_ptr() as usize;
                let r = f(self, Some(&mut tmp), row_number, pass);
                self.pr.cb_row_addr = saved_addr;
                if self.big_row_buf.len() == tmp.len() + ROW_OFF + 1 {
                    self.big_row_buf[ROW_OFF + 1..].copy_from_slice(&tmp);
                }
                r
            } else {
                f(self, None, row_number, pass)
            };
            if self.pr.cb_gen == gen {
                self.row_fn = Some(f);
            }
            return r;
        }
        Ok(())
    }

    /// `new_row` is a flag in C (NULL: the callback was called for an empty row); here it is the slice the row
    /// callback was given. If the callback modified that slice in place the modification is visible to `combine_row`
    /// exactly as it is in C, where the slice *is* `row_buf + 1`.
    // C: pngpread.c:png_progressive_combine_row
    pub fn progressive_combine_row(
        &mut self,
        old_row: &mut [u8],
        new_row: Option<&[u8]>,
    ) -> Result<()> {
        // new_row is a flag here - if it is NULL then the app callback was called from an empty row (see the calls to
        // png_struct::row_fn below), otherwise it must be png_ptr->row_buf+1
        if let Some(nr) = new_row {
            if self.pr.cb_row_addr != 0
                && nr.as_ptr() as usize == self.pr.cb_row_addr
                && self.big_row_buf.len() == nr.len() + ROW_OFF + 1
            {
                self.big_row_buf[ROW_OFF + 1..].copy_from_slice(nr);
            }
            self.combine_row(old_row, 1 /*blocky display*/)?;
        }
        Ok(())
    }

    /// `png_set_progressive_read_fn`: switch the read struct to push mode and install the callbacks. `info_fn`
    /// runs once when everything in front of the image data has been read (set transforms and call
    /// [`Png::read_update_info`] there), `row_fn` for every row of every pass, `end_fn` after IEND.
    /// `progressive_ptr` is an opaque token (pass 0).
    // C: pngpread.c:png_set_progressive_read_fn
    pub fn set_progressive_read_fn(
        &mut self,
        progressive_ptr: usize,
        info_fn: Option<ProgInfoFn>,
        row_fn: Option<ProgRowFn>,
        end_fn: Option<ProgInfoFn>,
    ) {
        self.info_fn = info_fn;
        self.row_fn = row_fn;
        self.end_fn = end_fn;
        self.pr.cb_gen = self.pr.cb_gen.wrapping_add(1);

        self.set_read_fn(
            progressive_ptr,
            Some(Box::new(|png: &mut Png, buf: &mut [u8]| {
                png.push_fill_buffer(buf);
                Ok(())
            })),
        );
    }

    // C: pngpread.c:png_get_progressive_ptr
    pub fn get_progressive_ptr(&self) -> usize {
        self.io_ptr
    }
}
