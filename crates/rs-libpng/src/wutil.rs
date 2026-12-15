//! pngwutil.c: chunk writers, row filtering, deflate driver. Owner: worker "wutil".
use crate::consts::*;
use crate::types::*;
use rs_zlib::consts::{Z_FINISH, Z_MEM_ERROR, Z_NO_FLUSH, Z_OK, Z_STREAM_END, Z_STREAM_ERROR};
use rs_zlib::Deflater;

/// `PNG_U32(b1, b2, b3, b4)`
pub const fn png_u32(b1: u8, b2: u8, b3: u8, b4: u8) -> u32 {
    ((b1 as u32) << 24) | ((b2 as u32) << 16) | ((b3 as u32) << 8) | b4 as u32
}

// Chunk names (pngpriv.h `png_IHDR` ...)
pub const png_IHDR: u32 = png_u32(73, 72, 68, 82);
pub const png_PLTE: u32 = png_u32(80, 76, 84, 69);
pub const png_IDAT: u32 = png_u32(73, 68, 65, 84);
pub const png_IEND: u32 = png_u32(73, 69, 78, 68);
pub const png_bKGD: u32 = png_u32(98, 75, 71, 68);
pub const png_cHRM: u32 = png_u32(99, 72, 82, 77);
pub const png_cICP: u32 = png_u32(99, 73, 67, 80);
pub const png_cLLI: u32 = png_u32(99, 76, 76, 73);
pub const png_eXIf: u32 = png_u32(101, 88, 73, 102);
pub const png_gAMA: u32 = png_u32(103, 65, 77, 65);
pub const png_hIST: u32 = png_u32(104, 73, 83, 84);
pub const png_iCCP: u32 = png_u32(105, 67, 67, 80);
pub const png_iTXt: u32 = png_u32(105, 84, 88, 116);
pub const png_mDCV: u32 = png_u32(109, 68, 67, 86);
pub const png_oFFs: u32 = png_u32(111, 70, 70, 115);
pub const png_pCAL: u32 = png_u32(112, 67, 65, 76);
pub const png_pHYs: u32 = png_u32(112, 72, 89, 115);
pub const png_sBIT: u32 = png_u32(115, 66, 73, 84);
pub const png_sCAL: u32 = png_u32(115, 67, 65, 76);
pub const png_sPLT: u32 = png_u32(115, 80, 76, 84);
pub const png_sRGB: u32 = png_u32(115, 82, 71, 66);
pub const png_tEXt: u32 = png_u32(116, 69, 88, 116);
pub const png_tIME: u32 = png_u32(116, 73, 77, 69);
pub const png_tRNS: u32 = png_u32(116, 82, 78, 83);
pub const png_zTXt: u32 = png_u32(122, 84, 88, 116);

/// `PNG_CHUNK_FROM_STRING(s)`: the first four bytes of `s` (missing bytes read as 0).
pub fn png_chunk_from_string(s: &[u8]) -> u32 {
    let b = |i: usize| s.get(i).copied().unwrap_or(0);
    png_u32(b(0), b(1), b(2), b(3))
}

/// `ZLIB_IO_MAX`: `(uInt)-1`
const ZLIB_IO_MAX: usize = u32::MAX as usize;

/// Size of the first output block of `compression_state` (`png_byte output[1024]`).
const COMP_OUTPUT_SIZE: usize = 1024;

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

/// `compression_state`
struct CompressionState<'a> {
    /// The uncompressed input data
    input: &'a [u8],
    /// Its length
    input_len: usize,
    /// Final compressed length
    output_len: u32,
    /// First block of output
    output: [u8; COMP_OUTPUT_SIZE],
}

/// `png_text_compress_init`
// C: pngwutil.c:png_text_compress_init
fn text_compress_init(input: &[u8], input_len: usize) -> CompressionState<'_> {
    CompressionState {
        input,
        input_len,
        output_len: 0,
        output: [0; COMP_OUTPUT_SIZE],
    }
}

/// `png_save_uint_32`
// C: pngwutil.c:png_save_uint_32
pub fn save_uint_32(buf: &mut [u8], i: u32) {
    buf[0] = ((i >> 24) & 0xff) as u8;
    buf[1] = ((i >> 16) & 0xff) as u8;
    buf[2] = ((i >> 8) & 0xff) as u8;
    buf[3] = (i & 0xff) as u8;
}

/// `png_save_uint_16`
// C: pngwutil.c:png_save_uint_16
pub fn save_uint_16(buf: &mut [u8], i: u32) {
    buf[0] = ((i >> 8) & 0xff) as u8;
    buf[1] = (i & 0xff) as u8;
}

/// `png_save_int_32` (png.c; used by the oFFs/pCAL/cHRM writers)
// C: png.c:png_save_int_32
fn save_int_32(buf: &mut [u8], i: i32) {
    save_uint_32(buf, i as u32);
}

/// `png_get_uint_32`
fn get_uint_32(buf: &[u8]) -> u32 {
    ((buf[0] as u32) << 24) | ((buf[1] as u32) << 16) | ((buf[2] as u32) << 8) | buf[3] as u32
}

/// `strlen`: the C string up to (not including) the first NUL.
fn cstr(s: &[u8]) -> &[u8] {
    match s.iter().position(|&b| b == 0) {
        Some(n) => &s[..n],
        None => s,
    }
}

/// Run one `deflate()` call on the embedded stream; mirrors the zlib `strm->msg` into `zstream.msg`.
/// Returns (ret, bytes of `input` consumed, bytes of `output` produced).
fn deflate_call(
    zs: &mut ZStream,
    input: &[u8],
    output: &mut [u8],
    flush: i32,
) -> (i32, usize, usize) {
    match zs.def.as_mut() {
        Some(d) => {
            let r = d.deflate(input, output, flush);
            if let Some(m) = d.msg() {
                zs.msg = Some(m);
            }
            r
        }
        None => (Z_STREAM_ERROR, 0, 0),
    }
}

/// `optimize_cmf`: optimize the CMF field of the zlib stream header in `data` for an uncompressed size of `data_size`.
// C: pngwutil.c:optimize_cmf
pub fn optimize_cmf(data: &mut [u8], data_size: usize) {
    if data.len() < 2 {
        return;
    }
    // Optimize the CMF field in the zlib stream.  The resultant zlib stream is still compliant to the stream
    // specification.
    if data_size <= 16384 {
        // else windowBits must be 15
        let mut z_cmf: u32 = data[0] as u32; // zlib compression method and flags

        if (z_cmf & 0x0f) == 8 && (z_cmf & 0xf0) <= 0x70 {
            let mut z_cinfo: u32 = z_cmf >> 4;
            let mut half_z_window_size: u32 = 1u32 << (z_cinfo + 7);

            if data_size <= half_z_window_size as usize {
                // else no change
                loop {
                    half_z_window_size >>= 1;
                    z_cinfo = z_cinfo.wrapping_sub(1);
                    if !(z_cinfo > 0 && data_size <= half_z_window_size as usize) {
                        break;
                    }
                }

                z_cmf = (z_cmf & 0x0f) | (z_cinfo << 4);

                data[0] = z_cmf as u8;
                let mut tmp: u32 = (data[1] & 0xe0) as u32;
                tmp += 0x1f - ((z_cmf << 8) + tmp) % 0x1f;
                data[1] = tmp as u8;
            }
        }
    }
}

/// `png_do_write_interlace`: pick out the correct pixels for the interlace pass, compacting `row` in place.
// C: pngwutil.c:png_do_write_interlace
pub fn do_write_interlace(row_info: &mut RowInfo, row: &mut [u8], pass: i32) {
    // We don't have to do anything on the last pass (6)
    if pass < 6 {
        let p = pass as usize;
        let pstart = PNG_PASS_START[p] as u64;
        let pinc = PNG_PASS_INC[p] as u64;
        let row_width = row_info.width as u64;

        // Each pixel depth is handled separately
        match row_info.pixel_depth {
            1 => {
                let mut dp = 0usize;
                let mut d: i32 = 0;
                let mut shift: u32 = 7;

                let mut i = pstart;
                while i < row_width {
                    let sp = (i >> 3) as usize;
                    let value: i32 = ((row[sp] as i32) >> (7 - (i & 0x07) as i32)) & 0x01;
                    d |= value << shift;

                    if shift == 0 {
                        shift = 7;
                        row[dp] = d as u8;
                        dp += 1;
                        d = 0;
                    } else {
                        shift -= 1;
                    }
                    i += pinc;
                }
                if shift != 7 {
                    row[dp] = d as u8;
                }
            }

            2 => {
                let mut dp = 0usize;
                let mut shift: u32 = 6;
                let mut d: i32 = 0;

                let mut i = pstart;
                while i < row_width {
                    let sp = (i >> 2) as usize;
                    let value: i32 = ((row[sp] as i32) >> ((3 - (i & 0x03) as i32) << 1)) & 0x03;
                    d |= value << shift;

                    if shift == 0 {
                        shift = 6;
                        row[dp] = d as u8;
                        dp += 1;
                        d = 0;
                    } else {
                        shift -= 2;
                    }
                    i += pinc;
                }
                if shift != 6 {
                    row[dp] = d as u8;
                }
            }

            4 => {
                let mut dp = 0usize;
                let mut shift: u32 = 4;
                let mut d: i32 = 0;

                let mut i = pstart;
                while i < row_width {
                    let sp = (i >> 1) as usize;
                    let value: i32 = ((row[sp] as i32) >> ((1 - (i & 0x01) as i32) << 2)) & 0x0f;
                    d |= value << shift;

                    if shift == 0 {
                        shift = 4;
                        row[dp] = d as u8;
                        dp += 1;
                        d = 0;
                    } else {
                        shift -= 4;
                    }
                    i += pinc;
                }
                if shift != 4 {
                    row[dp] = d as u8;
                }
            }

            _ => {
                // Start at the beginning
                let mut dp = 0usize;

                // Find out how many bytes each pixel takes up
                let pixel_bytes = (row_info.pixel_depth >> 3) as usize;

                // Loop through the row, only looking at the pixels that matter
                let mut i = pstart;
                while i < row_width {
                    // Find out where the original pixel is
                    let sp = i as usize * pixel_bytes;

                    // Move the pixel
                    if dp != sp {
                        row.copy_within(sp..sp + pixel_bytes, dp);
                    }

                    // Next pixel
                    dp += pixel_bytes;
                    i += pinc;
                }
            }
        }
        // Set new row width
        row_info.width = row_info
            .width
            .wrapping_add(PNG_PASS_INC[p] as u32)
            .wrapping_sub(1)
            .wrapping_sub(PNG_PASS_START[p] as u32)
            / PNG_PASS_INC[p] as u32;

        row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_info.width as usize);
    }
}

