//! pngrutil.c row side: IDAT reading (`png_read_IDAT_data`), `png_read_filter_row` (scalar), `png_read_start_row`,
//! `png_read_finish_row`, `png_combine_row`, `png_do_read_interlace`, `png_read_finish_IDAT`. Owner: worker "read".
use crate::consts::*;
use crate::types::*;
use rs_zlib::{Z_NO_FLUSH, Z_OK, Z_STREAM_END};

/// `ZLIB_IO_MAX` (`(uInt)-1`)
const ZLIB_IO_MAX: usize = u32::MAX as usize;

/// `png_struct.read_filter[]` entry: `(row_info, row, prev_row)`; `row`/`prev_row` start at the first data byte
/// (the byte after the filter byte).
pub type ReadFilterFn = fn(&RowInfo, &mut [u8], &[u8]);

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct RrowState {
    /// `png_struct.read_filter[PNG_FILTER_VALUE_SUB-1 ..= PNG_FILTER_VALUE_PAETH-1]`; `None` = NULL (not yet
    /// initialised). The simd worker may overwrite entries after [`init_filter_functions`] has run the scalar init
    /// (the C `PNG_FILTER_OPTIMIZATIONS` hook).
    pub read_filter: [Option<ReadFilterFn>; 4],
}

/// The pass mask of `png_combine_row` for pixel depths below 8 (`PNG_USE_COMPILE_TIME_MASKS`): little-endian byte
/// masks, the first pixel in the lowest bits; `png_order` selects the PNG (big-endian byte, no PACKSWAP) bit order.
/// `depth` is 1, 2 or 4 (every other depth uses the 4-bit table, like `DEPTH_INDEX`).
// C: pngrutil.c:png_combine_row (S_MASK / B_MASK macros)
fn pass_mask(pass: u32, depth: u32, display: bool, png_order: bool) -> u32 {
    let depth = if depth == 1 || depth == 2 { depth } else { 4 };
    let copy = |x: u32| -> bool {
        let (hi, lo) = if display {
            (0xff0f_ff33u32, 0xff55_ff00u32)
        } else {
            (0x8008_8822u32, 0xaa55_ff00u32)
        };
        let v = if pass < 4 {
            hi >> ((3 - pass) * 8 + (7 - x))
        } else {
            lo >> ((7 - pass) * 8 + (7 - x))
        };
        v & 1 != 0
    };
    let mut sum = 0u32;
    for x in 0..8u32 {
        if copy(x) {
            let sh = (x * depth) ^ (if png_order { 8 - depth } else { 0 });
            sum = sum.wrapping_add(((1u32 << depth) - 1) << sh);
        }
    }
    sum.wrapping_mul(match depth {
        1 => 0x0101_0101,
        2 => 0x0001_0001,
        _ => 1,
    })
}

