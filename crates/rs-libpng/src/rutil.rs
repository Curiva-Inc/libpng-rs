//! pngrutil.c, chunk side: signature and chunk header reading, CRC handling, the zlib read helpers, every
//! `png_handle_*` chunk handler, `png_handle_unknown` and the chunk dispatch table. The row side of pngrutil.c
//! (`png_read_IDAT_data`, `png_read_filter_row*`, `png_read_start_row`, ...) lives in `rrow.rs`. Owner: worker "rutil".
// C: pngrutil.c

use crate::consts::*;
use crate::types::*;
use rs_zlib::{Inflater, Z_DATA_ERROR, Z_FINISH, Z_MEM_ERROR, Z_NO_FLUSH, Z_OK};
use rs_zlib::{Z_STREAM_END, Z_STREAM_ERROR, Z_SYNC_FLUSH};

mod handlers;
mod text;

#[cfg(test)]
mod tests;

/// `LZ77Min`: the minimum 'zlib' stream is the 2 byte header, 5 bytes of 'deflate' and the 4 byte checksum.
pub(crate) const LZ77_MIN: u32 = 2 + 5 + 4;

/// `ZLIB_IO_MAX` (`(uInt)-1`): the most zlib can be given at once.
const ZLIB_IO_MAX: usize = u32::MAX as usize;

/// Worker-owned extra `png_struct` state (`png.rd`). The chunk side keeps all of its state in the shared `Png`
/// fields (`read_buffer`, `unknown_chunk`, `zstream`, `chunks`, ...) exactly like the C, so nothing is needed here
/// yet; the struct exists so that other readers of chunk state have a stable home.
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
    (u32::from(buf[0]) << 24) + (u32::from(buf[1]) << 16) + (u32::from(buf[2]) << 8) + u32::from(buf[3])
}

/// `png_get_int_32`: big-endian two's complement; `0x80000000` maps to 0 like the C.
// C: pngrutil.c:png_get_int_32
pub fn get_int_32(buf: &[u8]) -> i32 {
    let mut uval = get_uint_32(buf);
    if uval & 0x8000_0000 == 0 {
        return uval as i32;
    }
    uval = (uval ^ 0xffff_ffff).wrapping_add(1);
    if uval & 0x8000_0000 == 0 {
        return (uval as i32).wrapping_neg();
    }
    0
}

/// `png_get_uint_16`
// C: pngrutil.c:png_get_uint_16
pub fn get_uint_16(buf: &[u8]) -> u16 {
    ((u32::from(buf[0]) << 8) + u32::from(buf[1])) as u16
}

/// `check_chunk_name`: every byte of `name` is an ASCII letter and byte 2 (the reserved bit) is upper case.
// C: pngrutil.c:check_chunk_name
fn check_chunk_name(name: u32) -> bool {
    // Remove bit 5 from all but the reserved byte; every 8-bit unit must then be in the range 65-90.
    let mut name = name & !0x2020_0020u32;
    let mut t = (name & !0x1f1f_1f1fu32) ^ 0x4040_4040u32;
    // Subtract 65 for each 8-bit quantity, this must not overflow and each byte must then be in the range 0-25.
    name = name.wrapping_sub(0x4141_4141u32);
    t |= name;
    // Subtract 26, handling the overflow which should set the top three bits of each byte.
    name = name.wrapping_sub(0x1919_191au32);
    t |= !name;
    t & 0xe0e0_e0e0u32 == 0
}