// The filter helpers below mirror png_setup_*_row / png_setup_*_row_only; `row` is `row_buf` (with the filter byte at
// index 0), `prev` is `prev_row`, `try_row` is the trial buffer.  `v < 128 ? v : 256 - v` is the non-PNG_USE_ABS sum.
#[inline]
fn abs_sum(v: u32) -> usize {
    (if v < 128 { v } else { 256 - v }) as usize
}

// C: pngwutil.c:png_setup_sub_row
fn setup_sub_row(
    row: &[u8],
    try_row: &mut [u8],
    bpp: u32,
    row_bytes: usize,
    lmins: usize,
) -> usize {
    let mut sum: usize = 0;

    try_row[0] = PNG_FILTER_VALUE_SUB;

    let mut i = 0usize;
    // rp = row_buf + 1, dp = try_row + 1, lp = row_buf + 1
    while i < bpp as usize {
        let v = row[1 + i] as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));
        i += 1;
    }

    while i < row_bytes {
        let v = ((row[1 + i] as i32 - row[1 + i - bpp as usize] as i32) & 0xff) as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));

        if sum > lmins {
            // We are already worse, don't continue.
            break;
        }
        i += 1;
    }

    sum
}

// C: pngwutil.c:png_setup_sub_row_only
fn setup_sub_row_only(row: &[u8], try_row: &mut [u8], bpp: u32, row_bytes: usize) {
    try_row[0] = PNG_FILTER_VALUE_SUB;

    let mut i = 0usize;
    while i < bpp as usize {
        try_row[1 + i] = row[1 + i];
        i += 1;
    }

    while i < row_bytes {
        try_row[1 + i] = ((row[1 + i] as i32 - row[1 + i - bpp as usize] as i32) & 0xff) as u8;
        i += 1;
    }
}

// C: pngwutil.c:png_setup_up_row
fn setup_up_row(
    row: &[u8],
    prev: &[u8],
    try_row: &mut [u8],
    row_bytes: usize,
    lmins: usize,
) -> usize {
    let mut sum: usize = 0;

    try_row[0] = PNG_FILTER_VALUE_UP;

    for i in 0..row_bytes {
        let v = ((row[1 + i] as i32 - prev[1 + i] as i32) & 0xff) as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));

        if sum > lmins {
            // We are already worse, don't continue.
            break;
        }
    }

    sum
}

// C: pngwutil.c:png_setup_up_row_only
fn setup_up_row_only(row: &[u8], prev: &[u8], try_row: &mut [u8], row_bytes: usize) {
    try_row[0] = PNG_FILTER_VALUE_UP;

    for i in 0..row_bytes {
        try_row[1 + i] = ((row[1 + i] as i32 - prev[1 + i] as i32) & 0xff) as u8;
    }
}

// C: pngwutil.c:png_setup_avg_row
fn setup_avg_row(
    row: &[u8],
    prev: &[u8],
    try_row: &mut [u8],
    bpp: u32,
    row_bytes: usize,
    lmins: usize,
) -> usize {
    let mut sum: usize = 0;

    try_row[0] = PNG_FILTER_VALUE_AVG;

    let mut i = 0usize;
    while i < bpp as usize {
        let v = ((row[1 + i] as i32 - (prev[1 + i] as i32 / 2)) & 0xff) as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));
        i += 1;
    }

    while i < row_bytes {
        let v = ((row[1 + i] as i32
            - ((prev[1 + i] as i32 + row[1 + i - bpp as usize] as i32) / 2))
            & 0xff) as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));

        if sum > lmins {
            // We are already worse, don't continue.
            break;
        }
        i += 1;
    }

    sum
}

// C: pngwutil.c:png_setup_avg_row_only
fn setup_avg_row_only(row: &[u8], prev: &[u8], try_row: &mut [u8], bpp: u32, row_bytes: usize) {
    try_row[0] = PNG_FILTER_VALUE_AVG;

    let mut i = 0usize;
    while i < bpp as usize {
        try_row[1 + i] = ((row[1 + i] as i32 - (prev[1 + i] as i32 / 2)) & 0xff) as u8;
        i += 1;
    }

    while i < row_bytes {
        try_row[1 + i] = ((row[1 + i] as i32
            - ((prev[1 + i] as i32 + row[1 + i - bpp as usize] as i32) / 2))
            & 0xff) as u8;
        i += 1;
    }
}

/// The Paeth predictor exactly as written in `png_setup_paeth_row` (a = left, b = up, c = up-left).
#[inline]
fn paeth_predict(a: i32, b: i32, c: i32) -> i32 {
    let mut p = b - c;
    let mut pc = a - c;

    let pa = if p < 0 { -p } else { p };
    let pb = if pc < 0 { -pc } else { pc };
    pc = if (p + pc) < 0 { -(p + pc) } else { p + pc };

    p = if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    };
    p
}

// C: pngwutil.c:png_setup_paeth_row
fn setup_paeth_row(
    row: &[u8],
    prev: &[u8],
    try_row: &mut [u8],
    bpp: u32,
    row_bytes: usize,
    lmins: usize,
) -> usize {
    let mut sum: usize = 0;

    try_row[0] = PNG_FILTER_VALUE_PAETH;

    let mut i = 0usize;
    while i < bpp as usize {
        let v = ((row[1 + i] as i32 - prev[1 + i] as i32) & 0xff) as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));
        i += 1;
    }

    while i < row_bytes {
        let b = prev[1 + i] as i32;
        let c = prev[1 + i - bpp as usize] as i32;
        let a = row[1 + i - bpp as usize] as i32;

        let p = paeth_predict(a, b, c);

        let v = ((row[1 + i] as i32 - p) & 0xff) as u32;
        try_row[1 + i] = v as u8;
        sum = sum.wrapping_add(abs_sum(v));

        if sum > lmins {
            // We are already worse, don't continue.
            break;
        }
        i += 1;
    }

    sum
}

// C: pngwutil.c:png_setup_paeth_row_only
fn setup_paeth_row_only(row: &[u8], prev: &[u8], try_row: &mut [u8], bpp: u32, row_bytes: usize) {
    try_row[0] = PNG_FILTER_VALUE_PAETH;

    let mut i = 0usize;
    while i < bpp as usize {
        try_row[1 + i] = ((row[1 + i] as i32 - prev[1 + i] as i32) & 0xff) as u8;
        i += 1;
    }

    while i < row_bytes {
        let b = prev[1 + i] as i32;
        let c = prev[1 + i - bpp as usize] as i32;
        let a = row[1 + i - bpp as usize] as i32;

        let p = paeth_predict(a, b, c);

        try_row[1 + i] = ((row[1 + i] as i32 - p) & 0xff) as u8;
        i += 1;
    }
}

/// Which buffer `png_write_find_filter` selected as `best_row`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BestRow {
    /// `png_ptr->row_buf` (filter byte 0 = None)
    RowBuf,
    /// the buffer `try_row` pointed to when selected (and still does if there is no `tst_row`)
    Try,
    /// the old `try_row`, now `tst_row` after the pointer swap
    Tst,
}

impl Png {
    /// `png_write_sig`: write the rest of the 8 byte signature (the first `sig_bytes` are skipped).
    // C: pngwutil.c:png_write_sig
    pub fn write_sig(&mut self) -> Result<()> {
        let png_signature: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

        // Inform the I/O callback that the signature is being written
        self.io_state = PNG_IO_WRITING | PNG_IO_SIGNATURE;

        // Write the rest of the 8 byte signature
        let start = (self.sig_bytes as usize).min(8);
        self.write_data(&png_signature[start..])?;

        if self.sig_bytes < 3 {
            self.mode |= PNG_HAVE_PNG_SIGNATURE;
        }
        Ok(())
    }

    /// Write the start of a PNG chunk; `length` is the sum of the lengths of all the data that
    /// `write_chunk_data` will be given.
    // C: pngwutil.c:png_write_chunk_header
    pub fn write_chunk_header(&mut self, chunk_name: u32, length: u32) -> Result<()> {
        let mut buf = [0u8; 8];

        // Inform the I/O callback that the chunk header is being written.  PNG_IO_CHUNK_HDR requires a single I/O
        // call.
        self.io_state = PNG_IO_WRITING | PNG_IO_CHUNK_HDR;

        // Write the length and the chunk name
        save_uint_32(&mut buf[..4], length);
        save_uint_32(&mut buf[4..], chunk_name);
        self.write_data(&buf)?;

        // Put the chunk name into png_ptr->chunk_name
        self.chunk_name = chunk_name;

        // Reset the crc and run it over the chunk name
        self.reset_crc();

        self.calculate_crc(&buf[4..8]);

        // Inform the I/O callback that chunk data will (possibly) be written.  PNG_IO_CHUNK_DATA does NOT require a
        // specific number of I/O calls.
        self.io_state = PNG_IO_WRITING | PNG_IO_CHUNK_DATA;
        Ok(())
    }

    // C: pngwutil.c:png_write_chunk_start
    pub fn write_chunk_start(&mut self, chunk_string: &[u8], length: u32) -> Result<()> {
        self.write_chunk_header(png_chunk_from_string(chunk_string), length)
    }

    /// Write the data of a chunk started with `write_chunk_header`; multiple calls are allowed.
    // C: pngwutil.c:png_write_chunk_data
    pub fn write_chunk_data(&mut self, data: &[u8]) -> Result<()> {
        // Write the data, and run the CRC over it
        if !data.is_empty() {
            self.write_data(data)?;

            // Update the CRC after writing the data, in case the user I/O routine alters it.
            self.calculate_crc(data);
        }
        Ok(())
    }

    /// Finish a chunk started with `write_chunk_header`.
    // C: pngwutil.c:png_write_chunk_end
    pub fn write_chunk_end(&mut self) -> Result<()> {
        let mut buf = [0u8; 4];

        // Inform the I/O callback that the chunk CRC is being written.  PNG_IO_CHUNK_CRC requires a single I/O
        // function call.
        self.io_state = PNG_IO_WRITING | PNG_IO_CHUNK_CRC;

        // Write the crc in a single operation
        save_uint_32(&mut buf, self.crc);

        self.write_data(&buf)
    }