/// The body of `png_combine_row` with the `png_error` conditions returned as `Err(message)`.
#[allow(clippy::too_many_arguments)]
// C: pngrutil.c:png_combine_row
fn combine_row_inner(
    sp: &[u8],
    dp: &mut [u8],
    pixel_depth: u32,
    row_width: u32,
    pass: u32,
    interlaced: bool,
    transformations: u32,
    info_rowbytes: usize,
    display: i32,
) -> std::result::Result<(), &'static str> {
    if pixel_depth == 0 {
        return Err("internal row logic error");
    }
    if info_rowbytes != 0 && info_rowbytes != png_rowbytes(pixel_depth as usize, row_width as usize)
    {
        return Err("internal row size calculation error");
    }
    if row_width == 0 {
        return Err("internal row width error");
    }
    let rowbytes_full = png_rowbytes(pixel_depth as usize, row_width as usize);
    // DEVIATION (UB in C): a destination row shorter than the row is an application bug; fail instead of overflowing.
    if dp.len() < rowbytes_full {
        return Err("internal row size calculation error");
    }
    let sget = |i: usize| sp.get(i).copied().unwrap_or(0);

    let mut end_mask = pixel_depth.wrapping_mul(row_width) & 7;
    let mut end_byte = 0u8;
    let has_end = end_mask != 0;
    let end_idx = rowbytes_full.wrapping_sub(1);
    if has_end {
        end_byte = dp[end_idx];
        if transformations & PNG_PACKSWAP != 0 {
            end_mask = 0xffu32 << end_mask;
        } else {
            end_mask = 0xffu32 >> end_mask;
        }
    }

    if interlaced
        && transformations & PNG_INTERLACE != 0
        && pass < 6
        && (display == 0 || (display == 1 && (pass & 1) != 0))
    {
        if row_width <= png_pass_start_col(pass) {
            return Ok(());
        }
        if pixel_depth < 8 {
            let pixels_per_byte = 8 / pixel_depth;
            let packswap = transformations & PNG_PACKSWAP != 0;
            let mut mask = pass_mask(pass, pixel_depth, display != 0, !packswap);
            let mut row_width = row_width;
            let mut di = 0usize;
            let mut si = 0usize;
            loop {
                let mut m = mask;
                mask = m.rotate_right(8);
                m &= 0xff;
                if m != 0 {
                    // (a pixel depth that does not divide 8, from a user transform, can run past the row in the
                    // C; the Rust drops those writes)
                    if let Some(d) = dp.get_mut(di) {
                        if m != 0xff {
                            *d = (*d & !(m as u8)) | (sget(si) & (m as u8));
                        } else {
                            *d = sget(si);
                        }
                    }
                }
                if row_width <= pixels_per_byte {
                    break;
                }
                row_width -= pixels_per_byte;
                di += 1;
                si += 1;
            }
        } else {
            if pixel_depth & 7 != 0 {
                return Err("invalid user transform pixel depth");
            }
            let pixel_depth = (pixel_depth >> 3) as usize;
            let mut row_width = row_width as usize * pixel_depth;
            let offset = png_pass_start_col(pass) as usize * pixel_depth;
            row_width -= offset;
            let mut di = offset;
            let mut si = offset;
            let mut bytes_to_copy = if display != 0 {
                let b = (1usize << ((6 - pass) >> 1)) * pixel_depth;
                b.min(row_width)
            } else {
                pixel_depth
            };
            let bytes_to_jump = png_pass_col_offset(pass) as usize * pixel_depth;
            // The C specialises on bytes_to_copy (1, 2, 3, aligned 16/32-bit copies, memcpy); every variant copies
            // `bytes_to_copy` bytes per step (the last step possibly clipped to the remaining width).
            loop {
                let n = bytes_to_copy.min(row_width);
                for k in 0..n {
                    if let Some(d) = dp.get_mut(di + k) {
                        *d = sget(si + k);
                    }
                }
                if row_width <= bytes_to_jump {
                    return Ok(());
                }
                si += bytes_to_jump;
                di += bytes_to_jump;
                row_width -= bytes_to_jump;
                if bytes_to_copy > row_width {
                    bytes_to_copy = row_width;
                }
            }
        }
    } else {
        for k in 0..rowbytes_full {
            dp[k] = sget(k);
        }
    }
    if has_end {
        let em = end_mask as u8;
        dp[end_idx] = (end_byte & em) | (dp[end_idx] & !em);
    }
    Ok(())
}

impl Png {
    /// `png_combine_row(png_ptr, dp, display)`: combines the decoded row (`row_buf + 1`) into `dp` according to the
    /// interlace pass; `display` is 0 (row), 1 (display) or -1 (ignored).
    // C: pngrutil.c:png_combine_row
    pub fn combine_row(&mut self, dp: &mut [u8], display: i32) -> Result<()> {
        let buf = std::mem::take(&mut self.big_row_buf);
        let r = combine_row_inner(
            buf.get(ROW_OFF + 1..).unwrap_or(&[]),
            dp,
            u32::from(self.transformed_pixel_depth),
            self.width,
            u32::from(self.pass),
            self.interlaced != 0,
            self.transformations,
            self.info_rowbytes,
            display,
        );
        self.big_row_buf = buf;
        match r {
            Ok(()) => Ok(()),
            Err(m) => Err(self.error(m)),
        }
    }
}