/// `png_sig_cmp` (the byte comparison part; see png.c). Returns 0 when the bytes match.
// C: png.c:png_sig_cmp
fn sig_cmp(sig: &[u8], start: usize, num_to_check: usize) -> i32 {
    const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    let mut num_to_check = num_to_check;
    if num_to_check > 8 {
        num_to_check = 8;
    } else if num_to_check < 1 {
        return -1;
    }
    if start > 7 {
        return -1;
    }
    if start + num_to_check > 8 {
        num_to_check = 8 - start;
    }
    for i in 0..num_to_check {
        let (a, b) = (sig[start + i], PNG_SIGNATURE[start + i]);
        if a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}

/// `PNG_FP_IS_POSITIVE(state)`
pub(crate) fn fp_is_positive(state: i32) -> bool {
    state & PNG_FP_NZ_MASK == PNG_FP_Z_MASK
}

/// The bytes of `b` before the first NUL (the C string stored there; the whole slice when there is none).
pub(crate) fn cstr(b: &[u8]) -> &[u8] {
    match b.iter().position(|&c| c == 0) {
        Some(n) => &b[..n],
        None => b,
    }
}

/// `PNG_CHUNK_ANCILLARY(c)`
pub(crate) fn chunk_ancillary(c: u32) -> bool {
    (c >> 29) & 1 != 0
}

impl Png {
    /// `png_get_uint_31`: like [`get_uint_32`] but "PNG unsigned integer out of range" if above 2^31-1.
    // C: pngrutil.c:png_get_uint_31
    pub fn get_uint_31(&mut self, buf: &[u8]) -> Result<u32> {
        let uval = get_uint_32(buf);
        if uval > PNG_UINT_31_MAX {
            return Err(self.error("PNG unsigned integer out of range"));
        }
        Ok(uval)
    }

    /// `png_read_sig`: read and check the 8 byte signature (the rest of it when `sig_bytes` were already consumed).
    // C: pngrutil.c:png_read_sig
    pub fn read_sig(&mut self, info: &mut Info) -> Result<()> {
        // Exit if the user application does not expect a signature.
        if self.sig_bytes >= 8 {
            return Ok(());
        }
        let num_checked = usize::from(self.sig_bytes);
        let num_to_check = 8 - num_checked;
        self.io_state = PNG_IO_READING | PNG_IO_SIGNATURE;
        // The signature must be serialized in a single I/O call.
        let mut sig = [0u8; 8];
        sig[..num_checked].copy_from_slice(&info.signature[..num_checked]);
        let r = self.read_data(&mut sig[num_checked..]);
        info.signature[num_checked..].copy_from_slice(&sig[num_checked..]);
        r?;
        self.sig_bytes = 8;
        if sig_cmp(&info.signature, num_checked, num_to_check) != 0 {
            if num_checked < 4 && sig_cmp(&info.signature, num_checked, num_to_check - 4) != 0 {
                return Err(self.error("Not a PNG file"));
            }
            return Err(self.error("PNG file corrupted by ASCII conversion"));
        }
        if num_checked < 3 {
            self.mode |= PNG_HAVE_PNG_SIGNATURE;
        }
        Ok(())
    }

    /// `png_read_chunk_header`: read length + name, reset and prime the CRC, set `chunk_name`.
    /// Returns `(length, chunk_name)`; the same `chunk_name` is in `self.chunk_name`.
    // C: pngrutil.c:png_read_chunk_header
    pub fn read_chunk_header(&mut self) -> Result<(u32, u32)> {
        self.io_state = PNG_IO_READING | PNG_IO_CHUNK_HDR;
        // Read the length and the chunk name.  chunk_name is immediately updated even if they are detectably wrong
        // so that png_chunk_error can be used.
        let mut buf = [0u8; 8];
        self.read_data(&mut buf)?;
        let length = self.get_uint_31(&buf)?;
        let chunk_name = get_uint_32(&buf[4..]);
        self.chunk_name = chunk_name;
        // Reset the crc and run it over the chunk name.
        self.reset_crc();
        self.calculate_crc(&buf[4..8]);
        // Sanity check the length (first by <= 0x80) and the chunk name.
        if buf[0] >= 0x80 {
            return Err(self.chunk_error("bad header (invalid length)"));
        }
        if !check_chunk_name(chunk_name) {
            return Err(self.chunk_error("bad header (invalid type)"));
        }
        self.io_state = PNG_IO_READING | PNG_IO_CHUNK_DATA;
        Ok((length, chunk_name))
    }

    /// `png_crc_read`: read `buf.len()` bytes through the read callback and CRC them.
    // C: pngrutil.c:png_crc_read
    pub fn crc_read(&mut self, buf: &mut [u8]) -> Result<()> {
        self.read_data(buf)?;
        self.calculate_crc(buf);
        Ok(())
    }

    /// `png_crc_error`: compare the stored CRC with the calculated one; `true` = mismatch.
    // C: pngrutil.c:png_crc_error
    fn crc_error(&mut self, handle_as_ancillary: bool) -> Result<bool> {
        let mut need_crc = true;
        if handle_as_ancillary || chunk_ancillary(self.chunk_name) {
            if self.flags & PNG_FLAG_CRC_ANCILLARY_MASK == (PNG_FLAG_CRC_ANCILLARY_USE | PNG_FLAG_CRC_ANCILLARY_NOWARN)
            {
                need_crc = false;
            }
        } else if self.flags & PNG_FLAG_CRC_CRITICAL_IGNORE != 0 {
            need_crc = false;
        }
        self.io_state = PNG_IO_READING | PNG_IO_CHUNK_CRC;
        // The chunk CRC must be serialized in a single I/O call.
        let mut crc_bytes = [0u8; 4];
        self.read_data(&mut crc_bytes)?;
        if need_crc {
            let crc = get_uint_32(&crc_bytes);
            return Ok(crc != self.crc);
        }
        Ok(false)
    }

    /// `png_crc_finish_critical`: skip `skip` bytes, read the CRC. `Ok(true)` = CRC error that was only a warning.
    // C: pngrutil.c:png_crc_finish_critical
    pub fn crc_finish_critical(&mut self, skip: u32, handle_as_ancillary: bool) -> Result<bool> {
        let mut skip = skip;
        let mut handle_as_ancillary = handle_as_ancillary;
        // The size of the local buffer for inflate is a good guess as to a reasonable size to use for buffering
        // reads from the application.
        while skip > 0 {
            let mut tmpbuf = [0u8; PNG_INFLATE_BUF_SIZE];
            let mut len = tmpbuf.len() as u32;
            if len > skip {
                len = skip;
            }
            skip -= len;
            self.crc_read(&mut tmpbuf[..len as usize])?;
        }
        // If 'handle_as_ancillary' has been requested and this is a critical chunk but
        // PNG_FLAG_CRC_CRITICAL_IGNORE was set then png_read_crc did not, in fact, calculate the CRC so the
        // ANCILLARY settings should not be used instead.
        if handle_as_ancillary && self.flags & PNG_FLAG_CRC_CRITICAL_IGNORE != 0 {
            handle_as_ancillary = false;
        }
        if self.crc_error(handle_as_ancillary)? {
            let warn = if handle_as_ancillary || chunk_ancillary(self.chunk_name) {
                self.flags & PNG_FLAG_CRC_ANCILLARY_NOWARN == 0
            } else {
                self.flags & PNG_FLAG_CRC_CRITICAL_USE != 0
            };
            if warn {
                self.chunk_warning("CRC error");
            } else {
                return Err(self.chunk_error("CRC error"));
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// `png_crc_finish`: skip `skip` bytes, read and check the CRC. `Ok(true)` = CRC error that was only a warning.
    // C: pngrutil.c:png_crc_finish
    pub fn crc_finish(&mut self, skip: u32) -> Result<bool> {
        self.crc_finish_critical(skip, false)
    }

    /// Read `len` chunk bytes (through the CRC) into the start of `read_buffer`, which must be large enough.
    pub(crate) fn crc_read_buffer(&mut self, len: usize) -> Result<()> {
        let mut buf = self.read_buffer.take().unwrap_or_default();
        let r = match buf.get_mut(..len) {
            Some(slice) => self.crc_read(slice),
            None => Err(self.error("internal error: read buffer too small")),
        };
        self.read_buffer = Some(buf);
        r
    }

    /// `png_malloc_base` modelled on `alloc_limit`: a zeroed buffer of `size` bytes or `None`.
    // C: pngmem.c:png_malloc_base
    pub(crate) fn malloc_zeroed(&self, size: usize) -> Option<Vec<u8>> {
        if size > self.alloc_limit {
            return None;
        }
        let mut v: Vec<u8> = Vec::new();
        v.try_reserve_exact(size).ok()?;
        v.resize(size, 0);
        Some(v)
    }

    /// `png_malloc_warn` modelled on `alloc_limit`.
    // C: pngmem.c:png_malloc_warn
    pub(crate) fn malloc_warn_zeroed(&mut self, size: usize) -> Option<Vec<u8>> {
        let r = self.malloc_zeroed(size);
        if r.is_none() {
            self.warning("Out of memory");
        }
        r
    }

    /// `png_chunk_max`
    pub(crate) fn chunk_max(&self) -> usize {
        self.user_chunk_malloc_max
    }

    /// `png_read_buffer`: make `self.read_buffer` at least `new_size` bytes; `false` = the C NULL return.
    // C: pngrutil.c:png_read_buffer
    pub fn read_buffer(&mut self, new_size: usize) -> bool {
        if new_size > self.chunk_max() {
            return false;
        }
        if self.read_buffer.is_some() && new_size > self.read_buffer_size {
            self.read_buffer = None;
            self.read_buffer_size = 0;
        }
        if self.read_buffer.is_none() {
            if let Some(buf) = self.malloc_zeroed(new_size) {
                self.read_buffer = Some(buf);
                self.read_buffer_size = new_size;
            }
        }
        self.read_buffer.is_some()
    }

    /// `png_inflate_detach_buffers`
    // C: pngrutil.c:png_inflate_detach_buffers
    pub fn inflate_detach_buffers(&mut self) {
        self.zstream.input = Vec::new();
        self.zstream.in_pos = 0;
    }

    /// `inflateReset(&png_ptr->zstream)`: also refreshes `zstream.msg` (zlib clears it).
    pub(crate) fn inflate_reset(&mut self) -> i32 {
        match self.zstream.inf.as_mut() {
            Some(i) => {
                let r = i.reset();
                self.zstream.msg = i.msg();
                self.zstream.total_in = i.total_in();
                self.zstream.total_out = i.total_out();
                r
            }
            None => Z_STREAM_ERROR,
        }
    }

    /// `png_inflate_claim`: claim the zstream for `owner`; returns the zlib code (`Z_OK` on success).
    // C: pngrutil.c:png_inflate_claim
    pub fn inflate_claim(&mut self, owner: u32) -> i32 {
        if self.zowner != 0 {
            // "<chunk> using zstream": an internal error, but very useful for debugging. PNG_RELEASE_BUILD is true
            // for a stable release so this is a warning, not an error.
            let mut msg = self.zowner.to_be_bytes().to_vec();
            msg.extend_from_slice(b" using zstream");
            self.chunk_warning(msg);
            self.zowner = 0;
        }
        let mut window_bits = 0;
        // PNG_SET_OPTION_SUPPORTED && PNG_MAXIMUM_INFLATE_WINDOW
        if (self.options >> PNG_MAXIMUM_INFLATE_WINDOW) & 3 == PNG_OPTION_ON as u32 {
            window_bits = 15;
            self.zstream_start = 0; // fixed window size
        } else {
            self.zstream_start = 1;
        }
        self.zstream.start = self.zstream_start != 0;
        self.inflate_detach_buffers();
        #[allow(unused_mut)]
        let mut ret;
        if self.flags & PNG_FLAG_ZSTREAM_INITIALIZED != 0 {
            ret = match self.zstream.inf.as_mut() {
                Some(i) => {
                    let r = i.reset2(window_bits);
                    self.zstream.msg = i.msg();
                    r
                }
                None => Z_STREAM_ERROR,
            };
        } else {
            ret = match Inflater::new(window_bits) {
                Ok(i) => {
                    self.zstream.inf = Some(i);
                    self.zstream.msg = None;
                    Z_OK
                }
                Err(e) => e,
            };
            if ret == Z_OK {
                self.flags |= PNG_FLAG_ZSTREAM_INITIALIZED;
            }
        }
        #[cfg(feature = "full-config")]
        {
            // PNG_DISABLE_ADLER32_CHECK_SUPPORTED: turn off validation of the ADLER32 checksum in IDAT chunks.
            if (self.options >> PNG_IGNORE_ADLER32) & 3 == PNG_OPTION_ON as u32 {
                ret = match self.zstream.inf.as_mut() {
                    Some(i) => i.validate(0),
                    None => Z_STREAM_ERROR,
                };
            }
        }
        if ret == Z_OK {
            self.zowner = owner;
        } else {
            self.zstream_error(ret);
        }
        ret
    }

    /// `png_zlib_inflate` (`PNG_INFLATE`): inflate from `zstream.input[in_pos..]` into `out`;
    /// returns `(zlib code, bytes written to out)` and advances `zstream.in_pos`.
    // C: pngrutil.c:png_zlib_inflate
    pub fn zlib_inflate(&mut self, out: &mut [u8], flush: i32) -> (i32, usize) {
        let in_pos = self.zstream.in_pos.min(self.zstream.input.len());
        let avail_in = self.zstream.input.len() - in_pos;
        if self.zstream_start != 0 && avail_in > 0 {
            if (self.zstream.input[in_pos] >> 4) > 7 {
                self.zstream.msg = Some("invalid window size (libpng)".to_string());
                return (Z_DATA_ERROR, 0);
            }
            self.zstream_start = 0;
            self.zstream.start = false;
        }
        let Some(inf) = self.zstream.inf.as_mut() else {
            return (Z_STREAM_ERROR, 0);
        };
        let (ret, used_in, used_out) = inf.inflate(&self.zstream.input[in_pos..], out, flush);
        self.zstream.in_pos = in_pos + used_in;
        if let Some(m) = inf.msg() {
            self.zstream.msg = Some(m);
        }
        self.zstream.total_in = inf.total_in();
        self.zstream.total_out = inf.total_out();
        (ret, used_out)
    }

    /// `png_inflate`: zlib error codes including `Z_OK` and `Z_STREAM_END` are returned. `input_size` and
    /// `output_size` are updated to the amounts consumed / written. `output == None` discards the output (the C
    /// passes NULL to just count it).
    // C: pngrutil.c:png_inflate
    pub(crate) fn inflate_buffer(
        &mut self,
        owner: u32,
        finish: bool,
        input: &[u8],
        input_size: &mut u32,
        mut output: Option<&mut [u8]>,
        output_size: &mut usize,
    ) -> i32 {
        if self.zowner != owner {
            // This is a bad internal error.
            self.zstream.msg = Some("zstream unclaimed".to_string());
            return Z_STREAM_ERROR;
        }
        let mut avail_out: usize = *output_size;
        let mut avail_in: usize = *input_size as usize;
        // next_in = input; avail_in is set below from 'size'. The window handed to zlib is always everything that
        // is left (ZLIB_IO_MAX is the largest uInt and a chunk is at most 2^31-1 bytes).
        self.zstream.input = input[..avail_in.min(input.len())].to_vec();
        self.zstream.in_pos = 0;
        let mut z_avail_in: usize = 0; // z_stream.avail_in
        let mut z_avail_out: usize = 0;
        let mut out_pos: usize = 0;
        let mut local_buffer = [0u8; PNG_INFLATE_BUF_SIZE];
        let mut ret;
        loop {
            // zlib INPUT BUFFER
            avail_in += z_avail_in; // not consumed last time
            let mut avail = ZLIB_IO_MAX;
            if avail_in < avail {
                avail = avail_in;
            }
            avail_in -= avail;
            // (zlib is handed all of `avail` bytes: they are exactly the unconsumed part of `zstream.input`.)
            debug_assert_eq!(avail, self.zstream.input.len() - self.zstream.in_pos);
            // zlib OUTPUT BUFFER
            avail_out += z_avail_out; // not written last time
            avail = ZLIB_IO_MAX;
            if output.is_none() {
                // Reset the output buffer each time round if output is NULL and make available the full buffer.
                out_pos = 0;
                if local_buffer.len() < avail {
                    avail = local_buffer.len();
                }
            }
            if avail_out < avail {
                avail = avail_out;
            }
            z_avail_out = avail;
            avail_out -= avail;
            // zlib inflate call: avail_out may be 0 here, tell zlib if the end of the output buffer was reached.
            let flush = if avail_out > 0 {
                Z_NO_FLUSH
            } else if finish {
                Z_FINISH
            } else {
                Z_SYNC_FLUSH
            };
            let (r, used_out) = match output.as_deref_mut() {
                Some(out) => {
                    let end = (out_pos + z_avail_out).min(out.len());
                    self.zlib_inflate(&mut out[out_pos.min(end)..end], flush)
                }
                None => self.zlib_inflate(&mut local_buffer[..z_avail_out], flush),
            };
            ret = r;
            out_pos += used_out;
            z_avail_out -= used_out;
            z_avail_in = self.zstream.input.len().saturating_sub(self.zstream.in_pos);
            if ret != Z_OK {
                break;
            }
        }
        // Claw back the 'size' and 'remaining_space' byte counts.
        avail_in += z_avail_in;
        avail_out += z_avail_out;
        // Update the input and output sizes; the updated values are the amount consumed or written.
        if avail_out > 0 {
            *output_size -= avail_out;
        }
        if avail_in > 0 {
            *input_size -= avail_in as u32;
        }
        // Ensure zstream.msg is set (even in the success case!)
        self.zstream_error(ret);
        ret
    }

    /// `png_decompress_chunk`: decompress the trailing data of the chunk held in `read_buffer`
    /// (`prefix_size` bytes of prefix are kept as is). On `Z_STREAM_END` `read_buffer` holds prefix + uncompressed
    /// data (+ a NUL if `terminate`) and `newlength` the uncompressed size. `newlength` must be initialised to the
    /// maximum.
    // C: pngrutil.c:png_decompress_chunk
    pub(crate) fn decompress_chunk(
        &mut self,
        chunklength: u32,
        prefix_size: u32,
        newlength: &mut usize,
        terminate: bool,
    ) -> Result<i32> {
        let mut limit = self.chunk_max();
        let term = usize::from(terminate);
        let prefix = prefix_size as usize;
        if limit >= prefix + term {
            limit -= prefix + term;
            if limit < *newlength {
                *newlength = limit;
            }
            // Now try to claim the stream.
            let mut ret = self.inflate_claim(self.chunk_name);
            if ret == Z_OK {
                let mut lzsize = chunklength - prefix_size;
                let name = self.chunk_name;
                let rb = self.read_buffer.take().unwrap_or_default();
                let input: &[u8] = rb.get(prefix..).unwrap_or(&[]);
                ret = self.inflate_buffer(name, true, input, &mut lzsize, None, newlength);
                if ret == Z_STREAM_END {
                    // Use inflateReset here, not inflateReset2: this preserves the previously decided window size.
                    if self.inflate_reset() == Z_OK {
                        let new_size = *newlength;
                        let buffer_size = prefix + new_size + term;
                        if let Some(mut text) = self.malloc_zeroed(buffer_size) {
                            ret = self.inflate_buffer(
                                name,
                                true,
                                input,
                                &mut lzsize,
                                Some(&mut text[prefix..prefix + new_size]),
                                newlength,
                            );
                            let mut rb = rb;
                            if ret == Z_STREAM_END {
                                if new_size == *newlength {
                                    if terminate {
                                        text[prefix + *newlength] = 0;
                                    }
                                    if prefix > 0 {
                                        text[..prefix].copy_from_slice(&rb[..prefix]);
                                    }
                                    rb = text;
                                    self.read_buffer_size = buffer_size;
                                } else {
                                    // The size changed on the second read, there can be no guarantee that anything
                                    // is correct at this point.
                                    ret = PNG_UNEXPECTED_ZLIB_RETURN;
                                }
                            } else if ret == Z_OK {
                                ret = PNG_UNEXPECTED_ZLIB_RETURN; // for safety
                            }
                            self.read_buffer = Some(rb);
                            // This really is very benign, but it's still an error because the extra space may
                            // otherwise be used as a Trojan Horse.
                            if ret == Z_STREAM_END && chunklength - prefix_size != lzsize {
                                self.chunk_benign_error("extra compressed data")?;
                            }
                        } else {
                            // Out of memory allocating the buffer
                            ret = Z_MEM_ERROR;
                            self.zstream_error(Z_MEM_ERROR);
                            self.read_buffer = Some(rb);
                        }
                    } else {
                        // inflateReset failed, store the error message
                        self.zstream_error(ret);
                        ret = PNG_UNEXPECTED_ZLIB_RETURN;
                        self.read_buffer = Some(rb);
                    }
                } else {
                    if ret == Z_OK {
                        ret = PNG_UNEXPECTED_ZLIB_RETURN;
                    }
                    self.read_buffer = Some(rb);
                }
                // Release the claimed stream.
                self.inflate_detach_buffers();
                self.zowner = 0;
            } else if ret == Z_STREAM_END {
                // the claim failed: impossible!
                ret = PNG_UNEXPECTED_ZLIB_RETURN;
            }
            Ok(ret)
        } else {
            // Application/configuration limits exceeded
            self.zstream_error(Z_MEM_ERROR);
            Ok(Z_MEM_ERROR)
        }
    }

    /// `png_inflate_read`: perform a partial read and decompress, producing `out.len() - *out_size` bytes and
    /// reading from the current chunk as required (`read_buffer` is the local scratch buffer, refilled with up to
    /// `read_size` CRC-ed chunk bytes whenever the zstream input runs dry).
    // C: pngrutil.c:png_inflate_read
    pub(crate) fn inflate_read(
        &mut self,
        read_buffer: &mut [u8],
        read_size: usize,
        chunk_bytes: &mut u32,
        out: &mut [u8],
        out_size: &mut usize,
        finish: bool,
    ) -> Result<i32> {
        if self.zowner != self.chunk_name {
            self.zstream.msg = Some("zstream unclaimed".to_string());
            return Ok(Z_STREAM_ERROR);
        }
        let mut read_size = read_size;
        // next_in and avail_in must have been initialized by the caller.
        let mut z_avail_out: usize = 0; // set in the loop
        let mut out_pos: usize = 0;
        let mut ret;
        loop {
            if self.zstream.input.len().saturating_sub(self.zstream.in_pos) == 0 {
                if read_size > *chunk_bytes as usize {
                    read_size = *chunk_bytes as usize;
                }
                *chunk_bytes -= read_size as u32;
                if read_size > 0 {
                    self.crc_read(&mut read_buffer[..read_size])?;
                }
                self.zstream.input = read_buffer[..read_size].to_vec();
                self.zstream.in_pos = 0;
            }
            if z_avail_out == 0 {
                let mut avail = ZLIB_IO_MAX;
                if avail > *out_size {
                    avail = *out_size;
                }
                *out_size -= avail;
                z_avail_out = avail;
            }
            // Use Z_SYNC_FLUSH when there is no more chunk data to ensure that all the available output is
            // produced; this allows reading of truncated streams.
            let flush = if *chunk_bytes > 0 {
                Z_NO_FLUSH
            } else if finish {
                Z_FINISH
            } else {
                Z_SYNC_FLUSH
            };
            let end = (out_pos + z_avail_out).min(out.len());
            let (r, used) = self.zlib_inflate(&mut out[out_pos.min(end)..end], flush);
            ret = r;
            out_pos += used;
            z_avail_out -= used;
            if !(ret == Z_OK && (*out_size > 0 || z_avail_out > 0)) {
                break;
            }
        }
        *out_size += z_avail_out;
        // Ensure the error message pointer is always set:
        self.zstream_error(ret);
        Ok(ret)
    }

    /// `png_handle_chunk`: dispatch the current chunk (`self.chunk_name`, `length` bytes of data still unread) to
    /// its handler, applying the position / duplicate / length rules of the `read_chunks` table. Used by
    /// `png_read_info`, `png_read_end` and the progressive reader.
    // C: pngrutil.c:png_handle_chunk
    pub fn handle_chunk(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let chunk_name = self.chunk_name;
        let chunk_index = chunk_index_from_name(chunk_name);
        let mut handled = HandleResult::Error;
        let mut errmsg: Option<&'static str> = None;

        // Is this a known chunk?  If not there are no checks performed here; png_handle_unknown does the correct
        // checks.  The chunks_seen fields in png_struct are still set.
        let entry = if chunk_index == PNG_INDEX_UNKNOWN { None } else { Some(&READ_CHUNKS[chunk_index as usize]) };
        match entry {
            Some(e) if e.handler.is_some() => {
                // First check the position.  The first check is historical; the stream must start with IHDR and
                // anything else causes libpng to give up immediately.
                if chunk_index != PNG_INDEX_IHDR && self.mode & PNG_HAVE_IHDR == 0 {
                    return Err(self.chunk_error("missing IHDR"));
                } else if (self.mode & e.pos_before != 0) || (self.mode & e.pos_after != e.pos_after) {
                    // Before all the pos_before chunks, after all the pos_after chunks.
                    errmsg = Some("out of place");
                } else if !e.multiple && self.file_has_chunk(chunk_index) {
                    // Now check for duplicates: duplicated critical chunks also produce a full error.
                    errmsg = Some("duplicate");
                } else if length < e.min_length {
                    errmsg = Some("too short");
                } else {
                    // NOTE: apart from IHDR the critical chunks (PLTE, IDAT and IEND) are set up not to do any
                    // length checks. The chunk_max check ensures that the variable length chunks are always
                    // checked at this point for being within the system allocation limits.
                    let mut meets_limit = false;
                    match e.max_length {
                        LIMIT => {
                            // png_read_chunk_header has already png_error'ed chunks with a length exceeding the
                            // 31-bit PNG limit, so just check the memory limit:
                            if length as usize <= self.chunk_max() {
                                meets_limit = true;
                            } else {
                                errmsg = Some("length exceeds libpng limit");
                            }
                        }
                        NO_CHECK => meets_limit = true,
                        max_length => {
                            if length <= max_length {
                                meets_limit = true;
                            } else {
                                errmsg = Some("too long");
                            }
                        }
                    }
                    if meets_limit {
                        if let Some(h) = e.handler {
                            handled = h(self, info, length)?;
                        }
                    }
                }
            }
            _ => {
                handled = self.handle_unknown(info, length, PNG_HANDLE_CHUNK_AS_DEFAULT)?;
            }
        }

        // If there was an error or the chunk was simply skipped it is not counted as 'seen'.
        if let Some(errmsg) = errmsg {
            if !chunk_ancillary(chunk_name) {
                // stop immediately
                return Err(self.chunk_error(errmsg));
            }
            // ancillary chunk: the chunk data is skipped
            self.crc_finish(length)?;
            self.chunk_benign_error(errmsg)?;
        } else if handled >= HandleResult::Saved && chunk_index != PNG_INDEX_UNKNOWN {
            self.file_add_chunk(chunk_index);
        }
        Ok(handled)
    }
}

/// `NoCheck`: do not check the maximum length; `Limit`: limit to `png_chunk_max` bytes; `LKMin`: minimum length of
/// keyword + LZ77.
const NO_CHECK: u32 = 0x801;
const LIMIT: u32 = 0x802;
const LK_MIN: u32 = 3 + LZ77_MIN;

const H_IHDR: u32 = PNG_HAVE_IHDR;
const H_PLTE: u32 = PNG_HAVE_PLTE;
const H_IDAT: u32 = PNG_HAVE_IDAT;
/// For the two chunks, tRNS and bKGD which can occur in PNGs without a PLTE but must occur after the PLTE.
const H_COL: u32 = PNG_HAVE_PLTE | PNG_HAVE_IDAT;
const A_IDAT: u32 = PNG_AFTER_IDAT;

type Handler = fn(&mut Png, &mut Info, u32) -> Result<HandleResult>;

/// One row of the `read_chunks[]` table.
struct ChunkRule {
    /// A chunk-specific 'handler', None if the chunk is not supported (handled as unknown).
    handler: Option<Handler>,
    /// Length min, max in bytes
    max_length: u32,
    min_length: u32,
    /// PNG_HAVE_ values chunk must precede
    pos_before: u32,
    /// PNG_HAVE_ values chunk must follow
    pos_after: u32,
    /// Multiple occurrences permitted
    multiple: bool,
}

const fn rule(handler: Option<Handler>, max_length: u32, min_length: u32, before: u32, after: u32, multiple: u32) -> ChunkRule {
    ChunkRule { handler, max_length, min_length, pos_before: before, pos_after: after, multiple: multiple != 0 }
}

/// `read_chunks[PNG_INDEX_unknown]`
// C: pngrutil.c:read_chunks
static READ_CHUNKS: [ChunkRule; 28] = [
    rule(Some(Png::handle_ihdr), 13, 13, H_IHDR, 0, 0),             // IHDR
    rule(Some(Png::handle_plte), NO_CHECK, 0, 0, H_IHDR, 1),        // PLTE
    rule(None, NO_CHECK, 0, A_IDAT, H_IHDR, 1),                     // IDAT (handled by the reader itself)
    rule(Some(Png::handle_iend), NO_CHECK, 0, 0, A_IDAT, 0),        // IEND
    rule(None, 8, 8, H_IDAT, H_IHDR, 0),                            // acTL
    rule(Some(Png::handle_bkgd), 6, 1, H_IDAT, H_IHDR, 0),          // bKGD
    rule(Some(Png::handle_chrm), 32, 32, H_COL, H_IHDR, 0),         // cHRM
    rule(Some(Png::handle_cicp), 4, 4, H_COL, H_IHDR, 0),           // cICP
    rule(Some(Png::handle_clli), 8, 8, H_COL, H_IHDR, 0),           // cLLI
    rule(Some(Png::handle_exif), LIMIT, 4, 0, H_IHDR, 0),           // eXIf
    rule(None, 25, 26, 0, H_IHDR, 1),                               // fcTL
    rule(None, LIMIT, 4, H_IDAT, H_IHDR, 1),                        // fdAT
    rule(Some(Png::handle_gama), 4, 4, H_COL, H_IHDR, 0),           // gAMA
    rule(Some(Png::handle_hist), 1024, 0, H_IDAT, H_PLTE, 0),       // hIST
    rule(Some(Png::handle_iccp), NO_CHECK, LK_MIN, H_COL, H_IHDR, 0), // iCCP
    rule(Some(Png::handle_itxt), NO_CHECK, 6, 0, H_IHDR, 1),        // iTXt
    rule(Some(Png::handle_mdcv), 24, 24, H_COL, H_IHDR, 0),         // mDCV
    rule(Some(Png::handle_offs), 9, 9, H_IDAT, H_IHDR, 0),          // oFFs
    rule(Some(Png::handle_pcal), NO_CHECK, 14, H_IDAT, H_IHDR, 0),  // pCAL
    rule(Some(Png::handle_phys), 9, 9, H_IDAT, H_IHDR, 0),          // pHYs
    rule(Some(Png::handle_sbit), 4, 1, H_COL, H_IHDR, 0),           // sBIT
    rule(Some(Png::handle_scal), LIMIT, 4, H_IDAT, H_IHDR, 0),      // sCAL
    rule(Some(Png::handle_splt), NO_CHECK, 3, H_IDAT, H_IHDR, 1),   // sPLT
    rule(Some(Png::handle_srgb), 1, 1, H_COL, H_IHDR, 0),           // sRGB
    rule(Some(Png::handle_text), NO_CHECK, 2, 0, H_IHDR, 1),        // tEXt
    rule(Some(Png::handle_time), 7, 7, 0, H_IHDR, 0),               // tIME
    rule(Some(Png::handle_trns), 256, 0, H_IDAT, H_IHDR, 0),        // tRNS
    rule(Some(Png::handle_ztxt), LIMIT, LK_MIN, 0, H_IHDR, 1),      // zTXt
];

/// `png_chunk_index_from_name`: `PNG_INDEX_<name>` for a known chunk, `PNG_INDEX_UNKNOWN` otherwise.
// C: pngrutil.c:png_chunk_index_from_name
fn chunk_index_from_name(chunk_name: u32) -> u32 {
    match chunk_name {
        CHUNK_IHDR => PNG_INDEX_IHDR,
        CHUNK_PLTE => PNG_INDEX_PLTE,
        CHUNK_IDAT => PNG_INDEX_IDAT,
        CHUNK_IEND => PNG_INDEX_IEND,
        CHUNK_acTL => PNG_INDEX_ACTL,
        CHUNK_bKGD => PNG_INDEX_BKGD,
        CHUNK_cHRM => PNG_INDEX_CHRM,
        CHUNK_cICP => PNG_INDEX_CICP,
        CHUNK_cLLI => PNG_INDEX_CLLI,
        CHUNK_eXIf => PNG_INDEX_EXIF,
        CHUNK_fcTL => PNG_INDEX_FCTL,
        CHUNK_fdAT => PNG_INDEX_FDAT,
        CHUNK_gAMA => PNG_INDEX_GAMA,
        CHUNK_hIST => PNG_INDEX_HIST,
        CHUNK_iCCP => PNG_INDEX_ICCP,
        CHUNK_iTXt => PNG_INDEX_ITXT,
        CHUNK_mDCV => PNG_INDEX_MDCV,
        CHUNK_oFFs => PNG_INDEX_OFFS,
        CHUNK_pCAL => PNG_INDEX_PCAL,
        CHUNK_pHYs => PNG_INDEX_PHYS,
        CHUNK_sBIT => PNG_INDEX_SBIT,
        CHUNK_sCAL => PNG_INDEX_SCAL,
        CHUNK_sPLT => PNG_INDEX_SPLT,
        CHUNK_sRGB => PNG_INDEX_SRGB,
        CHUNK_tEXt => PNG_INDEX_TEXT,
        CHUNK_tIME => PNG_INDEX_TIME,
        CHUNK_tRNS => PNG_INDEX_TRNS,
        CHUNK_zTXt => PNG_INDEX_ZTXT,
        _ => PNG_INDEX_UNKNOWN,
    }
}