    /// Write a PNG chunk all at once.
    // C: pngwutil.c:png_write_complete_chunk
    pub fn write_complete_chunk(&mut self, chunk_name: u32, data: &[u8]) -> Result<()> {
        // On 64-bit architectures 'length' may not fit in a png_uint_32.
        if data.len() > PNG_UINT_31_MAX as usize {
            return Err(self.error("length exceeds PNG maximum"));
        }

        self.write_chunk_header(chunk_name, data.len() as u32)?;
        self.write_chunk_data(data)?;
        self.write_chunk_end()
    }

    /// `png_write_chunk`: the public API form of `write_complete_chunk`.
    // C: pngwutil.c:png_write_chunk
    pub fn write_chunk(&mut self, chunk_string: &[u8], data: &[u8]) -> Result<()> {
        self.write_complete_chunk(png_chunk_from_string(chunk_string), data)
    }

    /// Size of the image to pass to `deflate_claim`; only accurate when less than 16384 bytes.
    // C: pngwutil.c:png_image_size
    pub fn image_size(&self) -> usize {
        // Only return sizes up to the maximum of a png_uint_32; do this by limiting the width and height used to
        // 15 bits.
        let h = self.height;

        if self.rowbytes < 32768 && h < 32768 {
            if self.interlaced != 0 {
                // Interlacing makes the image larger because of the replication of both the filter byte and the
                // padding to a byte boundary.
                let w = self.width;
                let pd = self.pixel_depth as usize;
                let mut cb_base: usize = 0;

                for pass in 0..=6u32 {
                    let pw = png_pass_cols(w, pass);

                    if pw > 0 {
                        cb_base = cb_base.wrapping_add(
                            (png_rowbytes(pd, pw as usize) + 1)
                                .wrapping_mul(png_pass_rows(h, pass) as usize),
                        );
                    }
                }

                cb_base
            } else {
                (self.rowbytes + 1) * h as usize
            }
        } else {
            0xffff_ffff
        }
    }

    /// Initialize the compressor for the appropriate type of compression. Returns the zlib return code (`Z_OK` on
    /// success; on failure `zstream.msg` is set).
    // C: pngwutil.c:png_deflate_claim
    pub fn deflate_claim(&mut self, owner: u32, data_size: usize) -> i32 {
        if self.zowner != 0 {
            // The message that results is "<chunk> using zstream"; this is an internal error, but is very useful for
            // debugging.  (PNG_STRING_FROM_CHUNK stores the four raw bytes.)
            let mut msg: Vec<u8> = Vec::with_capacity(24);
            msg.extend_from_slice(&owner.to_be_bytes());
            msg.extend_from_slice(b": ");
            msg.extend_from_slice(&self.zowner.to_be_bytes());
            msg.extend_from_slice(b" using zstream");
            // png_warning() takes a C string
            let msg = cstr(&msg).to_vec();

            // PNG_RELEASE_BUILD
            self.warning(msg);

            // Attempt sane error recovery
            if self.zowner == png_IDAT {
                // don't steal from IDAT
                self.zstream.msg = Some("in use by IDAT".to_string());
                return Z_STREAM_ERROR;
            }

            self.zowner = 0;
        }

        let (level, method, mut window_bits, mem_level, strategy) = if owner == png_IDAT {
            let strategy = if (self.flags & PNG_FLAG_ZLIB_CUSTOM_STRATEGY) != 0 {
                self.zlib_strategy
            } else if self.do_filter as u32 != PNG_FILTER_NONE {
                PNG_Z_DEFAULT_STRATEGY
            } else {
                PNG_Z_DEFAULT_NOFILTER_STRATEGY
            };
            (
                self.zlib_level,
                self.zlib_method,
                self.zlib_window_bits,
                self.zlib_mem_level,
                strategy,
            )
        } else {
            // PNG_WRITE_CUSTOMIZE_ZTXT_COMPRESSION_SUPPORTED
            (
                self.zlib_text_level,
                self.zlib_text_method,
                self.zlib_text_window_bits,
                self.zlib_text_mem_level,
                self.zlib_text_strategy,
            )
        };

        // Adjust 'windowBits' down if larger than 'data_size'; to stop this happening just pass 32768 as the
        // data_size parameter.  Notice that zlib requires an extra 262 bytes in the window in addition to the data to
        // be able to see the whole of the data, so if data_size+262 takes us to the next windowBits size we need to
        // fix up the value later.  (Because even though deflate needs the extra window, inflate does not!)
        if data_size <= 16384 {
            let mut half_window_size: u32 = 1u32.wrapping_shl(window_bits.wrapping_sub(1) as u32);

            while data_size + 262 <= half_window_size as usize {
                half_window_size >>= 1;
                window_bits -= 1;
            }
        }

        // Check against the previous initialized values, if any.
        if (self.flags & PNG_FLAG_ZSTREAM_INITIALIZED) != 0
            && (self.zlib_set_level != level
                || self.zlib_set_method != method
                || self.zlib_set_window_bits != window_bits
                || self.zlib_set_mem_level != mem_level
                || self.zlib_set_strategy != strategy)
        {
            let r = match self.zstream.def.take() {
                Some(d) => d.end(),
                None => Z_STREAM_ERROR,
            };
            if r != Z_OK {
                self.warning("deflateEnd failed (ignored)");
            }

            self.flags &= !PNG_FLAG_ZSTREAM_INITIALIZED;
        }

        // For safety clear out the input and output pointers (currently zlib doesn't use them on Init, but it might
        // in the future).
        self.zstream.input = Vec::new();
        self.zstream.in_pos = 0;

        // Now initialize if required, setting the new parameters, otherwise just do a simple reset to the previous
        // parameters.
        let ret: i32;
        if (self.flags & PNG_FLAG_ZSTREAM_INITIALIZED) != 0 {
            // deflateReset clears strm->msg
            self.zstream.msg = None;
            ret = match self.zstream.def.as_mut() {
                Some(d) => d.reset(),
                None => Z_STREAM_ERROR,
            };
        } else {
            // deflateInit2 clears strm->msg
            self.zstream.msg = None;
            match Deflater::new(level, method, window_bits, mem_level, strategy) {
                Ok(d) => {
                    self.zstream.def = Some(d);
                    ret = Z_OK;
                    self.flags |= PNG_FLAG_ZSTREAM_INITIALIZED;
                }
                Err(e) => ret = e,
            }
        }

        // The return code is from either deflateReset or deflateInit2; they have pretty much the same set of error
        // codes.
        if ret == Z_OK {
            self.zowner = owner;
        } else {
            self.zstream_error(ret);
        }

        ret
    }

    /// `png_free_buffer_list`: free all but the first `keep` buffers of `zbuffer_list` (0 = free the whole list,
    /// 1 = `&zbuffer_list->next`).
    // C: pngwutil.c:png_free_buffer_list
    pub fn free_buffer_list(&mut self, keep: usize) {
        self.wr.zbuffer_list.truncate(keep);
    }

    /// `png_text_compress`: compress `comp.input` (a zTXt/iTXt/iCCP payload) into `comp.output` and the buffer list.
    /// Returns the zlib return code (`Z_OK` on success).
    // C: pngwutil.c:png_text_compress
    fn text_compress(
        &mut self,
        chunk_name: u32,
        comp: &mut CompressionState<'_>,
        prefix_len: u32,
    ) -> i32 {
        // To find the length of the output it is necessary to first compress the input. The result is buffered
        // rather than using the two-pass algorithm that is used on the inflate side.
        let mut ret = self.deflate_claim(chunk_name, comp.input_len);

        if ret != Z_OK {
            return ret;
        }

        // Set up the compression buffers, we need a loop here to avoid overflowing a uInt.
        let mut end: usize = 0; // index of the list slot `*end` points at
        let mut input_len = comp.input_len; // may be zero!
        let mut ipos = 0usize;

        // zlib updates these for us: the current output block is comp.output (`cur == None`) or zbuffer_list[i]
        let mut cur: Option<usize> = None;
        let mut olen = COMP_OUTPUT_SIZE; // size of the current block
        let mut opos = 0usize; // bytes produced in the current block (avail_out = olen - opos)

        let mut output_len: u32 = (olen - opos) as u32;

        loop {
            let mut avail_in = ZLIB_IO_MAX;

            if avail_in > input_len {
                avail_in = input_len;
            }

            input_len -= avail_in;

            if olen - opos == 0 {
                // Chunk data is limited to 2^31 bytes in length, so the prefix length must be counted here.
                if output_len.wrapping_add(prefix_len) > PNG_UINT_31_MAX {
                    ret = Z_MEM_ERROR;
                    break;
                }

                // Need a new (malloc'ed) buffer, but there may be one present already.
                if end >= self.wr.zbuffer_list.len() {
                    // png_malloc_base(PNG_COMPRESSION_BUFFER_SIZE): offsetof(output) is the `next` pointer
                    let size = self.zbuffer_size;
                    let buf = match self.malloc_base(size.saturating_add(8)) {
                        Some(mut v) => {
                            v.resize(size, 0);
                            v
                        }
                        None => {
                            ret = Z_MEM_ERROR;
                            break;
                        }
                    };
                    // Link in this buffer (so that it will be freed later)
                    self.wr.zbuffer_list.push(buf);
                }

                cur = Some(end);
                olen = self.zbuffer_size.min(self.wr.zbuffer_list[end].len());
                opos = 0;
                output_len = output_len.wrapping_add(self.zbuffer_size as u32);

                // Move 'end' to the next buffer pointer.
                end += 1;
            }

            // Compress the data
            let flush = if input_len > 0 { Z_NO_FLUSH } else { Z_FINISH };
            let (r, consumed, produced) = {
                let out: &mut [u8] = match cur {
                    None => &mut comp.output[opos..olen],
                    Some(i) => &mut self.wr.zbuffer_list[i][opos..olen],
                };
                deflate_call(
                    &mut self.zstream,
                    &comp.input[ipos..ipos + avail_in],
                    out,
                    flush,
                )
            };
            ret = r;
            ipos += consumed;
            opos += produced;

            // Claw back input data that was not consumed (because avail_in is reset above every time round the loop).
            input_len += avail_in - consumed;

            if ret != Z_OK {
                break;
            }
        }

        // There may be some space left in the last output buffer. This needs to be subtracted from output_len.
        output_len = output_len.wrapping_sub((olen - opos) as u32);
        comp.output_len = output_len;

        // Now double check the output length, put in a custom message if it is too long.  Otherwise ensure the
        // z_stream::msg pointer is set to something.
        if output_len.wrapping_add(prefix_len) >= PNG_UINT_31_MAX {
            self.zstream.msg = Some("compressed data too long".to_string());
            ret = Z_MEM_ERROR;
        } else {
            self.zstream_error(ret);
        }

        // Reset zlib for another zTXt/iTXt or image data
        self.zowner = 0;

        // The only success case is Z_STREAM_END, input_len must be 0; if not this is an internal error.
        if ret == Z_STREAM_END && input_len == 0 {
            // Fix up the deflate header, if required
            optimize_cmf(&mut comp.output, comp.input_len);

            // But Z_OK is returned, not Z_STREAM_END; this allows the claim function above to return Z_STREAM_END on
            // an error (though it never does in the current versions of zlib.)
            Z_OK
        } else {
            ret
        }
    }