/// `png_do_read_interlace(row_info, row, pass, transformations)`: spread the decoded pass row to its final pixel
/// positions in the full width row (in place, right to left).
// C: pngrutil.c:png_do_read_interlace
pub fn do_read_interlace(row_info: &mut RowInfo, row: &mut [u8], pass: i32, transformations: u32) {
    let pass = (pass.max(0) as usize).min(6);
    let width = row_info.width;
    let final_width = width.wrapping_mul(u32::from(PNG_PASS_INC[pass]));
    let jstop = i32::from(PNG_PASS_INC[pass]);
    // `row[idx]` with a negative / out of range index is never dereferenced by the C (it only steps past the start
    // after the last pixel); `rd`/`wr` make that explicit.
    fn rd(row: &[u8], i: isize) -> u8 {
        if i >= 0 {
            row.get(i as usize).copied().unwrap_or(0)
        } else {
            0
        }
    }
    fn wr(row: &mut [u8], i: isize, v: u8) {
        if i >= 0 {
            if let Some(b) = row.get_mut(i as usize) {
                *b = v;
            }
        }
    }
    let packswap = transformations & PNG_PACKSWAP != 0;
    match row_info.pixel_depth {
        1 => {
            let mut sp = (width.wrapping_sub(1) >> 3) as isize;
            let mut dp = (final_width.wrapping_sub(1) >> 3) as isize;
            let (mut sshift, mut dshift, s_start, s_end, s_inc): (u32, u32, u32, u32, i32);
            if packswap {
                sshift = (width.wrapping_add(7)) & 0x07;
                dshift = (final_width.wrapping_add(7)) & 0x07;
                s_start = 7;
                s_end = 0;
                s_inc = -1;
            } else {
                sshift = 7 - ((width.wrapping_add(7)) & 0x07);
                dshift = 7 - ((final_width.wrapping_add(7)) & 0x07);
                s_start = 0;
                s_end = 7;
                s_inc = 1;
            }
            for _ in 0..width {
                let v = (rd(row, sp) >> sshift) & 0x01;
                for _ in 0..jstop {
                    let mut tmp = u32::from(rd(row, dp)) & (0x7f7fu32 >> (7 - dshift));
                    tmp |= u32::from(v) << dshift;
                    wr(row, dp, (tmp & 0xff) as u8);
                    if dshift == s_end {
                        dshift = s_start;
                        dp -= 1;
                    } else {
                        dshift = (dshift as i32 + s_inc) as u32;
                    }
                }
                if sshift == s_end {
                    sshift = s_start;
                    sp -= 1;
                } else {
                    sshift = (sshift as i32 + s_inc) as u32;
                }
            }
        }
        2 => {
            let mut sp = (width.wrapping_sub(1) >> 2) as isize;
            let mut dp = (final_width.wrapping_sub(1) >> 2) as isize;
            let (mut sshift, mut dshift, s_start, s_end, s_inc): (u32, u32, u32, u32, i32);
            if packswap {
                sshift = (width.wrapping_add(3) & 0x03) << 1;
                dshift = (final_width.wrapping_add(3) & 0x03) << 1;
                s_start = 6;
                s_end = 0;
                s_inc = -2;
            } else {
                sshift = (3 - (width.wrapping_add(3) & 0x03)) << 1;
                dshift = (3 - (final_width.wrapping_add(3) & 0x03)) << 1;
                s_start = 0;
                s_end = 6;
                s_inc = 2;
            }
            for _ in 0..width {
                let v = (rd(row, sp) >> sshift) & 0x03;
                for _ in 0..jstop {
                    let mut tmp = u32::from(rd(row, dp)) & (0x3f3fu32 >> (6 - dshift));
                    tmp |= u32::from(v) << dshift;
                    wr(row, dp, (tmp & 0xff) as u8);
                    if dshift == s_end {
                        dshift = s_start;
                        dp -= 1;
                    } else {
                        dshift = (dshift as i32 + s_inc) as u32;
                    }
                }
                if sshift == s_end {
                    sshift = s_start;
                    sp -= 1;
                } else {
                    sshift = (sshift as i32 + s_inc) as u32;
                }
            }
        }
        4 => {
            let mut sp = (width.wrapping_sub(1) >> 1) as isize;
            let mut dp = (final_width.wrapping_sub(1) >> 1) as isize;
            let (mut sshift, mut dshift, s_start, s_end, s_inc): (u32, u32, u32, u32, i32);
            if packswap {
                sshift = (width.wrapping_add(1) & 0x01) << 2;
                dshift = (final_width.wrapping_add(1) & 0x01) << 2;
                s_start = 4;
                s_end = 0;
                s_inc = -4;
            } else {
                sshift = (1 - (width.wrapping_add(1) & 0x01)) << 2;
                dshift = (1 - (final_width.wrapping_add(1) & 0x01)) << 2;
                s_start = 0;
                s_end = 4;
                s_inc = 4;
            }
            for _ in 0..width {
                let v = (rd(row, sp) >> sshift) & 0x0f;
                for _ in 0..jstop {
                    let mut tmp = u32::from(rd(row, dp)) & (0xf0fu32 >> (4 - dshift));
                    tmp |= u32::from(v) << dshift;
                    wr(row, dp, (tmp & 0xff) as u8);
                    if dshift == s_end {
                        dshift = s_start;
                        dp -= 1;
                    } else {
                        dshift = (dshift as i32 + s_inc) as u32;
                    }
                }
                if sshift == s_end {
                    sshift = s_start;
                    sp -= 1;
                } else {
                    sshift = (sshift as i32 + s_inc) as u32;
                }
            }
        }
        _ => {
            let pixel_bytes = usize::from(row_info.pixel_depth >> 3);
            let mut sp = (width as isize)
                .wrapping_sub(1)
                .wrapping_mul(pixel_bytes as isize);
            let mut dp = (final_width as isize)
                .wrapping_sub(1)
                .wrapping_mul(pixel_bytes as isize);
            for _ in 0..width {
                let mut v = [0u8; 8]; // pixel_depth does not exceed 64
                let n = pixel_bytes.min(8);
                for k in 0..n {
                    v[k] = rd(row, sp + k as isize);
                }
                for _ in 0..jstop {
                    for k in 0..n {
                        wr(row, dp + k as isize, v[k]);
                    }
                    dp -= pixel_bytes as isize;
                }
                sp -= pixel_bytes as isize;
            }
        }
    }
    row_info.width = final_width;
    row_info.rowbytes = png_rowbytes(usize::from(row_info.pixel_depth), final_width as usize);
}

/// `png_read_filter_row_sub`
// C: pngrutil.c:png_read_filter_row_sub
pub fn read_filter_row_sub(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let istop = row_info.rowbytes.min(row.len());
    let bpp = (usize::from(row_info.pixel_depth) + 7) >> 3;
    for i in bpp..istop {
        row[i] = row[i].wrapping_add(row[i - bpp]);
    }
}

/// `png_read_filter_row_up`
// C: pngrutil.c:png_read_filter_row_up
pub fn read_filter_row_up(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let istop = row_info.rowbytes.min(row.len()).min(prev_row.len());
    for i in 0..istop {
        row[i] = row[i].wrapping_add(prev_row[i]);
    }
}

/// `png_read_filter_row_avg`
// C: pngrutil.c:png_read_filter_row_avg
pub fn read_filter_row_avg(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let bpp = (usize::from(row_info.pixel_depth) + 7) >> 3;
    let total = row_info.rowbytes.min(row.len()).min(prev_row.len());
    for i in 0..bpp.min(total) {
        row[i] = row[i].wrapping_add(prev_row[i] / 2);
    }
    for i in bpp..total {
        let s = u32::from(prev_row[i]) + u32::from(row[i - bpp]);
        row[i] = row[i].wrapping_add((s / 2) as u8);
    }
}