    /// `png_write_compressed_data_out`: ship the compressed text out via chunk writes.
    // C: pngwutil.c:png_write_compressed_data_out
    fn write_compressed_data_out(&mut self, comp: &CompressionState<'_>) -> Result<()> {
        let mut output_len = comp.output_len;
        let mut avail: u32 = COMP_OUTPUT_SIZE as u32;
        let mut next: usize = 0; // index of the next list buffer (`png_ptr->zbuffer_list` first)
                                 // `Some(i)`: the data is in zbuffer_list[i]; `None`: comp.output
        let mut src: Option<usize> = None;

        loop {
            if avail > output_len {
                avail = output_len;
            }

            match src {
                None => self.write_chunk_data(&comp.output[..avail as usize])?,
                Some(i) => {
                    let buf = std::mem::take(&mut self.wr.zbuffer_list[i]);
                    let r = self.write_chunk_data(&buf[..(avail as usize).min(buf.len())]);
                    self.wr.zbuffer_list[i] = buf;
                    r?;
                }
            }

            output_len -= avail;

            if output_len == 0 || next >= self.wr.zbuffer_list.len() {
                break;
            }

            avail = self.zbuffer_size as u32;
            src = Some(next);
            next += 1;
        }

        // This is an internal error; 'next' must have been NULL!
        if output_len > 0 {
            return Err(self.error("error writing ancillary chunked compressed data"));
        }
        Ok(())
    }

    /// Compress `input` into IDAT chunks. `flush` is `Z_NO_FLUSH` (normal incremental output), `Z_SYNC_FLUSH`
    /// (used by `png_write_flush`) or `Z_FINISH` (end of the input).
    // C: pngwutil.c:png_compress_IDAT
    pub fn compress_IDAT(&mut self, input: &[u8], flush: i32) -> Result<()> {
        if self.zowner != png_IDAT {
            // First time.   Ensure we have a temporary buffer for compression and trim the buffer list if it has
            // more than one entry to free memory.
            if self.wr.zbuffer_list.is_empty() {
                let size = self.zbuffer_size;
                // png_malloc(PNG_COMPRESSION_BUFFER_SIZE): offsetof(output) is the `next` pointer
                let buf = self.wr_alloc(size.saturating_add(8), size)?;
                self.wr.zbuffer_list.push(buf);
            } else {
                self.free_buffer_list(1);
            }

            // It is a terminal error if we can't claim the zstream.
            let isz = self.image_size();
            if self.deflate_claim(png_IDAT, isz) != Z_OK {
                let m = self.zstream.msg.clone().unwrap_or_default();
                return Err(self.error(m));
            }

            // The output state is maintained in png_ptr->zstream, so it must be initialized here after the claim.
            self.wr.zout_pos = 0;
        }

        let zsize = {
            let l0 = self.wr.zbuffer_list.first().map_or(0, |b| b.len());
            self.zbuffer_size.min(l0)
        };

        // Now loop reading and writing until all the input is consumed or an error terminates the operation.  The
        // _out values are maintained across calls to this function, but the input must be reset each time.
        let mut input_len = input.len();
        let mut ipos = 0usize;
        loop {
            // INPUT: from the row data
            let mut avail = ZLIB_IO_MAX;

            if avail > input_len {
                avail = input_len;
            }

            input_len -= avail;

            let pos = self.wr.zout_pos.min(zsize);
            let (ret, consumed, produced) = {
                let out: &mut [u8] = match self.wr.zbuffer_list.first_mut() {
                    Some(b) => &mut b[pos..zsize],
                    None => &mut [],
                };
                deflate_call(
                    &mut self.zstream,
                    &input[ipos..ipos + avail],
                    out,
                    if input_len > 0 { Z_NO_FLUSH } else { flush },
                )
            };
            ipos += consumed;
            self.wr.zout_pos = pos + produced;

            // Include as-yet unconsumed input
            input_len += avail - consumed;

            // OUTPUT: write complete IDAT chunks when avail_out drops to zero. Note that these two zstream fields
            // are preserved across the calls, therefore there is no need to set these up on entry to the loop.
            if zsize - self.wr.zout_pos == 0 {
                let size = zsize;

                // Write an IDAT containing the data then reset the buffer.  The first IDAT may need deflate header
                // optimization.
                let mut data = std::mem::take(&mut self.wr.zbuffer_list[0]);
                if (self.mode & PNG_HAVE_IDAT) == 0
                    && self.compression_type == PNG_COMPRESSION_TYPE_BASE
                {
                    let isz = self.image_size();
                    optimize_cmf(&mut data, isz);
                }

                let r = if size > 0 {
                    self.write_complete_chunk(png_IDAT, &data[..size])
                } else {
                    Ok(())
                };
                self.wr.zbuffer_list[0] = data;
                r?;
                self.mode |= PNG_HAVE_IDAT;

                self.wr.zout_pos = 0;

                // For SYNC_FLUSH or FINISH it is essential to keep calling zlib with the same flush parameter until
                // it has finished output, for NO_FLUSH it doesn't matter.
                if ret == Z_OK && flush != Z_NO_FLUSH {
                    continue;
                }
            }

            // The order of these checks doesn't matter much; it just affects which possible error might be detected
            // if multiple things go wrong at once.
            if ret == Z_OK {
                // most likely return code!
                // If all the input has been consumed then just return.  If Z_FINISH was used as the flush parameter
                // something has gone wrong if we get here.
                if input_len == 0 {
                    if flush == Z_FINISH {
                        return Err(self.error("Z_OK on Z_FINISH with output space"));
                    }

                    return Ok(());
                }
            } else if ret == Z_STREAM_END && flush == Z_FINISH {
                // This is the end of the IDAT data; any pending output must be flushed.  For small PNG files we may
                // still be at the beginning.
                let size = self.wr.zout_pos; // zbuffer_size - avail_out

                let mut data = std::mem::take(&mut self.wr.zbuffer_list[0]);
                if (self.mode & PNG_HAVE_IDAT) == 0
                    && self.compression_type == PNG_COMPRESSION_TYPE_BASE
                {
                    let isz = self.image_size();
                    optimize_cmf(&mut data, isz);
                }

                let r = if size > 0 {
                    self.write_complete_chunk(png_IDAT, &data[..size])
                } else {
                    Ok(())
                };
                self.wr.zbuffer_list[0] = data;
                r?;
                self.wr.zout_pos = zsize; // avail_out = 0
                self.mode |= PNG_HAVE_IDAT | PNG_AFTER_IDAT;

                self.zowner = 0; // Release the stream
                return Ok(());
            } else {
                // This is an error condition.
                self.zstream_error(ret);
                let m = self.zstream.msg.clone().unwrap_or_default();
                return Err(self.error(m));
            }
        }
    }

    /// `png_malloc` + our own sizing: allocate a zeroed buffer of `len` bytes, failing (`"Out of memory"`) exactly
    /// when `png_malloc(limit_size)` would.
    fn wr_alloc(&mut self, limit_size: usize, len: usize) -> Result<Vec<u8>> {
        let mut v = self.calloc(limit_size)?;
        v.resize(len, 0);
        Ok(v)
    }

    /// `png_check_keyword` into an 82 byte buffer (the C callers use `new_key[80..82]` for compression bytes).
    fn check_kw(&mut self, key: &[u8]) -> (u32, [u8; 82]) {
        let mut nk = [0u8; 80];
        let len = self.check_keyword(Some(key), &mut nk);
        let mut out = [0u8; 82];
        out[..80].copy_from_slice(&nk);
        (len, out)
    }

    /// Write the IHDR chunk, and update the png_struct with the necessary information.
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
        let mut buf = [0u8; 13]; // Buffer to store the IHDR info
        let mut compression_type = compression_type;
        let mut filter_type = filter_type;
        let mut interlace_type = interlace_type;

        // Check that we have valid input data from the application info
        match color_type as i64 {
            c if c == PNG_COLOR_TYPE_GRAY as i64 => match bit_depth {
                1 | 2 | 4 | 8 | 16 => self.channels = 1,
                _ => return Err(self.error("Invalid bit depth for grayscale image")),
            },

            c if c == PNG_COLOR_TYPE_RGB as i64 => {
                if bit_depth != 8 && bit_depth != 16 {
                    return Err(self.error("Invalid bit depth for RGB image"));
                }
                self.channels = 3;
            }

            c if c == PNG_COLOR_TYPE_PALETTE as i64 => match bit_depth {
                1 | 2 | 4 | 8 => self.channels = 1,
                _ => return Err(self.error("Invalid bit depth for paletted image")),
            },

            c if c == PNG_COLOR_TYPE_GRAY_ALPHA as i64 => {
                if bit_depth != 8 && bit_depth != 16 {
                    return Err(self.error("Invalid bit depth for grayscale+alpha image"));
                }
                self.channels = 2;
            }

            c if c == PNG_COLOR_TYPE_RGB_ALPHA as i64 => {
                if bit_depth != 8 && bit_depth != 16 {
                    return Err(self.error("Invalid bit depth for RGBA image"));
                }
                self.channels = 4;
            }

            _ => return Err(self.error("Invalid image color type specified")),
        }

        if compression_type != PNG_COMPRESSION_TYPE_BASE as i32 {
            self.warning("Invalid compression type specified");
            compression_type = PNG_COMPRESSION_TYPE_BASE as i32;
        }