/// `png_read_filter_row_paeth_1byte_pixel`
// C: pngrutil.c:png_read_filter_row_paeth_1byte_pixel
pub fn read_filter_row_paeth_1byte_pixel(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let total = row_info.rowbytes.min(row.len()).min(prev_row.len());
    if total == 0 {
        return;
    }
    // First pixel/byte
    let mut c = i32::from(prev_row[0]);
    let mut a = i32::from(row[0]) + c;
    row[0] = a as u8;
    // Remainder
    for i in 1..total {
        a &= 0xff; // from previous iteration or start
        let b = i32::from(prev_row[i]);
        let p = b - c;
        let mut pc = a - c;
        let mut pa = if p < 0 { -p } else { p };
        let pb = if pc < 0 { -pc } else { pc };
        pc = if p + pc < 0 { -(p + pc) } else { p + pc };
        if pb < pa {
            pa = pb;
            a = b;
        }
        if pc < pa {
            a = c;
        }
        c = b;
        a += i32::from(row[i]);
        row[i] = a as u8;
    }
}

/// `png_read_filter_row_paeth_multibyte_pixel`
// C: pngrutil.c:png_read_filter_row_paeth_multibyte_pixel
pub fn read_filter_row_paeth_multibyte_pixel(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let bpp = (usize::from(row_info.pixel_depth) + 7) >> 3;
    let total = row_info.rowbytes.min(row.len()).min(prev_row.len());
    // The first pixel is the same as 'up'.
    for i in 0..bpp.min(total) {
        row[i] = (i32::from(row[i]) + i32::from(prev_row[i])) as u8;
    }
    for i in bpp..total {
        let c = i32::from(prev_row[i - bpp]);
        let mut a = i32::from(row[i - bpp]);
        let b = i32::from(prev_row[i]);
        let p = b - c;
        let mut pc = a - c;
        let mut pa = if p < 0 { -p } else { p };
        let pb = if pc < 0 { -pc } else { pc };
        pc = if p + pc < 0 { -(p + pc) } else { p + pc };
        if pb < pa {
            pa = pb;
            a = b;
        }
        if pc < pa {
            a = c;
        }
        a += i32::from(row[i]);
        row[i] = a as u8;
    }
}

/// `png_init_filter_functions`: install the scalar filters in `png.rr.read_filter`. SIMD HOOK: the simd worker
/// replaces entries of `png.rr.read_filter` after this has run (C: `PNG_FILTER_OPTIMIZATIONS(pp, bpp)`); the lead
/// wires the call in here, see `rrow::init_filter_functions` in the report.
// C: pngrutil.c:png_init_filter_functions
pub fn init_filter_functions(png: &mut Png) {
    let bpp = (u32::from(png.pixel_depth) + 7) >> 3;
    png.rr.read_filter[usize::from(PNG_FILTER_VALUE_SUB) - 1] = Some(read_filter_row_sub);
    png.rr.read_filter[usize::from(PNG_FILTER_VALUE_UP) - 1] = Some(read_filter_row_up);
    png.rr.read_filter[usize::from(PNG_FILTER_VALUE_AVG) - 1] = Some(read_filter_row_avg);
    if bpp == 1 {
        png.rr.read_filter[usize::from(PNG_FILTER_VALUE_PAETH) - 1] =
            Some(read_filter_row_paeth_1byte_pixel);
    } else {
        png.rr.read_filter[usize::from(PNG_FILTER_VALUE_PAETH) - 1] =
            Some(read_filter_row_paeth_multibyte_pixel);
    }
}

/// `png_read_filter_row(pp, row_info, row, prev_row, filter)`; `row`/`prev_row` start at the first data byte. The
/// dispatch point the simd worker hooks (via `png.rr.read_filter`).
// C: pngrutil.c:png_read_filter_row
pub fn read_filter_row(
    png: &mut Png,
    row_info: &RowInfo,
    row: &mut [u8],
    prev_row: &[u8],
    filter: u8,
) {
    if filter > PNG_FILTER_VALUE_NONE && filter < PNG_FILTER_VALUE_LAST {
        if png.rr.read_filter[0].is_none() {
            init_filter_functions(png);
        }
        if let Some(f) = png.rr.read_filter[usize::from(filter) - 1] {
            f(row_info, row, prev_row);
        }
    }
}

impl Png {
    /// `png_read_IDAT_data(png_ptr, output, avail_out)`: loop reading IDATs and decompressing into
    /// `output[..avail_out]`; `output == None` is the NULL form that swallows the rest of the stream.
    // C: pngrutil.c:png_read_IDAT_data
    pub fn read_idat_data(
        &mut self,
        mut output: Option<&mut [u8]>,
        avail_out: usize,
    ) -> Result<()> {
        let has_output = output.is_some();
        let mut avail_out = if has_output { avail_out } else { 0 };
        let mut out_pos = 0usize;
        loop {
            if self.zstream.input.len().saturating_sub(self.zstream.in_pos) == 0 {
                while self.idat_size == 0 {
                    self.crc_finish(0)?;
                    self.idat_size = self.read_chunk_header()?.0;
                    // An error even in the 'check' case: the code just consumed a non-IDAT header.
                    if self.chunk_name != CHUNK_IDAT {
                        return Err(self.error("Not enough image data"));
                    }
                }
                let mut avail_in = self.idat_read_size;
                if avail_in > self.user_chunk_malloc_max {
                    avail_in = self.user_chunk_malloc_max;
                }
                if avail_in > self.idat_size as usize {
                    avail_in = self.idat_size as usize;
                }
                // An error here corresponds to the system being out of memory.
                if !self.read_buffer(avail_in) {
                    return Err(self.chunk_error("out of memory"));
                }
                let mut buffer = self.read_buffer.take().unwrap_or_default();
                let r = self.crc_read(&mut buffer[..avail_in]);
                if r.is_ok() {
                    self.zstream.input.clear();
                    self.zstream.input.extend_from_slice(&buffer[..avail_in]);
                    self.zstream.in_pos = 0;
                }
                self.read_buffer = Some(buffer);
                r?;
                self.idat_size -= avail_in as u32;
            }

            let ret;
            if let Some(out_buf) = output.as_deref_mut() {
                let mut out = ZLIB_IO_MAX.min(avail_out);
                avail_out -= out;
                let start = out_pos.min(out_buf.len());
                let end = start.saturating_add(out).min(out_buf.len());
                out = end - start;
                let (r, used) = self.zlib_inflate(&mut out_buf[start..end], Z_NO_FLUSH);
                ret = r;
                out_pos += used;
                avail_out += out - used; // take the unconsumed output back
            } else {
                let mut tmpbuf = [0u8; PNG_INFLATE_BUF_SIZE];
                let (r, used) = self.zlib_inflate(&mut tmpbuf, Z_NO_FLUSH);
                ret = r;
                avail_out += used; // avail_out counts the extra bytes
            }

            if ret == Z_STREAM_END {
                self.mode |= PNG_AFTER_IDAT;
                self.flags |= PNG_FLAG_ZSTREAM_ENDED;
                if self.zstream.input.len().saturating_sub(self.zstream.in_pos) > 0
                    || self.idat_size > 0
                {
                    self.chunk_benign_error("Extra compressed data")?;
                }
                break;
            }

            if ret != Z_OK {
                self.zstream_error(ret);
                let msg = self.zstream.msg.clone().unwrap_or_default();
                if has_output {
                    return Err(self.chunk_error(msg));
                } else {
                    self.chunk_benign_error(msg)?;
                    return Ok(());
                }
            }
            if avail_out == 0 {
                break;
            }
        }

        if avail_out > 0 {
            // The stream ended before the image; the same as too few IDATs.
            if has_output {
                return Err(self.error("Not enough image data"));
            } else {
                self.chunk_benign_error("Too much image data")?;
            }
        }
        Ok(())
    }