        // Write filter_method 64 (intrapixel differencing) only if
        // 1. Libpng was compiled with PNG_MNG_FEATURES_SUPPORTED and
        // 2. Libpng did not write a PNG signature (this filter_method is only used in PNG datastreams that are
        //    embedded in MNG datastreams) and
        // 3. The application called png_permit_mng_features with a mask that included PNG_FLAG_MNG_FILTER_64 and
        // 4. The filter_method is 64 and
        // 5. The color_type is RGB or RGBA
        if !((self.mng_features_permitted & PNG_FLAG_MNG_FILTER_64 as u32) != 0
            && (self.mode & PNG_HAVE_PNG_SIGNATURE) == 0
            && (color_type == PNG_COLOR_TYPE_RGB as i32
                || color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32)
            && (filter_type == PNG_INTRAPIXEL_DIFFERENCING as i32))
            && filter_type != PNG_FILTER_TYPE_BASE as i32
        {
            self.warning("Invalid filter type specified");
            filter_type = PNG_FILTER_TYPE_BASE as i32;
        }

        if interlace_type != PNG_INTERLACE_NONE && interlace_type != PNG_INTERLACE_ADAM7 {
            self.warning("Invalid interlace type specified");
            interlace_type = PNG_INTERLACE_ADAM7;
        }

        // Save the relevant information
        self.bit_depth = bit_depth as u8;
        self.color_type = color_type as u8;
        self.interlaced = interlace_type as u8;
        self.filter_type = filter_type as u8;
        self.compression_type = compression_type as u8;
        self.width = width;
        self.height = height;

        self.pixel_depth = (bit_depth as i32).wrapping_mul(self.channels as i32) as u8;
        self.rowbytes = png_rowbytes(self.pixel_depth as usize, width as usize);
        // Set the usr info, so any transformations can modify it
        self.usr_width = self.width;
        self.usr_bit_depth = self.bit_depth;
        self.usr_channels = self.channels;

        // Pack the header information into the buffer
        save_uint_32(&mut buf[0..], width);
        save_uint_32(&mut buf[4..], height);
        buf[8] = bit_depth as u8;
        buf[9] = color_type as u8;
        buf[10] = compression_type as u8;
        buf[11] = filter_type as u8;
        buf[12] = interlace_type as u8;

        // Write the chunk
        self.write_complete_chunk(png_IHDR, &buf)?;

        if self.do_filter as u32 == PNG_NO_FILTERS {
            if self.color_type == PNG_COLOR_TYPE_PALETTE || self.bit_depth < 8 {
                self.do_filter = PNG_FILTER_NONE as u8;
            } else {
                self.do_filter = PNG_ALL_FILTERS as u8;
            }
        }