    /// `png_read_finish_IDAT`
    // C: pngrutil.c:png_read_finish_IDAT
    pub fn read_finish_idat(&mut self) -> Result<()> {
        if self.flags & PNG_FLAG_ZSTREAM_ENDED == 0 {
            self.read_idat_data(None, 0)?;
            if self.flags & PNG_FLAG_ZSTREAM_ENDED == 0 {
                self.mode |= PNG_AFTER_IDAT;
                self.flags |= PNG_FLAG_ZSTREAM_ENDED;
            }
        }
        if self.zowner == CHUNK_IDAT {
            self.inflate_detach_buffers();
            self.zowner = 0;
            let skip = self.idat_size;
            self.crc_finish(skip)?;
        }
        Ok(())
    }

    /// `memset(png_ptr->prev_row, 0, png_ptr->rowbytes + 1)`
    fn clear_prev_row(&mut self) {
        let n = self
            .rowbytes
            .saturating_add(1)
            .min(self.big_prev_row.len().saturating_sub(ROW_OFF));
        if self.big_prev_row.len() >= ROW_OFF {
            for b in self.big_prev_row[ROW_OFF..ROW_OFF + n].iter_mut() {
                *b = 0;
            }
        }
    }

    /// `png_read_finish_row`
    // C: pngrutil.c:png_read_finish_row
    pub fn read_finish_row(&mut self) -> Result<()> {
        self.row_number = self.row_number.wrapping_add(1);
        if self.row_number < self.num_rows {
            return Ok(());
        }
        if self.interlaced != 0 {
            self.row_number = 0;
            self.clear_prev_row();
            loop {
                self.pass = self.pass.wrapping_add(1);
                if self.pass >= 7 {
                    break;
                }
                let p = usize::from(self.pass);
                self.iwidth =
                    (self.width + u32::from(PNG_PASS_INC[p]) - 1 - u32::from(PNG_PASS_START[p]))
                        / u32::from(PNG_PASS_INC[p]);
                if self.transformations & PNG_INTERLACE == 0 {
                    self.num_rows = (self.height + u32::from(PNG_PASS_YINC[p])
                        - 1
                        - u32::from(PNG_PASS_YSTART[p]))
                        / u32::from(PNG_PASS_YINC[p]);
                } else {
                    break; // libpng deinterlacing sees every row
                }
                if !(self.num_rows == 0 || self.iwidth == 0) {
                    break;
                }
            }
            if self.pass < 7 {
                return Ok(());
            }
        }
        // At the end of the last row of the last pass.
        self.read_finish_idat()
    }

    /// `png_read_start_row`
    // C: pngrutil.c:png_read_start_row
    pub fn read_start_row(&mut self) -> Result<()> {
        self.init_read_transformations()?;
        if self.interlaced != 0 {
            if self.transformations & PNG_INTERLACE == 0 {
                self.num_rows =
                    (self.height + u32::from(PNG_PASS_YINC[0]) - 1 - u32::from(PNG_PASS_YSTART[0]))
                        / u32::from(PNG_PASS_YINC[0]);
            } else {
                self.num_rows = self.height;
            }
            let p = usize::from(self.pass).min(6);
            self.iwidth =
                (self.width + u32::from(PNG_PASS_INC[p]) - 1 - u32::from(PNG_PASS_START[p]))
                    / u32::from(PNG_PASS_INC[p]);
        } else {
            self.num_rows = self.height;
            self.iwidth = self.width;
        }

        let mut max_pixel_depth = u32::from(self.pixel_depth);

        // WARNING (C): the calculation is repeated in png_read_transform_info and png_do_read_transformations.
        if self.transformations & PNG_PACK != 0 && self.bit_depth < 8 {
            max_pixel_depth = 8;
        }

        if self.transformations & PNG_EXPAND != 0 {
            if self.color_type == PNG_COLOR_TYPE_PALETTE {
                max_pixel_depth = if self.num_trans != 0 { 32 } else { 24 };
            } else if self.color_type == PNG_COLOR_TYPE_GRAY {
                if max_pixel_depth < 8 {
                    max_pixel_depth = 8;
                }
                if self.num_trans != 0 {
                    max_pixel_depth *= 2;
                }
            } else if self.color_type == PNG_COLOR_TYPE_RGB && self.num_trans != 0 {
                max_pixel_depth *= 4;
                max_pixel_depth /= 3;
            }
        }

        if self.transformations & PNG_EXPAND_16 != 0 {
            if self.transformations & PNG_EXPAND != 0 {
                if self.bit_depth < 16 {
                    max_pixel_depth *= 2;
                }
            } else {
                self.transformations &= !PNG_EXPAND_16;
            }
        }

        if self.transformations & PNG_FILLER != 0 {
            if self.color_type == PNG_COLOR_TYPE_GRAY {
                max_pixel_depth = if max_pixel_depth <= 8 { 16 } else { 32 };
            } else if self.color_type == PNG_COLOR_TYPE_RGB
                || self.color_type == PNG_COLOR_TYPE_PALETTE
            {
                max_pixel_depth = if max_pixel_depth <= 32 { 32 } else { 64 };
            }
        }

        if self.transformations & PNG_GRAY_TO_RGB != 0 {
            if (self.num_trans != 0 && self.transformations & PNG_EXPAND != 0)
                || self.transformations & PNG_FILLER != 0
                || self.color_type == PNG_COLOR_TYPE_GRAY_ALPHA
            {
                max_pixel_depth = if max_pixel_depth <= 16 { 32 } else { 64 };
            } else if max_pixel_depth <= 8 {
                max_pixel_depth = if self.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
                    32
                } else {
                    24
                };
            } else if self.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
                max_pixel_depth = 64;
            } else {
                max_pixel_depth = 48;
            }
        }

        if self.transformations & (PNG_USER_TRANSFORM as u32) != 0 {
            let user_pixel_depth =
                u32::from(self.user_transform_depth) * u32::from(self.user_transform_channels);
            if user_pixel_depth > max_pixel_depth {
                max_pixel_depth = user_pixel_depth;
            }
        }

        // Stored in png_struct and double checked in the row read code.
        self.maximum_pixel_depth = max_pixel_depth as u8;
        self.transformed_pixel_depth = 0; // calculated on demand

        // Align the width on the next larger 8 pixels, add a byte and a pixel for safety.
        let mut row_bytes = (self.width.wrapping_add(7) & !7u32) as usize;
        row_bytes = png_rowbytes(max_pixel_depth as usize, row_bytes)
            + 1
            + ((max_pixel_depth as usize + 7) >> 3);

        if row_bytes + 48 > self.old_big_row_buf_size {
            self.big_row_buf = Vec::new();
            self.big_prev_row = Vec::new();
            // png_calloc / png_malloc (interlaced images are zeroed; Rust zeroes both)
            if row_bytes + 48 > self.alloc_limit {
                return Err(self.error("Out of memory"));
            }
            self.big_row_buf = vec![0u8; row_bytes + 48];
            if row_bytes + 48 > self.alloc_limit {
                return Err(self.error("Out of memory"));
            }
            self.big_prev_row = vec![0u8; row_bytes + 48];
            // row_buf = big_row_buf + 31, prev_row = big_prev_row + 31 (see ROW_OFF)
            self.old_big_row_buf_size = row_bytes + 48;
        }

        if self.rowbytes > usize::MAX - 1 {
            return Err(self.error("Row has too many bytes to allocate in memory"));
        }

        self.clear_prev_row();

        // The sequential reader needs a buffer for IDAT, the progressive reader does not.
        if self.read_buffer.is_some() {
            self.read_buffer_size = 0;
            self.read_buffer = None;
        }

        // Finally claim the zstream for the inflate of the IDAT data.
        if self.inflate_claim(CHUNK_IDAT) != Z_OK {
            let msg = self.zstream.msg.clone().unwrap_or_default();
            return Err(self.error(msg));
        }

        self.flags |= PNG_FLAG_ROW_INIT;
        Ok(())
    }
}