        self.mode = PNG_HAVE_IHDR; // not READY_FOR_ZTXT
        Ok(())
    }

    /// Write the palette.
    // C: pngwutil.c:png_write_PLTE
    pub fn write_PLTE(&mut self, palette: &[Color], num_pal: u32) -> Result<()> {
        let max_palette_length: u32 = if self.color_type == PNG_COLOR_TYPE_PALETTE {
            1u32.wrapping_shl(self.bit_depth as u32)
        } else {
            PNG_MAX_PALETTE_LENGTH
        };

        if ((self.mng_features_permitted & PNG_FLAG_MNG_EMPTY_PLTE as u32) == 0 && num_pal == 0)
            || num_pal > max_palette_length
        {
            if self.color_type == PNG_COLOR_TYPE_PALETTE {
                return Err(self.error("Invalid number of colors in palette"));
            } else {
                self.warning("Invalid number of colors in palette");
                return Ok(());
            }
        }

        if (self.color_type & PNG_COLOR_MASK_COLOR) == 0 {
            self.warning("Ignoring request to write a PLTE chunk in grayscale PNG");

            return Ok(());
        }

        self.num_palette = num_pal as u16;

        self.write_chunk_header(png_PLTE, num_pal.wrapping_mul(3))?;

        for i in 0..num_pal as usize {
            // palette entries missing from `palette` (C would read out of bounds) are written as black
            let p = palette.get(i).copied().unwrap_or_default();
            let buf = [p.red, p.green, p.blue];
            self.write_chunk_data(&buf)?;
        }

        self.write_chunk_end()?;
        self.mode |= PNG_HAVE_PLTE;
        Ok(())
    }

    /// Write an IEND chunk
    // C: pngwutil.c:png_write_IEND
    pub fn write_IEND(&mut self) -> Result<()> {
        self.write_complete_chunk(png_IEND, &[])?;
        self.mode |= PNG_HAVE_IEND;
        Ok(())
    }

    /// Write a gAMA chunk
    // C: pngwutil.c:png_write_gAMA_fixed
    pub fn write_gAMA_fixed(&mut self, file_gamma: i32) -> Result<()> {
        let mut buf = [0u8; 4];

        // file_gamma is saved in 1/100,000ths
        save_uint_32(&mut buf, file_gamma as u32);
        self.write_complete_chunk(png_gAMA, &buf)
    }

    /// Write a sRGB chunk
    // C: pngwutil.c:png_write_sRGB
    pub fn write_sRGB(&mut self, srgb_intent: i32) -> Result<()> {
        if srgb_intent >= PNG_sRGB_INTENT_LAST {
            self.warning("Invalid sRGB rendering intent specified");
        }

        let buf = [srgb_intent as u8];
        self.write_complete_chunk(png_sRGB, &buf)
    }

    /// Write an iCCP chunk. `profile` is the C `profile` pointer (`None` = NULL), `profile_len` the C `profile_len`.
    // C: pngwutil.c:png_write_iCCP
    pub fn write_iCCP(
        &mut self,
        name: &[u8],
        profile: Option<&[u8]>,
        profile_len: u32,
    ) -> Result<()> {
        // These are all internal problems: the profile should have been checked before when it was stored.
        let profile = match profile {
            Some(p) => p,
            None => return Err(self.error("No profile for iCCP chunk")), // internal error
        };

        if profile_len < 132 {
            return Err(self.error("ICC profile too short"));
        }

        // (the C reads profile_len bytes; a shorter slice cannot be read safely)
        if profile.len() < profile_len as usize {
            return Err(self.error("ICC profile too short"));
        }

        if get_uint_32(profile) != profile_len {
            return Err(self.error("Incorrect data in iCCP"));
        }

        let temp: u32 = profile[8] as u32;
        if temp > 3 && (profile_len & 0x03) != 0 {
            return Err(self.error("ICC profile length invalid (not a multiple of 4)"));
        }

        {
            let embedded_profile_len = get_uint_32(profile);

            if profile_len != embedded_profile_len {
                return Err(self.error("Profile length does not match profile"));
            }
        }

        // 1 byte for the compression byte
        let (mut name_len, mut new_name) = self.check_kw(name);

        if name_len == 0 {
            return Err(self.error("iCCP: invalid keyword"));
        }

        name_len += 1;
        new_name[name_len as usize] = PNG_COMPRESSION_TYPE_BASE;

        // Make sure we include the NULL after the name and the compression type
        name_len += 1;

        let mut comp = text_compress_init(&profile[..profile_len as usize], profile_len as usize);

        // Allow for keyword terminator and compression byte
        if self.text_compress(png_iCCP, &mut comp, name_len) != Z_OK {
            let m = self.zstream.msg.clone().unwrap_or_default();
            return Err(self.error(m));
        }

        self.write_chunk_header(png_iCCP, name_len.wrapping_add(comp.output_len))?;

        self.write_chunk_data(&new_name[..name_len as usize])?;

        self.write_compressed_data_out(&comp)?;

        self.write_chunk_end()
    }

    /// Write a sPLT chunk
    // C: pngwutil.c:png_write_sPLT
    pub fn write_sPLT(&mut self, spalette: &SPlt) -> Result<()> {
        let entry_size: usize = if spalette.depth == 8 { 6 } else { 10 };
        let palette_size: usize = entry_size.wrapping_mul(spalette.entries.len());
        let mut entrybuf = [0u8; 10];

        let mut nk = [0u8; 80];
        let name_len = self.check_keyword(Some(&spalette.name), &mut nk);

        if name_len == 0 {
            return Err(self.error("sPLT: invalid keyword"));
        }

        // Make sure we include the NULL after the name
        self.write_chunk_header(
            png_sPLT,
            (name_len as usize)
                .wrapping_add(2)
                .wrapping_add(palette_size) as u32,
        )?;

        self.write_chunk_data(&nk[..name_len as usize + 1])?;

        self.write_chunk_data(&[spalette.depth])?;

        // Loop through each palette entry, writing appropriately
        for ep in spalette.entries.iter() {
            if spalette.depth == 8 {
                entrybuf[0] = ep.red as u8;
                entrybuf[1] = ep.green as u8;
                entrybuf[2] = ep.blue as u8;
                entrybuf[3] = ep.alpha as u8;
                save_uint_16(&mut entrybuf[4..], ep.frequency as u32);
            } else {
                save_uint_16(&mut entrybuf[0..], ep.red as u32);
                save_uint_16(&mut entrybuf[2..], ep.green as u32);
                save_uint_16(&mut entrybuf[4..], ep.blue as u32);
                save_uint_16(&mut entrybuf[6..], ep.alpha as u32);
                save_uint_16(&mut entrybuf[8..], ep.frequency as u32);
            }

            self.write_chunk_data(&entrybuf[..entry_size])?;
        }

        self.write_chunk_end()
    }

    /// Write the sBIT chunk
    // C: pngwutil.c:png_write_sBIT
    pub fn write_sBIT(&mut self, sbit: &Color8, color_type: i32) -> Result<()> {
        let mut buf = [0u8; 4];
        let mut size: usize;

        // Make sure we don't depend upon the order of PNG_COLOR_8
        if (color_type & PNG_COLOR_MASK_COLOR as i32) != 0 {
            let maxbits: u8 = if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
                8
            } else {
                self.usr_bit_depth
            };

            if sbit.red == 0
                || sbit.red > maxbits
                || sbit.green == 0
                || sbit.green > maxbits
                || sbit.blue == 0
                || sbit.blue > maxbits
            {
                self.warning("Invalid sBIT depth specified");
                return Ok(());
            }

            buf[0] = sbit.red;
            buf[1] = sbit.green;
            buf[2] = sbit.blue;
            size = 3;
        } else {
            if sbit.gray == 0 || sbit.gray > self.usr_bit_depth {
                self.warning("Invalid sBIT depth specified");
                return Ok(());
            }

            buf[0] = sbit.gray;
            size = 1;
        }

        if (color_type & PNG_COLOR_MASK_ALPHA as i32) != 0 {
            if sbit.alpha == 0 || sbit.alpha > self.usr_bit_depth {
                self.warning("Invalid sBIT depth specified");
                return Ok(());
            }

            buf[size] = sbit.alpha;
            size += 1;
        }

        self.write_complete_chunk(png_sBIT, &buf[..size])
    }

    /// Write the cHRM chunk
    // C: pngwutil.c:png_write_cHRM_fixed
    pub fn write_cHRM_fixed(&mut self, xy: &Xy) -> Result<()> {
        let mut buf = [0u8; 32];

        // Each value is saved in 1/100,000ths
        save_int_32(&mut buf[0..], xy.whitex);
        save_int_32(&mut buf[4..], xy.whitey);

        save_int_32(&mut buf[8..], xy.redx);
        save_int_32(&mut buf[12..], xy.redy);

        save_int_32(&mut buf[16..], xy.greenx);
        save_int_32(&mut buf[20..], xy.greeny);

        save_int_32(&mut buf[24..], xy.bluex);
        save_int_32(&mut buf[28..], xy.bluey);

        self.write_complete_chunk(png_cHRM, &buf)
    }

    /// Write the tRNS chunk
    // C: pngwutil.c:png_write_tRNS
    pub fn write_tRNS(
        &mut self,
        trans_alpha: &[u8],
        tran: &Color16,
        num_trans: i32,
        color_type: i32,
    ) -> Result<()> {
        let mut buf = [0u8; 6];

        if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
            if num_trans <= 0 || num_trans > self.num_palette as i32 {
                self.app_warning("Invalid number of transparent colors specified")?;
                return Ok(());
            }

            // Write the chunk out as it is (a shorter `trans_alpha` than `num_trans` is clamped; the C would read
            // out of bounds)
            if trans_alpha.is_empty() {
                // trans_alpha == NULL with num_trans > 0 (png_set_tRNS(NULL alpha, n, &color) on a palette image):
                // the C png_write_complete_chunk writes the header with length num_trans, skips the NULL data and
                // writes the CRC of the chunk name alone, i.e. a (malformed) chunk missing its data. Bit-identical
                // output requires doing exactly that (found by difftest-write: trns-color on palette images).
                self.write_chunk_header(png_tRNS, num_trans as u32)?;
                return self.write_chunk_end();
            }
            let n = (num_trans as usize).min(trans_alpha.len());
            self.write_complete_chunk(png_tRNS, &trans_alpha[..n])
        } else if color_type == PNG_COLOR_TYPE_GRAY as i32 {
            // One 16-bit value
            if tran.gray as i32 >= (1i32.wrapping_shl(self.bit_depth as u32)) {
                self.app_warning(
                    "Ignoring attempt to write tRNS chunk out-of-range for bit_depth",
                )?;

                return Ok(());
            }

            save_uint_16(&mut buf, tran.gray as u32);
            self.write_complete_chunk(png_tRNS, &buf[..2])
        } else if color_type == PNG_COLOR_TYPE_RGB as i32 {
            // Three 16-bit values
            save_uint_16(&mut buf[0..], tran.red as u32);
            save_uint_16(&mut buf[2..], tran.green as u32);
            save_uint_16(&mut buf[4..], tran.blue as u32);
            if self.bit_depth == 8 && (buf[0] | buf[2] | buf[4]) != 0 {
                self.app_warning(
                    "Ignoring attempt to write 16-bit tRNS chunk when bit_depth is 8",
                )?;
                return Ok(());
            }

            self.write_complete_chunk(png_tRNS, &buf)
        } else {
            self.app_warning("Can't write tRNS with an alpha channel")?;
            Ok(())
        }
    }

    /// Write the background chunk
    // C: pngwutil.c:png_write_bKGD
    pub fn write_bKGD(&mut self, back: &Color16, color_type: i32) -> Result<()> {
        let mut buf = [0u8; 6];

        if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
            if (self.num_palette != 0
                || (self.mng_features_permitted & PNG_FLAG_MNG_EMPTY_PLTE as u32) == 0)
                && back.index as u16 >= self.num_palette
            {
                self.warning("Invalid background palette index");
                return Ok(());
            }

            buf[0] = back.index;
            self.write_complete_chunk(png_bKGD, &buf[..1])
        } else if (color_type & PNG_COLOR_MASK_COLOR as i32) != 0 {
            save_uint_16(&mut buf[0..], back.red as u32);
            save_uint_16(&mut buf[2..], back.green as u32);
            save_uint_16(&mut buf[4..], back.blue as u32);
            if self.bit_depth == 8 && (buf[0] | buf[2] | buf[4]) != 0 {
                self.warning("Ignoring attempt to write 16-bit bKGD chunk when bit_depth is 8");

                return Ok(());
            }

            self.write_complete_chunk(png_bKGD, &buf)
        } else {
            if back.gray as i32 >= (1i32.wrapping_shl(self.bit_depth as u32)) {
                self.warning("Ignoring attempt to write bKGD chunk out-of-range for bit_depth");

                return Ok(());
            }

            save_uint_16(&mut buf, back.gray as u32);
            self.write_complete_chunk(png_bKGD, &buf[..2])
        }
    }

    /// Write the cICP data
    // C: pngwutil.c:png_write_cICP
    pub fn write_cICP(
        &mut self,
        colour_primaries: u8,
        transfer_function: u8,
        matrix_coefficients: u8,
        video_full_range_flag: u8,
    ) -> Result<()> {
        self.write_chunk_header(png_cICP, 4)?;

        let buf = [
            colour_primaries,
            transfer_function,
            matrix_coefficients,
            video_full_range_flag,
        ];
        self.write_chunk_data(&buf)?;

        self.write_chunk_end()
    }

    // C: pngwutil.c:png_write_cLLI_fixed
    pub fn write_cLLI_fixed(&mut self, max_cll: u32, max_fall: u32) -> Result<()> {
        let mut buf = [0u8; 8];

        save_uint_32(&mut buf[0..], max_cll);
        save_uint_32(&mut buf[4..], max_fall);

        self.write_complete_chunk(png_cLLI, &buf)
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
        let mut buf = [0u8; 24];

        save_uint_16(&mut buf[0..], red_x as u32);
        save_uint_16(&mut buf[2..], red_y as u32);
        save_uint_16(&mut buf[4..], green_x as u32);
        save_uint_16(&mut buf[6..], green_y as u32);
        save_uint_16(&mut buf[8..], blue_x as u32);
        save_uint_16(&mut buf[10..], blue_y as u32);
        save_uint_16(&mut buf[12..], white_x as u32);
        save_uint_16(&mut buf[14..], white_y as u32);
        save_uint_32(&mut buf[16..], max_dl);
        save_uint_32(&mut buf[20..], min_dl);

        self.write_complete_chunk(png_mDCV, &buf)
    }

    /// Write the Exif data (one byte per `write_chunk_data` call, like the C)
    // C: pngwutil.c:png_write_eXIf
    pub fn write_eXIf(&mut self, exif: &[u8], num_exif: i32) -> Result<()> {
        self.write_chunk_header(png_eXIf, num_exif as u32)?;

        for i in 0..num_exif.max(0) as usize {
            // a shorter `exif` than `num_exif` is padded with zero bytes (the C would read out of bounds)
            let buf = [exif.get(i).copied().unwrap_or(0)];
            self.write_chunk_data(&buf)?;
        }

        self.write_chunk_end()
    }

    /// Write the histogram
    // C: pngwutil.c:png_write_hIST
    pub fn write_hIST(&mut self, hist: &[u16], num_hist: i32) -> Result<()> {
        let mut buf = [0u8; 3];

        if num_hist > self.num_palette as i32 {
            self.warning("Invalid number of histogram entries specified");
            return Ok(());
        }

        self.write_chunk_header(png_hIST, (num_hist as u32).wrapping_mul(2))?;

        for i in 0..num_hist.max(0) as usize {
            save_uint_16(&mut buf, hist.get(i).copied().unwrap_or(0) as u32);
            self.write_chunk_data(&buf[..2])?;
        }

        self.write_chunk_end()
    }

    /// Write a tEXt chunk. `text_len` is ignored (the C recomputes it with `strlen`).
    // C: pngwutil.c:png_write_tEXt
    pub fn write_tEXt(&mut self, key: &[u8], text: Option<&[u8]>, text_len: usize) -> Result<()> {
        let _ = text_len;
        let mut nk = [0u8; 80];
        let key_len = self.check_keyword(Some(key), &mut nk);

        if key_len == 0 {
            return Err(self.error("tEXt: invalid keyword"));
        }

        let text: &[u8] = match text {
            Some(t) if !t.is_empty() && t[0] != 0 => cstr(t),
            _ => &[],
        };
        let text_len = text.len();

        if text_len > (PNG_UINT_31_MAX - (key_len + 1)) as usize {
            return Err(self.error("tEXt: text too long"));
        }

        // Make sure we include the 0 after the key
        self.write_chunk_header(png_tEXt, (key_len as usize + text_len + 1) as u32)?;
        // We leave it to the application to meet PNG-1.0 requirements on the contents of the text.
        self.write_chunk_data(&nk[..key_len as usize + 1])?;

        if text_len != 0 {
            self.write_chunk_data(text)?;
        }

        self.write_chunk_end()
    }

    /// Write a compressed text chunk
    // C: pngwutil.c:png_write_zTXt
    pub fn write_zTXt(&mut self, key: &[u8], text: Option<&[u8]>, compression: i32) -> Result<()> {
        if compression == PNG_TEXT_COMPRESSION_NONE {
            return self.write_tEXt(key, text, 0);
        }

        if compression != PNG_TEXT_COMPRESSION_zTXt {
            return Err(self.error("zTXt: invalid compression type"));
        }

        let (mut key_len, mut new_key) = self.check_kw(key);

        if key_len == 0 {
            return Err(self.error("zTXt: invalid keyword"));
        }

        // Add the compression method and 1 for the keyword separator.
        key_len += 1;
        new_key[key_len as usize] = PNG_COMPRESSION_TYPE_BASE;
        key_len += 1;

        // Compute the compressed data; do it now for the length
        let text: &[u8] = match text {
            Some(t) => cstr(t),
            None => &[],
        };
        let mut comp = text_compress_init(text, text.len());

        if self.text_compress(png_zTXt, &mut comp, key_len) != Z_OK {
            let m = self.zstream.msg.clone().unwrap_or_default();
            return Err(self.error(m));
        }

        // Write start of chunk
        self.write_chunk_header(png_zTXt, key_len.wrapping_add(comp.output_len))?;

        // Write key
        self.write_chunk_data(&new_key[..key_len as usize])?;

        // Write the compressed data
        self.write_compressed_data_out(&comp)?;

        // Close the chunk
        self.write_chunk_end()
    }

    /// Write an iTXt chunk
    // C: pngwutil.c:png_write_iTXt
    pub fn write_iTXt(
        &mut self,
        compression: i32,
        key: &[u8],
        lang: Option<&[u8]>,
        lang_key: Option<&[u8]>,
        text: Option<&[u8]>,
    ) -> Result<()> {
        let (mut key_len, mut new_key) = self.check_kw(key);
        let compression: i32 = compression;

        if key_len == 0 {
            return Err(self.error("iTXt: invalid keyword"));
        }

        // Set the compression flag
        let compression: i32 = match compression {
            PNG_ITXT_COMPRESSION_NONE | PNG_TEXT_COMPRESSION_NONE => {
                key_len += 1;
                new_key[key_len as usize] = 0; // no compression
                0
            }

            PNG_TEXT_COMPRESSION_zTXt | PNG_ITXT_COMPRESSION_zTXt => {
                key_len += 1;
                new_key[key_len as usize] = 1; // compressed
                1
            }

            _ => return Err(self.error("iTXt: invalid compression")),
        };

        key_len += 1;
        new_key[key_len as usize] = PNG_COMPRESSION_TYPE_BASE;
        key_len += 1; // for the keyword separator

        // We leave it to the application to meet PNG-1.0 requirements on the contents of the text.  ISO PNG,
        // however, specifies that the text is UTF-8 and this really doesn't require any checking.
        let lang = cstr(lang.unwrap_or(b"")); // empty language is valid
        let lang_len: usize = lang.len() + 1;
        let lang_key = cstr(lang_key.unwrap_or(b"")); // may be empty
        let lang_key_len: usize = lang_key.len() + 1;
        let text = cstr(text.unwrap_or(b"")); // may be empty

        let mut prefix_len: u32 = key_len;
        if lang_len > (PNG_UINT_31_MAX - prefix_len) as usize {
            prefix_len = PNG_UINT_31_MAX;
        } else {
            prefix_len = (prefix_len as usize + lang_len) as u32;
        }

        if lang_key_len > (PNG_UINT_31_MAX - prefix_len) as usize {
            prefix_len = PNG_UINT_31_MAX;
        } else {
            prefix_len = (prefix_len as usize + lang_key_len) as u32;
        }

        let mut comp = text_compress_init(text, text.len());

        if compression != 0 {
            if self.text_compress(png_iTXt, &mut comp, prefix_len) != Z_OK {
                let m = self.zstream.msg.clone().unwrap_or_default();
                return Err(self.error(m));
            }
        } else {
            if comp.input_len > (PNG_UINT_31_MAX - prefix_len) as usize {
                return Err(self.error("iTXt: uncompressed text too long"));
            }

            // So the string will fit in a chunk:
            comp.output_len = comp.input_len as u32;
        }

        self.write_chunk_header(png_iTXt, comp.output_len.wrapping_add(prefix_len))?;

        self.write_chunk_data(&new_key[..key_len as usize])?;

        // lang and lang_key are written with their NUL terminators
        let mut buf = Vec::with_capacity(lang_len);
        buf.extend_from_slice(lang);
        buf.push(0);
        self.write_chunk_data(&buf)?;

        buf.clear();
        buf.extend_from_slice(lang_key);
        buf.push(0);
        self.write_chunk_data(&buf)?;

        if compression != 0 {
            self.write_compressed_data_out(&comp)?;
        } else {
            self.write_chunk_data(&text[..comp.output_len as usize])?;
        }

        self.write_chunk_end()
    }

    /// Write the oFFs chunk
    // C: pngwutil.c:png_write_oFFs
    pub fn write_oFFs(&mut self, x_offset: i32, y_offset: i32, unit_type: i32) -> Result<()> {
        let mut buf = [0u8; 9];

        if unit_type >= PNG_OFFSET_LAST as i32 {
            self.warning("Unrecognized unit type for oFFs chunk");
        }

        save_int_32(&mut buf[0..], x_offset);
        save_int_32(&mut buf[4..], y_offset);
        buf[8] = unit_type as u8;

        self.write_complete_chunk(png_oFFs, &buf)
    }

    /// Write the pCAL chunk (described in the PNG extensions document)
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
        let mut buf = [0u8; 10];

        if type_ >= PNG_EQUATION_LAST as i32 {
            return Err(self.error("Unrecognized equation type for pCAL chunk"));
        }

        let mut np = [0u8; 80];
        let mut purpose_len = self.check_keyword(Some(purpose), &mut np);

        if purpose_len == 0 {
            return Err(self.error("pCAL: invalid keyword"));
        }

        purpose_len += 1; // terminator

        let units = cstr(units);
        let units_len: usize = units.len() + if nparams == 0 { 0 } else { 1 };
        let mut total_len: usize = purpose_len as usize + units_len + 10;

        // params_len = png_malloc(nparams * sizeof (size_t))
        self.malloc((nparams as i64 as usize).wrapping_mul(8))?;

        // Find the length of each parameter, making sure we don't count the null terminator for the last parameter.
        let mut params_len: Vec<usize> = Vec::new();
        let mut i = 0i32;
        while i < nparams {
            let p = cstr(params.get(i as usize).map_or(&[][..], |v| &v[..]));
            let pl = p.len() + if i == nparams - 1 { 0 } else { 1 };
            params_len.push(pl);
            total_len += pl;
            i += 1;
        }

        self.write_chunk_header(png_pCAL, total_len as u32)?;
        self.write_chunk_data(&np[..purpose_len as usize])?;
        save_int_32(&mut buf[0..], x0);
        save_int_32(&mut buf[4..], x1);
        buf[8] = type_ as u8;
        buf[9] = nparams as u8;
        self.write_chunk_data(&buf)?;
        let mut ubuf = units.to_vec();
        ubuf.resize(units_len, 0);
        self.write_chunk_data(&ubuf)?;

        for (i, &pl) in params_len.iter().enumerate() {
            // `params[i]` including its terminator when it is not the last parameter
            let mut pbuf = cstr(params.get(i).map_or(&[][..], |v| &v[..])).to_vec();
            pbuf.resize(pl, 0);
            self.write_chunk_data(&pbuf)?;
        }

        self.write_chunk_end()
    }

    /// Write the sCAL chunk
    // C: pngwutil.c:png_write_sCAL_s
    pub fn write_sCAL_s(&mut self, unit: i32, width: &[u8], height: &[u8]) -> Result<()> {
        let mut buf = [0u8; 64];

        let width = cstr(width);
        let height = cstr(height);
        let wlen = width.len();
        let hlen = height.len();
        let total_len = wlen + hlen + 2;

        if total_len > 64 {
            self.warning("Can't write sCAL (buffer too small)");
            return Ok(());
        }

        buf[0] = unit as u8;
        buf[1..1 + wlen].copy_from_slice(width); // the '\0' after the width is already 0
        buf[wlen + 2..wlen + 2 + hlen].copy_from_slice(height); // Do NOT append the '\0' here

        self.write_complete_chunk(png_sCAL, &buf[..total_len])
    }

    /// Write the pHYs chunk
    // C: pngwutil.c:png_write_pHYs
    pub fn write_pHYs(
        &mut self,
        x_pixels_per_unit: u32,
        y_pixels_per_unit: u32,
        unit_type: i32,
    ) -> Result<()> {
        let mut buf = [0u8; 9];

        if unit_type >= PNG_RESOLUTION_LAST as i32 {
            self.warning("Unrecognized unit type for pHYs chunk");
        }

        save_uint_32(&mut buf[0..], x_pixels_per_unit);
        save_uint_32(&mut buf[4..], y_pixels_per_unit);
        buf[8] = unit_type as u8;

        self.write_complete_chunk(png_pHYs, &buf)
    }

    /// Write the tIME chunk.
    // C: pngwutil.c:png_write_tIME
    pub fn write_tIME(&mut self, mod_time: &Time) -> Result<()> {
        let mut buf = [0u8; 7];

        if mod_time.month > 12
            || mod_time.month < 1
            || mod_time.day > 31
            || mod_time.day < 1
            || mod_time.hour > 23
            || mod_time.second > 60
        {
            self.warning("Invalid time specified for tIME chunk");
            return Ok(());
        }

        save_uint_16(&mut buf[0..], mod_time.year as u32);
        buf[2] = mod_time.month;
        buf[3] = mod_time.day;
        buf[4] = mod_time.hour;
        buf[5] = mod_time.minute;
        buf[6] = mod_time.second;

        self.write_complete_chunk(png_tIME, &buf)
    }

    /// Initializes the row writing capability of libpng: allocates `row_buf` (`big_row_buf[ROW_OFF..]`), `prev_row`
    /// (`big_prev_row[ROW_OFF..]`), `try_row`, `tst_row`, and sets up the interlace state.
    // C: pngwutil.c:png_write_start_row
    pub fn write_start_row(&mut self) -> Result<()> {
        let usr_pixel_depth: i32 = self.usr_channels as i32 * self.usr_bit_depth as i32;
        let buf_size: usize = png_rowbytes(usr_pixel_depth as usize, self.width as usize) + 1;

        // 1.5.6: added to allow checking in the row write code.
        self.transformed_pixel_depth = self.pixel_depth;
        self.maximum_pixel_depth = usr_pixel_depth as u8;

        // Set up row buffer: row_buf[0] is the filter byte (PNG_FILTER_VALUE_NONE == 0 == the zero fill)
        self.big_row_buf = self.wr_alloc(buf_size, ROW_OFF + buf_size)?;
        self.big_row_buf[ROW_OFF] = PNG_FILTER_VALUE_NONE;

        let mut filters: u8 = self.do_filter;

        if self.height == 1 {
            filters &= 0xff & !((PNG_FILTER_UP | PNG_FILTER_AVG | PNG_FILTER_PAETH) as u8);
        }

        if self.width == 1 {
            filters &= 0xff & !((PNG_FILTER_SUB | PNG_FILTER_AVG | PNG_FILTER_PAETH) as u8);
        }

        if filters == 0 {
            filters = PNG_FILTER_NONE as u8;
        }

        self.do_filter = filters;
        let filters = filters as u32;

        if (filters & (PNG_FILTER_SUB | PNG_FILTER_UP | PNG_FILTER_AVG | PNG_FILTER_PAETH)) != 0
            && self.try_row.is_empty()
        {
            let mut num_filters = 0;

            self.try_row = self.wr_alloc(buf_size, buf_size)?;

            if filters & PNG_FILTER_SUB != 0 {
                num_filters += 1;
            }

            if filters & PNG_FILTER_UP != 0 {
                num_filters += 1;
            }

            if filters & PNG_FILTER_AVG != 0 {
                num_filters += 1;
            }

            if filters & PNG_FILTER_PAETH != 0 {
                num_filters += 1;
            }

            if num_filters > 1 {
                self.tst_row = self.wr_alloc(buf_size, buf_size)?;
            }
        }

        // We only need to keep the previous row if we are using one of the following filters.
        if (filters & (PNG_FILTER_AVG | PNG_FILTER_UP | PNG_FILTER_PAETH)) != 0 {
            self.big_prev_row = self.wr_alloc(buf_size, ROW_OFF + buf_size)?;
        }

        // If interlaced, we need to set up width and height of pass
        if self.interlaced != 0 {
            if (self.transformations & PNG_INTERLACE) == 0 {
                self.num_rows = self
                    .height
                    .wrapping_add(PNG_PASS_YINC[0] as u32)
                    .wrapping_sub(1)
                    .wrapping_sub(PNG_PASS_YSTART[0] as u32)
                    / PNG_PASS_YINC[0] as u32;

                self.usr_width = self
                    .width
                    .wrapping_add(PNG_PASS_INC[0] as u32)
                    .wrapping_sub(1)
                    .wrapping_sub(PNG_PASS_START[0] as u32)
                    / PNG_PASS_INC[0] as u32;
            } else {
                self.num_rows = self.height;
                self.usr_width = self.width;
            }
        } else {
            self.num_rows = self.height;
            self.usr_width = self.width;
        }
        Ok(())
    }

    /// Internal use only.  Called when finished processing a row of data.
    // C: pngwutil.c:png_write_finish_row
    pub fn write_finish_row(&mut self) -> Result<()> {
        // Next row
        self.row_number = self.row_number.wrapping_add(1);

        // See if we are done
        if self.row_number < self.num_rows {
            return Ok(());
        }

        // If interlaced, go to next pass
        if self.interlaced != 0 {
            self.row_number = 0;
            if (self.transformations & PNG_INTERLACE) != 0 {
                self.pass = self.pass.wrapping_add(1);
            } else {
                // Loop until we find a non-zero width or height pass
                loop {
                    self.pass = self.pass.wrapping_add(1);

                    if self.pass >= 7 {
                        break;
                    }

                    let p = self.pass as usize;
                    self.usr_width = self
                        .width
                        .wrapping_add(PNG_PASS_INC[p] as u32)
                        .wrapping_sub(1)
                        .wrapping_sub(PNG_PASS_START[p] as u32)
                        / PNG_PASS_INC[p] as u32;

                    self.num_rows = self
                        .height
                        .wrapping_add(PNG_PASS_YINC[p] as u32)
                        .wrapping_sub(1)
                        .wrapping_sub(PNG_PASS_YSTART[p] as u32)
                        / PNG_PASS_YINC[p] as u32;

                    if (self.transformations & PNG_INTERLACE) != 0 {
                        break;
                    }

                    if !(self.usr_width == 0 || self.num_rows == 0) {
                        break;
                    }
                }
            }

            // Reset the row above the image for the next pass
            if self.pass < 7 {
                if !self.big_prev_row.is_empty() {
                    let n = png_rowbytes(
                        self.usr_channels as usize * self.usr_bit_depth as usize,
                        self.width as usize,
                    ) + 1;
                    let end = (ROW_OFF + n).min(self.big_prev_row.len());
                    self.big_prev_row[ROW_OFF..end].fill(0);
                }

                return Ok(());
            }
        }

        // If we get here, we've just written the last row, so we need to flush the compressor
        self.compress_IDAT(&[], Z_FINISH)
    }

    /// Filter the row in `row_buf`, choose which filter to use if the application has not already specified one, and
    /// write the row out with the chosen filter.
    // C: pngwutil.c:png_write_find_filter
    pub fn write_find_filter(&mut self, row_info: &RowInfo) -> Result<()> {
        let mut filter_to_do: u32 = self.do_filter as u32;
        let row_bytes: usize = row_info.rowbytes;

        // Find out how many bytes offset each pixel is
        let bpp: u32 = (row_info.pixel_depth as u32 + 7) >> 3;

        let mut mins: usize = usize::MAX - 256; // so we can detect potential overflow of the running sum

        // Defensive: the buffers the C would index out of bounds
        if self.big_row_buf.len() < ROW_OFF + row_bytes + 1 {
            return Err(self.error("write_find_filter: row buffer not allocated"));
        }
        let need_prev = (filter_to_do & (PNG_FILTER_UP | PNG_FILTER_AVG | PNG_FILTER_PAETH)) != 0;
        if need_prev && self.big_prev_row.len() < ROW_OFF + row_bytes + 1 {
            self.big_prev_row.resize(ROW_OFF + row_bytes + 1, 0);
        }
        if (filter_to_do & (PNG_FILTER_SUB | PNG_FILTER_UP | PNG_FILTER_AVG | PNG_FILTER_PAETH))
            != 0
            && self.try_row.len() < row_bytes + 1
        {
            self.try_row.resize(row_bytes + 1, 0);
        }

        // The prediction method we use is to find which method provides the smallest value when summing the
        // absolute values of the distances from zero, using anything >= 128 as negative numbers.  This is known as
        // the "minimum sum of absolute differences" heuristic.

        // We don't need to test the 'no filter' case if this is the only filter that has been chosen, as it doesn't
        // actually do anything to the data.
        let mut best = BestRow::RowBuf;

        if usize::MAX / 128 <= row_bytes {
            // Overflow can occur in the calculation, just select the lowest set filter.
            filter_to_do &= 0u32.wrapping_sub(filter_to_do);
        } else if (filter_to_do & PNG_FILTER_NONE) != 0 && filter_to_do != PNG_FILTER_NONE {
            // Overflow not possible and multiple filters in the list, including the 'none' filter.
            let mut sum: usize = 0;

            for i in 0..row_bytes {
                let v = self.big_row_buf[ROW_OFF + 1 + i] as u32;
                sum = sum.wrapping_add(abs_sum(v));
            }

            mins = sum;
        }

        // (a throwaway empty slice for `prev` when no filter needs it)
        let row = &self.big_row_buf[ROW_OFF..];
        let prev: &[u8] = if self.big_prev_row.len() > ROW_OFF {
            &self.big_prev_row[ROW_OFF..]
        } else {
            &[]
        };

        // Sub filter
        if filter_to_do == PNG_FILTER_SUB {
            // It's the only filter so no testing is needed
            setup_sub_row_only(row, &mut self.try_row, bpp, row_bytes);
            best = BestRow::Try;
        } else if (filter_to_do & PNG_FILTER_SUB) != 0 {
            let lmins = mins;

            let sum = setup_sub_row(row, &mut self.try_row, bpp, row_bytes, lmins);

            if sum < mins {
                mins = sum;
                best = BestRow::Try;
                if !self.tst_row.is_empty() {
                    std::mem::swap(&mut self.try_row, &mut self.tst_row);
                    best = BestRow::Tst;
                }
            }
        }

        // Up filter
        if filter_to_do == PNG_FILTER_UP {
            setup_up_row_only(row, prev, &mut self.try_row, row_bytes);
            best = BestRow::Try;
        } else if (filter_to_do & PNG_FILTER_UP) != 0 {
            let lmins = mins;

            let sum = setup_up_row(row, prev, &mut self.try_row, row_bytes, lmins);

            if sum < mins {
                mins = sum;
                best = BestRow::Try;
                if !self.tst_row.is_empty() {
                    std::mem::swap(&mut self.try_row, &mut self.tst_row);
                    best = BestRow::Tst;
                }
            }
        }

        // Avg filter
        if filter_to_do == PNG_FILTER_AVG {
            setup_avg_row_only(row, prev, &mut self.try_row, bpp, row_bytes);
            best = BestRow::Try;
        } else if (filter_to_do & PNG_FILTER_AVG) != 0 {
            let lmins = mins;

            let sum = setup_avg_row(row, prev, &mut self.try_row, bpp, row_bytes, lmins);

            if sum < mins {
                mins = sum;
                best = BestRow::Try;
                if !self.tst_row.is_empty() {
                    std::mem::swap(&mut self.try_row, &mut self.tst_row);
                    best = BestRow::Tst;
                }
            }
        }

        // Paeth filter
        if filter_to_do == PNG_FILTER_PAETH {
            setup_paeth_row_only(row, prev, &mut self.try_row, bpp, row_bytes);
            best = BestRow::Try;
        } else if (filter_to_do & PNG_FILTER_PAETH) != 0 {
            let lmins = mins;

            let sum = setup_paeth_row(row, prev, &mut self.try_row, bpp, row_bytes, lmins);

            if sum < mins {
                best = BestRow::Try;
                if !self.tst_row.is_empty() {
                    std::mem::swap(&mut self.try_row, &mut self.tst_row);
                    best = BestRow::Tst;
                }
            }
        }
        let _ = mins;

        // Do the actual writing of the filtered row data from the chosen filter.
        self.write_filtered_row(best, row_info.rowbytes + 1)
    }

    /// Do the actual writing of a previously filtered row (`filtered_row` is the buffer `best` names).
    // C: pngwutil.c:png_write_filtered_row
    fn write_filtered_row(&mut self, best: BestRow, full_row_length: usize) -> Result<()> {
        // Take the buffer out of `self` while it is being compressed (compress_IDAT needs `&mut self`).
        let (mut buf, off) = match best {
            BestRow::RowBuf => (std::mem::take(&mut self.big_row_buf), ROW_OFF),
            BestRow::Try => (std::mem::take(&mut self.try_row), 0),
            BestRow::Tst => (std::mem::take(&mut self.tst_row), 0),
        };
        let r = self.compress_IDAT(&buf[off..off + full_row_length], Z_NO_FLUSH);
        match best {
            BestRow::RowBuf => std::mem::swap(&mut self.big_row_buf, &mut buf),
            BestRow::Try => std::mem::swap(&mut self.try_row, &mut buf),
            BestRow::Tst => std::mem::swap(&mut self.tst_row, &mut buf),
        }
        r?;

        // Swap the current and previous rows
        if !self.big_prev_row.is_empty() {
            std::mem::swap(&mut self.big_prev_row, &mut self.big_row_buf);
        }

        // Finish row - updates counters and flushes zlib if last row
        self.write_finish_row()?;

        self.flush_rows = self.flush_rows.wrapping_add(1);

        if self.flush_dist > 0 && self.flush_rows >= self.flush_dist {
            self.write_flush()?;
        }
        Ok(())
    }
}
