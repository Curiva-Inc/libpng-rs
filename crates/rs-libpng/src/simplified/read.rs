//! png_image_begin_read_*, png_image_finish_read, colormaps, sRGB conversions (pngread.c, from
//! `PNG_SIMPLIFIED_READ_SUPPORTED` to the end). Owner: worker "simpread".
//!
//! Buffers: `finish_read`'s `buffer` is the C `void *buffer` as a byte slice.  For a linear (16-bit) format every
//! component is a native-endian `u16` stored in two bytes (a C `png_uint_16` array viewed as bytes).  `row_stride` is
//! in *components* (like C); the byte distance between rows is `row_stride * component size`.  With a negative stride
//! the first row of the image is at the *end* of the buffer: row `y` starts at byte
//! `(height - 1 - y) * |row_stride| * component_size`, exactly like the C pointer arithmetic.  Colour-mapped formats
//! write one index byte per pixel and the colour-map entries into `colormap` (16-bit components native-endian).
//!
//! DEVIATION (documented in docs/deviations.md): the C library trusts the caller's buffer size; here a buffer (or
//! colour-map) that is too small for the image is reported as `png_image_finish_read: invalid argument` (resp.
//! `png_image_finish_read[color-map]: no color-map`) instead of being written past its end.
// C: pngread.c (simplified read)

use super::*;
use crate::consts::*;
use crate::png::{
    gamma_16bit_correct, gamma_significant, muldiv, reciprocal, PNG_LIBPNG_VER_STRING,
};
use crate::types::*;
use std::io::Read;

// ---------------------------------------------------------------------------------------------------------------
// Constants and control structures (the local `#define`s of the simplified read code)
// ---------------------------------------------------------------------------------------------------------------

/// Encoding of PNG data (used by the color-map code)
const P_NOTSET: i32 = 0; // File encoding not yet known
const P_SRGB: i32 = 1; // 8-bit encoded to sRGB gamma
const P_LINEAR: i32 = 2; // 16-bit linear: not encoded, NOT pre-multiplied!
const P_FILE: i32 = 3; // 8-bit encoded to file gamma, not sRGB or linear
const P_LINEAR8: i32 = 4; // 8-bit linear: only from a file value

/// Color-map processing: after libpng has run on the PNG image further processing may be needed.
const PNG_CMAP_NONE: u32 = 0;
const PNG_CMAP_GA: u32 = 1; // Process GA data to a color-map with alpha
const PNG_CMAP_TRANS: u32 = 2; // Process GA data to a background index
const PNG_CMAP_RGB: u32 = 3; // Process RGB data
const PNG_CMAP_RGB_ALPHA: u32 = 4; // Process RGBA data

/// The background index for each processing case.
const PNG_CMAP_NONE_BACKGROUND: u32 = 256;
const PNG_CMAP_GA_BACKGROUND: u32 = 231;
const PNG_CMAP_TRANS_BACKGROUND: u32 = 254;
const PNG_CMAP_RGB_BACKGROUND: u32 = 256;
const PNG_CMAP_RGB_ALPHA_BACKGROUND: u32 = 216;

const PNG_GRAY_COLORMAP_ENTRIES: u32 = 256;
const PNG_GA_COLORMAP_ENTRIES: u32 = 256;
const PNG_RGB_COLORMAP_ENTRIES: u32 = 216;

/// `png_image_read_control`
struct Display<'a> {
    // Arguments
    buffer: &'a mut [u8],
    row_stride: i32,
    colormap: Option<&'a mut [u8]>,
    background: Option<Color>,
    // Instance variables
    local_row: Vec<u8>,
    /// `first_row`: byte offset of the first output row (the one read first) inside `buffer`.
    first_row: usize,
    /// `row_step`: step between rows in bytes.
    row_step: isize,
    file_encoding: i32,
    gamma_to_linear: i32,
    colormap_processing: u32,
}

/// `PNG_DIV51(v8)`
#[inline]
fn div51(v8: u32) -> u32 {
    (v8.wrapping_mul(5).wrapping_add(130)) >> 8
}

/// `PNG_RGB_INDEX(r,g,b)`: a palette index into the 6x6x6 cube given three 8-bit sRGB values.
#[inline]
fn rgb_index(r: u32, g: u32, b: u32) -> u32 {
    (6u32
        .wrapping_mul(6u32.wrapping_mul(div51(r)).wrapping_add(div51(g)))
        .wrapping_add(div51(b))) as u8 as u32
}

/// `png_sRGB_table[v]` (an index past the table, which is UB in C, reads the last entry).
#[inline]
fn srgb_table(v: u32) -> u32 {
    SRGB_TABLE[(v as usize).min(255)] as u32
}

/// Get the `Control` of an image inside a safe function; a missing control cannot happen there (`safe_execute` does
/// not run a function for an image without one) and is reported as a plain failure.
macro_rules! ctl {
    ($image:expr) => {
        match $image.opaque.as_deref_mut() {
            Some(c) => c,
            None => return Ok(false),
        }
    };
}

// ---------------------------------------------------------------------------------------------------------------
// Initialisation
// ---------------------------------------------------------------------------------------------------------------

impl Image {
    /// Do all the *safe* initialization (`png_image_read_init`).
    // C: pngread.c:png_image_read_init
    fn read_init(&mut self) -> bool {
        if self.opaque.is_none() {
            let log = Rc::new(RefCell::new(SafeLog::default()));
            let png_ptr = Png::create_read_struct(
                PNG_LIBPNG_VER_STRING,
                0, // error_ptr: the handlers below own the log (the C passes `image`)
                Some(safe_error_fn(log.clone())),
                Some(safe_warning_fn(log.clone())),
            );

            // And set the rest of the structure to NULL to ensure that the various fields are consistent.
            *self = Image::default();
            self.version = PNG_IMAGE_VERSION as u32;

            if let Some(png_ptr) = png_ptr {
                if let Some(info_ptr) = png_ptr.create_info_struct() {
                    self.opaque = Some(Box::new(Control {
                        png: *png_ptr,
                        info: *info_ptr,
                        for_write: false,
                        owned_file: false,
                        safe_depth: 0,
                        log,
                    }));
                    return true;
                }
            }

            return self.error("png_image_read: out of memory");
        }

        self.error("png_image_read: opaque pointer not NULL")
    }

    /// `png_image_begin_read_from_stdio`: read from any `Read` (the reader is owned by the image from here on and
    /// dropped by `png_image_free`; the C `FILE*` stays the application's).
    // C: pngread.c:png_image_begin_read_from_stdio
    pub fn begin_read_from_reader<R: Read + 'static>(&mut self, reader: R) -> bool {
        if self.version == PNG_IMAGE_VERSION as u32 {
            if self.read_init() {
                self.set_reader(reader);
                return self.safe_execute(read_header);
            }
            false
        } else {
            self.error("png_image_begin_read_from_stdio: incorrect PNG_IMAGE_VERSION")
        }
    }

    /// `png_image_begin_read_from_file`
    // C: pngread.c:png_image_begin_read_from_file
    pub fn begin_read_from_file(&mut self, file_name: &std::path::Path) -> bool {
        if self.version == PNG_IMAGE_VERSION as u32 {
            match std::fs::File::open(file_name) {
                Ok(fp) => {
                    if self.read_init() {
                        self.set_reader(fp);
                        if let Some(c) = self.opaque.as_mut() {
                            c.owned_file = true;
                        }
                        return self.safe_execute(read_header);
                    }
                    // Clean up: just the opened file (dropped with `fp`... it was moved only on success).
                    false
                }
                Err(e) => {
                    // png_image_error(image, strerror(errno)): the OS error text without Rust's " (os error N)".
                    let mut msg = e.to_string();
                    if let Some(p) = msg.rfind(" (os error ") {
                        msg.truncate(p);
                    }
                    self.error(&msg)
                }
            }
        } else {
            self.error("png_image_begin_read_from_file: incorrect PNG_IMAGE_VERSION")
        }
    }

    /// `png_image_begin_read_from_memory`: the data is copied (the C keeps the caller's pointer).
    // C: pngread.c:png_image_begin_read_from_memory, png_image_memory_read
    pub fn begin_read_from_memory(&mut self, data: &[u8]) -> bool {
        if self.version == PNG_IMAGE_VERSION as u32 {
            if !data.is_empty() {
                if self.read_init() {
                    // Now set the IO functions to read from the memory buffer.
                    let memory = data.to_vec();
                    let mut pos = 0usize;
                    if let Some(c) = self.opaque.as_mut() {
                        c.png.read_data_fn =
                            Some(Box::new(move |png: &mut Png, out: &mut [u8]| {
                                let need = out.len();
                                if memory.len() - pos >= need {
                                    out.copy_from_slice(&memory[pos..pos + need]);
                                    pos += need;
                                    return Ok(());
                                }
                                Err(png.error("read beyond end of data"))
                            }));
                    }
                    return self.safe_execute(read_header);
                }
                false
            } else {
                self.error("png_image_begin_read_from_memory: invalid argument")
            }
        } else {
            self.error("png_image_begin_read_from_memory: incorrect PNG_IMAGE_VERSION")
        }
    }

    /// Install `png_default_read_data` over a reader (`fread`; a short read is `png_error("Read Error")`).
    // C: pngrio.c:png_default_read_data
    fn set_reader<R: Read + 'static>(&mut self, mut reader: R) {
        if let Some(c) = self.opaque.as_mut() {
            c.png.read_data_fn = Some(Box::new(move |png: &mut Png, buf: &mut [u8]| {
                let mut got = 0usize;
                while got < buf.len() {
                    match reader.read(&mut buf[got..]) {
                        Ok(0) => break,
                        Ok(n) => got += n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                if got != buf.len() {
                    return Err(png.error("Read Error"));
                }
                Ok(())
            }));
        }
    }
}

/// Utility to find the base format of a PNG file from a png_struct.
// C: pngread.c:png_image_format
fn png_image_format(png_ptr: &Png) -> u32 {
    let mut format = 0u32;

    if png_ptr.color_type & PNG_COLOR_MASK_COLOR != 0 {
        format |= FORMAT_FLAG_COLOR;
    }

    // Use png_ptr here, not info_ptr, because png_handle_tRNS sets the png_struct fields.
    if png_ptr.color_type & PNG_COLOR_MASK_ALPHA != 0 || png_ptr.num_trans > 0 {
        format |= FORMAT_FLAG_ALPHA;
    }

    if png_ptr.bit_depth == 16 {
        format |= FORMAT_FLAG_LINEAR;
    }

    if png_ptr.color_type & PNG_COLOR_MASK_PALETTE != 0 {
        format |= FORMAT_FLAG_COLORMAP;
    }

    format
}

// C: pngread.c:chromaticities_match_sRGB
fn chromaticities_match_srgb(xy: &Xy) -> bool {
    const SRGB_TOLERANCE: i32 = 1000;
    // From ITU-R BT.709-3
    let srgb_xy = Xy {
        redx: 64000,
        redy: 33000,
        greenx: 30000,
        greeny: 60000,
        bluex: 15000,
        bluey: 6000,
        whitex: 31270,
        whitey: 32900,
    };

    !(out_of_range(xy.whitex, srgb_xy.whitex, SRGB_TOLERANCE)
        || out_of_range(xy.whitey, srgb_xy.whitey, SRGB_TOLERANCE)
        || out_of_range(xy.redx, srgb_xy.redx, SRGB_TOLERANCE)
        || out_of_range(xy.redy, srgb_xy.redy, SRGB_TOLERANCE)
        || out_of_range(xy.greenx, srgb_xy.greenx, SRGB_TOLERANCE)
        || out_of_range(xy.greeny, srgb_xy.greeny, SRGB_TOLERANCE)
        || out_of_range(xy.bluex, srgb_xy.bluex, SRGB_TOLERANCE)
        || out_of_range(xy.bluey, srgb_xy.bluey, SRGB_TOLERANCE))
}

/// Is the given gamma significantly different from sRGB?  (The test used in pngrtran.c.)
// C: pngread.c:png_gamma_not_sRGB
fn png_gamma_not_srgb(g: i32) -> bool {
    // 1.6.47: use the same sanity checks as used in pngrtran.c
    if g < PNG_LIB_GAMMA_MIN as i32 || g > PNG_LIB_GAMMA_MAX as i32 {
        return false; // Includes the uninitialized value 0
    }

    gamma_significant(
        g.wrapping_mul(11).wrapping_add(2) / 5, /* i.e. *2.2, rounded */
    )
}

/// Does the colorspace **not** match sRGB?  Only true if the answer can be determined reliably.
// C: pngread.c:png_image_is_not_sRGB
fn png_image_is_not_srgb(png_ptr: &Png) -> bool {
    // Highest priority: check to be safe.
    if png_ptr.file_has_chunk(PNG_INDEX_CICP) || png_ptr.file_has_chunk(PNG_INDEX_MDCV) {
        return !chromaticities_match_srgb(&png_ptr.chromaticities);
    }

    // If the image is marked as sRGB then it is...
    if png_ptr.file_has_chunk(PNG_INDEX_SRGB) {
        return false;
    }

    // Last stop: cHRM, must check:
    if png_ptr.file_has_chunk(PNG_INDEX_CHRM) {
        return !chromaticities_match_srgb(&png_ptr.chromaticities);
    }

    // Else default to sRGB
    false
}

/// Read the PNG file header and fill in all the information (executed in a safe context).
// C: pngread.c:png_image_read_header
fn read_header(image: &mut Image) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;
    let info_ptr = &mut ctl.info;

    png_ptr.set_benign_errors(1 /*warn*/);
    png_ptr.read_info(info_ptr)?;

    // Do this the fast way; just read directly out of png_struct.
    image.width = png_ptr.width;
    image.height = png_ptr.height;

    {
        let format = png_image_format(png_ptr);

        image.format = format;

        // Greyscale images don't (typically) have colour space information and using it is pretty much impossible,
        // so use sRGB for grayscale (it doesn't matter r==g==b so the transform is irrelevant.)
        if format & FORMAT_FLAG_COLOR != 0 && png_image_is_not_srgb(png_ptr) {
            image.flags |= PNG_IMAGE_FLAG_COLORSPACE_NOT_sRGB as u32;
        }
    }

    // We need the maximum number of entries regardless of the format the application sets here.
    {
        let mut cmap_entries: u32 = match png_ptr.color_type {
            PNG_COLOR_TYPE_GRAY => 1u32.wrapping_shl(png_ptr.bit_depth as u32),
            PNG_COLOR_TYPE_PALETTE => png_ptr.num_palette as u32,
            _ => 256,
        };

        if cmap_entries > 256 {
            cmap_entries = 256;
        }

        image.colormap_entries = cmap_entries;
    }

    Ok(true)
}

/// Skip chunks that are not used by the simplified image read functions.
// C: pngread.c:png_image_skip_unused_chunks
fn png_image_skip_unused_chunks(png_ptr: &mut Png) -> Result<()> {
    // Prepare the reader to ignore all recognized chunks whose data will not be used, i.e., all chunks recognized by
    // libpng except for those involved in basic image reading (IHDR, PLTE, IDAT, IEND) or image data handling
    // (tRNS, bKGD, gAMA, cHRM, sRGB, [iCCP] and sBIT).
    const CHUNKS_TO_PROCESS: [u8; 35] = [
        98, 75, 71, 68, 0, // bKGD
        99, 72, 82, 77, 0, // cHRM
        99, 73, 67, 80, 0, // cICP
        103, 65, 77, 65, 0, // gAMA
        109, 68, 67, 86, 0, // mDCV
        115, 66, 73, 84, 0, // sBIT
        115, 82, 71, 66, 0, // sRGB
    ];

    // Ignore unknown chunks and all other chunks except for the IHDR, PLTE, tRNS, IDAT, and IEND chunks.
    png_ptr.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_NEVER, None, -1)?;

    // But do not ignore image data handling chunks
    png_ptr.set_keep_unknown_chunks(
        PNG_HANDLE_CHUNK_AS_DEFAULT,
        Some(&CHUNKS_TO_PROCESS),
        (CHUNKS_TO_PROCESS.len() / 5) as i32,
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Utility functions to make particular color-maps
// ---------------------------------------------------------------------------------------------------------------

// C: pngread.c:set_file_encoding
fn set_file_encoding(display: &mut Display, png_ptr: &mut Png) -> Result<()> {
    let g = png_ptr.resolve_file_gamma();

    // PNGv3: the result may be 0 however the 'default_gamma' should have been set before this is called so zero is an
    // error:
    if g == 0 {
        return Err(png_ptr.error("internal: default gamma not set"));
    }

    if gamma_significant(g) {
        if png_gamma_not_srgb(g) {
            display.file_encoding = P_FILE;
            display.gamma_to_linear = reciprocal(g);
        } else {
            display.file_encoding = P_SRGB;
        }
    } else {
        display.file_encoding = P_LINEAR8;
    }
    Ok(())
}

// C: pngread.c:decode_gamma
fn decode_gamma(
    display: &mut Display,
    png_ptr: &mut Png,
    value: u32,
    encoding: i32,
) -> Result<u32> {
    let mut encoding = encoding;
    if encoding == P_FILE {
        // double check
        encoding = display.file_encoding;
    }

    if encoding == P_NOTSET {
        // must be the file encoding
        set_file_encoding(display, png_ptr)?;
        encoding = display.file_encoding;
    }

    Ok(match encoding {
        P_FILE => gamma_16bit_correct(value.wrapping_mul(257), display.gamma_to_linear) as u32,
        P_SRGB => srgb_table(value),
        P_LINEAR => value,
        P_LINEAR8 => value.wrapping_mul(257),
        _ => return Err(png_ptr.error("unexpected encoding (internal error)")),
    })
}

// C: pngread.c:png_colormap_compose
fn png_colormap_compose(
    display: &mut Display,
    png_ptr: &mut Png,
    foreground: u32,
    foreground_encoding: i32,
    alpha: u32,
    background: u32,
    encoding: i32,
) -> Result<u32> {
    // The file value is composed on the background, the background has the given encoding and so does the result, the
    // file is encoded with P_FILE and the file and alpha are 8-bit values.  The (output) encoding will always be
    // P_LINEAR or P_sRGB.
    let mut f = decode_gamma(display, png_ptr, foreground, foreground_encoding)?;
    let b = decode_gamma(display, png_ptr, background, encoding)?;

    // The alpha is always an 8-bit value (it comes from the palette), the value scaled by 255 is what
    // PNG_sRGB_FROM_LINEAR requires.
    f = f
        .wrapping_mul(alpha)
        .wrapping_add(b.wrapping_mul(255u32.wrapping_sub(alpha)));

    if encoding == P_LINEAR {
        // Scale to 65535; divide by 255, approximately.
        f = f.wrapping_mul(257); // Now scaled by 65535
        f = f.wrapping_add(f >> 16);
        f = f.wrapping_add(32768) >> 16;
    } else {
        // P_sRGB
        f = srgb_from_linear(f) as u32;
    }

    Ok(f)
}

/// Write one 16-bit colour-map component (native-endian) at component index `idx`.
fn put16(cm: &mut [u8], idx: usize, v: u32) {
    let b = (v as u16).to_ne_bytes();
    cm[2 * idx] = b[0];
    cm[2 * idx + 1] = b[1];
}

/// NOTE: P_LINEAR values to this routine must be 16-bit, but P_FILE values must be 8-bit.
// C: pngread.c:png_create_colormap_entry
fn png_create_colormap_entry(
    display: &mut Display,
    png_ptr: &mut Png,
    format: u32,
    ip: u32,
    red: u32,
    green: u32,
    blue: u32,
    alpha: u32,
    encoding: i32,
) -> Result<()> {
    let (mut red, mut green, mut blue, mut alpha, mut encoding) =
        (red, green, blue, alpha, encoding);
    let output_encoding = if format & FORMAT_FLAG_LINEAR != 0 {
        P_LINEAR
    } else {
        P_SRGB
    };
    let convert_to_y = format & FORMAT_FLAG_COLOR == 0 && (red != green || green != blue);

    if ip > 255 {
        return Err(png_ptr.error("color-map index out of range"));
    }

    // Update the cache with whether the file gamma is significantly different from sRGB.
    if encoding == P_FILE {
        if display.file_encoding == P_NOTSET {
            set_file_encoding(display, png_ptr)?;
        }

        // Note that the cached value may be P_FILE too, but if it is then the gamma_to_linear member has been set.
        encoding = display.file_encoding;
    }

    if encoding == P_FILE {
        let g = display.gamma_to_linear;

        red = gamma_16bit_correct(red.wrapping_mul(257), g) as u32;
        green = gamma_16bit_correct(green.wrapping_mul(257), g) as u32;
        blue = gamma_16bit_correct(blue.wrapping_mul(257), g) as u32;

        if convert_to_y || output_encoding == P_LINEAR {
            alpha = alpha.wrapping_mul(257);
            encoding = P_LINEAR;
        } else {
            red = srgb_from_linear(red.wrapping_mul(255)) as u32;
            green = srgb_from_linear(green.wrapping_mul(255)) as u32;
            blue = srgb_from_linear(blue.wrapping_mul(255)) as u32;
            encoding = P_SRGB;
        }
    } else if encoding == P_LINEAR8 {
        // This encoding occurs quite frequently in test cases because PngSuite includes a gAMA 1.0 chunk with most
        // images.
        red = red.wrapping_mul(257);
        green = green.wrapping_mul(257);
        blue = blue.wrapping_mul(257);
        alpha = alpha.wrapping_mul(257);
        encoding = P_LINEAR;
    } else if encoding == P_SRGB && (convert_to_y || output_encoding == P_LINEAR) {
        // The values are 8-bit sRGB values, but must be converted to 16-bit linear.
        red = srgb_table(red);
        green = srgb_table(green);
        blue = srgb_table(blue);
        alpha = alpha.wrapping_mul(257);
        encoding = P_LINEAR;
    }

    // This is set if the color isn't gray but the output is.
    if encoding == P_LINEAR {
        if convert_to_y {
            // NOTE: these values are copied from png_do_rgb_to_gray
            let mut y = 6968u32
                .wrapping_mul(red)
                .wrapping_add(23434u32.wrapping_mul(green))
                .wrapping_add(2366u32.wrapping_mul(blue));

            if output_encoding == P_LINEAR {
                y = y.wrapping_add(16384) >> 15;
            } else {
                // y is scaled by 32768, we need it scaled by 255:
                y = y.wrapping_add(128) >> 8;
                y = y.wrapping_mul(255);
                y = srgb_from_linear(y.wrapping_add(64) >> 7) as u32;
                alpha = div257(alpha);
                encoding = P_SRGB;
            }

            blue = y;
            green = y;
            red = y;
        } else if output_encoding == P_SRGB {
            red = srgb_from_linear(red.wrapping_mul(255)) as u32;
            green = srgb_from_linear(green.wrapping_mul(255)) as u32;
            blue = srgb_from_linear(blue.wrapping_mul(255)) as u32;
            alpha = div257(alpha);
            encoding = P_SRGB;
        }
    }

    if encoding != output_encoding {
        return Err(png_ptr.error("bad encoding (internal error)"));
    }

    // Store the value.
    let afirst: usize = if format & FORMAT_FLAG_AFIRST != 0 && format & FORMAT_FLAG_ALPHA != 0 {
        1
    } else {
        0
    };
    let bgr: usize = if format & FORMAT_FLAG_BGR != 0 { 2 } else { 0 };
    let channels = image_sample_channels(format) as usize;

    let cm = match display.colormap.as_deref_mut() {
        Some(c) => c,
        None => return Err(png_ptr.error("png_image_finish_read[color-map]: no color-map")),
    };

    if output_encoding == P_LINEAR {
        let base = ip as usize * channels;
        // Colour-map length was verified by png_image_finish_read (sample_size * colormap_entries bytes).
        if cm.len() < (base + channels) * 2 {
            return Err(png_ptr.error("color-map index out of range"));
        }

        // The linear 16-bit values must be pre-multiplied by the alpha channel value, if less than 65535 (this is,
        // effectively, composite on black if the alpha channel is removed.)
        match channels {
            4 | 3 => {
                if channels == 4 {
                    put16(cm, base + if afirst != 0 { 0 } else { 3 }, alpha);
                }
                if alpha < 65535 {
                    if alpha > 0 {
                        blue = (blue * alpha + 32767) / 65535;
                        green = (green * alpha + 32767) / 65535;
                        red = (red * alpha + 32767) / 65535;
                    } else {
                        red = 0;
                        green = 0;
                        blue = 0;
                    }
                }
                put16(cm, base + afirst + (2 ^ bgr), blue);
                put16(cm, base + afirst + 1, green);
                put16(cm, base + afirst + bgr, red);
            }
            2 | 1 => {
                if channels == 2 {
                    put16(cm, base + (1 ^ afirst), alpha);
                }
                if alpha < 65535 {
                    if alpha > 0 {
                        green = (green * alpha + 32767) / 65535;
                    } else {
                        green = 0;
                    }
                }
                put16(cm, base + afirst, green);
            }
            _ => {}
        }
    } else {
        // output encoding is P_sRGB
        let base = ip as usize * channels;
        if cm.len() < base + channels {
            return Err(png_ptr.error("color-map index out of range"));
        }

        match channels {
            4 | 3 => {
                if channels == 4 {
                    cm[base + if afirst != 0 { 0 } else { 3 }] = alpha as u8;
                }
                cm[base + afirst + (2 ^ bgr)] = blue as u8;
                cm[base + afirst + 1] = green as u8;
                cm[base + afirst + bgr] = red as u8;
            }
            2 | 1 => {
                if channels == 2 {
                    cm[base + (1 ^ afirst)] = alpha as u8;
                }
                cm[base + afirst] = green as u8;
            }
            _ => {}
        }
    }
    Ok(())
}

// C: pngread.c:make_gray_file_colormap
fn make_gray_file_colormap(display: &mut Display, png_ptr: &mut Png, format: u32) -> Result<u32> {
    for i in 0..256 {
        png_create_colormap_entry(display, png_ptr, format, i, i, i, i, 255, P_FILE)?;
    }
    Ok(256)
}

// C: pngread.c:make_gray_colormap
fn make_gray_colormap(display: &mut Display, png_ptr: &mut Png, format: u32) -> Result<u32> {
    for i in 0..256 {
        png_create_colormap_entry(display, png_ptr, format, i, i, i, i, 255, P_SRGB)?;
    }
    Ok(256)
}

// C: pngread.c:make_ga_colormap
fn make_ga_colormap(display: &mut Display, png_ptr: &mut Png, format: u32) -> Result<u32> {
    // Alpha is retained, the output will be a color-map with entries selected by six levels of alpha.  One
    // transparent entry, 6 gray levels for all the intermediate alpha values, leaving 230 entries for the opaque
    // grays.  The color-map entries are the six values [0..5]*51, the GA processing uses PNG_DIV51(value) to find the
    // relevant entry.
    let mut i: u32 = 0;
    while i < 231 {
        let gray = (i * 256 + 115) / 231;
        png_create_colormap_entry(display, png_ptr, format, i, gray, gray, gray, 255, P_SRGB)?;
        i += 1;
    }

    // 255 is used here for the component values for consistency with the code that undoes premultiplication in
    // pngwrite.c.
    png_create_colormap_entry(display, png_ptr, format, i, 255, 255, 255, 0, P_SRGB)?;
    i += 1;

    for a in 1..5u32 {
        for g in 0..6u32 {
            png_create_colormap_entry(
                display,
                png_ptr,
                format,
                i,
                g * 51,
                g * 51,
                g * 51,
                a * 51,
                P_SRGB,
            )?;
            i += 1;
        }
    }

    Ok(i)
}

// C: pngread.c:make_rgb_colormap
fn make_rgb_colormap(display: &mut Display, png_ptr: &mut Png, format: u32) -> Result<u32> {
    // Build a 6x6x6 opaque RGB cube
    let mut i: u32 = 0;
    for r in 0..6u32 {
        for g in 0..6u32 {
            for b in 0..6u32 {
                png_create_colormap_entry(
                    display,
                    png_ptr,
                    format,
                    i,
                    r * 51,
                    g * 51,
                    b * 51,
                    255,
                    P_SRGB,
                )?;
                i += 1;
            }
        }
    }
    Ok(i)
}

/// `png_image_read_colormap`: set up the colour-map and the libpng transforms for a colour-mapped output format.
// C: pngread.c:png_image_read_colormap
fn png_image_read_colormap(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;
    let output_format = image.format;
    let fmt = output_format;
    let output_encoding = if output_format & FORMAT_FLAG_LINEAR != 0 {
        P_LINEAR
    } else {
        P_SRGB
    };

    // The initial values mirror the C declarations; every path assigns before use.
    #[allow(unused_assignments)]
    let mut cmap_entries: u32 = 0;
    #[allow(unused_assignments)]
    let mut output_processing: u32 = PNG_CMAP_NONE; // Output processing option
    #[allow(unused_assignments)]
    let mut data_encoding: i32 = P_NOTSET; // Encoding libpng must produce

    // Background information; the background color and the index of this color in the color-map if it exists (else
    // 256).
    let mut background_index: u32 = 256;
    let (mut back_r, mut back_g, mut back_b): (u32, u32, u32);

    // Flags to accumulate things that need to be done to the input.
    let mut expand_trns = false;

    // Exclude the NYI feature of compositing onto a color-mapped buffer; it is very difficult to do, the results look
    // awful, and it is difficult to see what possible use it is because the application can't control the color-map.
    if (png_ptr.color_type & PNG_COLOR_MASK_ALPHA != 0 || png_ptr.num_trans > 0) /* alpha in input */
        && (output_format & FORMAT_FLAG_ALPHA) == 0
    /* no alpha in output */
    {
        if output_encoding == P_LINEAR {
            // compose on black
            back_b = 0;
            back_g = 0;
            back_r = 0;
        } else if display.background.is_none() {
            // no way to remove it
            return Err(
                png_ptr.error("background color must be supplied to remove alpha/transparency")
            );
        }
        // Get a copy of the background color (this avoids repeating the checks below.)  The encoding is 8-bit sRGB
        // or 16-bit linear, depending on the output format.
        else {
            let bg = display.background.unwrap_or_default();
            back_g = bg.green as u32;
            if output_format & FORMAT_FLAG_COLOR != 0 {
                back_r = bg.red as u32;
                back_b = bg.blue as u32;
            } else {
                back_b = back_g;
                back_r = back_g;
            }
        }
    } else if output_encoding == P_LINEAR {
        back_b = 65535;
        back_g = 65535;
        back_r = 65535;
    } else {
        back_b = 255;
        back_g = 255;
        back_r = 255;
    }

    // Default the input file gamma if required - this is necessary because libpng assumes that if no gamma
    // information is present the data is in the output format, but the simplified API deduces the gamma from the
    // input format.
    if png_ptr.bit_depth == 16 && (image.flags & PNG_IMAGE_FLAG_16BIT_sRGB as u32) == 0 {
        png_ptr.default_gamma = PNG_GAMMA_LINEAR;
    } else {
        png_ptr.default_gamma = PNG_GAMMA_sRGB_INVERSE;
    }

    // Decide what to do based on the PNG color type of the input data.  The utility function
    // png_create_colormap_entry deals with most aspects of the output transformations; this code works out how to
    // produce bytes of color-map entries from the original format.
    'sw: {
        match png_ptr.color_type {
            PNG_COLOR_TYPE_GRAY => {
                if png_ptr.bit_depth <= 8 {
                    // There at most 256 colors in the output, regardless of transparency.
                    let mut trans: u32 = 256 /*ignore*/;
                    let mut back_alpha: u32 = 0;

                    cmap_entries = 1u32 << png_ptr.bit_depth;
                    if cmap_entries > image.colormap_entries {
                        return Err(png_ptr.error("gray[8] color-map: too few entries"));
                    }

                    let step = 255 / (cmap_entries - 1);
                    output_processing = PNG_CMAP_NONE;

                    // If there is a tRNS chunk then this either selects a transparent value or, if the output has no
                    // alpha, the background color.
                    if png_ptr.num_trans > 0 {
                        trans = png_ptr.trans_color.gray as u32;

                        if output_format & FORMAT_FLAG_ALPHA == 0 {
                            back_alpha = if output_encoding == P_LINEAR {
                                65535
                            } else {
                                255
                            };
                        }
                    }

                    // png_create_colormap_entry just takes an RGBA and writes the corresponding color-map entry using
                    // the format from 'image', including the required conversion to sRGB or linear as appropriate.
                    let mut val: u32 = 0;
                    for i in 0..cmap_entries {
                        // 'i' is a file value.  While this will result in duplicated entries for 8-bit non-sRGB
                        // encoded files it is necessary to have non-gamma corrected values to do tRNS handling.
                        if i != trans {
                            png_create_colormap_entry(
                                display, png_ptr, fmt, i, val, val, val, 255,
                                P_FILE, /*8-bit with file gamma*/
                            )?;
                        }
                        // Else this entry is transparent.  The colors don't matter if there is an alpha channel
                        // (back_alpha == 0), but it does no harm to pass them in; the values are not set above so
                        // this passes in white.
                        //
                        // NOTE: this preserves the full precision of the application supplied background color when
                        // it is used.
                        else {
                            png_create_colormap_entry(
                                display,
                                png_ptr,
                                fmt,
                                i,
                                back_r,
                                back_g,
                                back_b,
                                back_alpha,
                                output_encoding,
                            )?;
                        }
                        val = val.wrapping_add(step);
                    }

                    // We need libpng to preserve the original encoding.
                    data_encoding = P_FILE;

                    // The rows from libpng, while technically gray values, are now also color-map indices; however,
                    // they may need to be expanded to 1 byte per pixel.  This is what png_set_packing does.
                    if png_ptr.bit_depth < 8 {
                        png_ptr.set_packing();
                    }
                } else {
                    // bit depth is 16
                    // The 16-bit input values can be converted directly to 8-bit gamma encoded values; however, if a
                    // tRNS chunk is present 257 color-map entries are required.  This means that the extra entry
                    // requires special processing; add an alpha channel, sacrifice gray level 254 and convert
                    // transparent (alpha==0) entries to that.
                    data_encoding = P_SRGB;

                    if PNG_GRAY_COLORMAP_ENTRIES > image.colormap_entries {
                        return Err(png_ptr.error("gray[16] color-map: too few entries"));
                    }

                    cmap_entries = make_gray_colormap(display, png_ptr, fmt)?;

                    if png_ptr.num_trans > 0 {
                        let back_alpha: u32;

                        if output_format & FORMAT_FLAG_ALPHA != 0 {
                            back_alpha = 0;
                        } else {
                            if back_r == back_g && back_g == back_b {
                                // Background is gray; no special processing will be required.
                                let mut gray = back_g;

                                if output_encoding == P_LINEAR {
                                    gray = srgb_from_linear(gray.wrapping_mul(255)) as u32;

                                    // And make sure the corresponding palette entry matches.
                                    png_create_colormap_entry(
                                        display, png_ptr, fmt, gray, back_g, back_g, back_g, 65535,
                                        P_LINEAR,
                                    )?;
                                }

                                // The background passed to libpng, however, must be the sRGB value.
                                let c = Color16 {
                                    index: 0, /*unused*/
                                    red: gray as u16,
                                    green: gray as u16,
                                    blue: gray as u16,
                                    gray: gray as u16,
                                };

                                // NOTE: does this work without expanding tRNS to alpha?
                                png_ptr.set_background_fixed(
                                    Some(&c),
                                    PNG_BACKGROUND_GAMMA_SCREEN,
                                    0, /*need_expand*/
                                    0, /*gamma: not used*/
                                )?;

                                output_processing = PNG_CMAP_NONE;
                                break 'sw;
                            }
                            back_alpha = if output_encoding == P_LINEAR {
                                65535
                            } else {
                                255
                            };
                        }

                        // output_processing means that the libpng-processed row will be 8-bit GA and it has to be
                        // processing to single byte color-map values.  Entry 254 is replaced by either a completely
                        // transparent entry or by the background color at full precision (and the background color is
                        // not a simple gray level in this case.)
                        expand_trns = true;
                        output_processing = PNG_CMAP_TRANS;
                        background_index = 254;

                        // And set (overwrite) color-map entry 254 to the actual background color at full precision.
                        png_create_colormap_entry(
                            display,
                            png_ptr,
                            fmt,
                            254,
                            back_r,
                            back_g,
                            back_b,
                            back_alpha,
                            output_encoding,
                        )?;
                    } else {
                        output_processing = PNG_CMAP_NONE;
                    }
                }
            }

            PNG_COLOR_TYPE_GRAY_ALPHA => {
                // 8-bit or 16-bit PNG with two channels - gray and alpha.  A minimum of 65536 combinations.  If,
                // however, the alpha channel is to be removed there are only 256 possibilities if the background is
                // gray.  (Otherwise there is a subset of the 65536 possibilities defined by the triangle between
                // black, white and the background color.)
                //
                // Reduce 16-bit files to 8-bit and sRGB encode the result.  No need to worry about tRNS matching -
                // tRNS is ignored if there is an alpha channel.
                data_encoding = P_SRGB;

                if output_format & FORMAT_FLAG_ALPHA != 0 {
                    if PNG_GA_COLORMAP_ENTRIES > image.colormap_entries {
                        return Err(png_ptr.error("gray+alpha color-map: too few entries"));
                    }

                    cmap_entries = make_ga_colormap(display, png_ptr, fmt)?;

                    background_index = PNG_CMAP_GA_BACKGROUND;
                    output_processing = PNG_CMAP_GA;
                } else {
                    // alpha is removed
                    // Alpha must be removed as the PNG data is processed when the background is a color because the G
                    // and A channels are independent and the vector addition (non-parallel vectors) is a 2-D
                    // problem.
                    //
                    // If the background is gray, however, we only need a 256 entry gray level color map.  It is
                    // sufficient to make the entry generated for the background color be exactly the color
                    // specified.
                    if output_format & FORMAT_FLAG_COLOR == 0
                        || (back_r == back_g && back_g == back_b)
                    {
                        // Background is gray; no special processing will be required.
                        let mut gray = back_g;

                        if PNG_GRAY_COLORMAP_ENTRIES > image.colormap_entries {
                            return Err(png_ptr.error("gray-alpha color-map: too few entries"));
                        }

                        cmap_entries = make_gray_colormap(display, png_ptr, fmt)?;

                        if output_encoding == P_LINEAR {
                            gray = srgb_from_linear(gray.wrapping_mul(255)) as u32;

                            // And make sure the corresponding palette entry matches.
                            png_create_colormap_entry(
                                display, png_ptr, fmt, gray, back_g, back_g, back_g, 65535,
                                P_LINEAR,
                            )?;
                        }

                        // The background passed to libpng, however, must be the sRGB value.
                        let c = Color16 {
                            index: 0, /*unused*/
                            red: gray as u16,
                            green: gray as u16,
                            blue: gray as u16,
                            gray: gray as u16,
                        };

                        png_ptr.set_background_fixed(
                            Some(&c),
                            PNG_BACKGROUND_GAMMA_SCREEN,
                            0, /*need_expand*/
                            0, /*gamma: not used*/
                        )?;

                        output_processing = PNG_CMAP_NONE;
                    } else {
                        // This is the same as png_make_ga_colormap, above, except that the entries are all opaque.
                        if PNG_GA_COLORMAP_ENTRIES > image.colormap_entries {
                            return Err(png_ptr.error("ga-alpha color-map: too few entries"));
                        }

                        let mut i: u32 = 0;
                        while i < 231 {
                            let gray = (i * 256 + 115) / 231;
                            png_create_colormap_entry(
                                display, png_ptr, fmt, i, gray, gray, gray, 255, P_SRGB,
                            )?;
                            i += 1;
                        }

                        // NOTE: this preserves the full precision of the application background color.
                        background_index = i;
                        png_create_colormap_entry(
                            display,
                            png_ptr,
                            fmt,
                            i,
                            back_r,
                            back_g,
                            back_b,
                            if output_encoding == P_LINEAR {
                                65535
                            } else {
                                255
                            },
                            output_encoding,
                        )?;
                        i += 1;

                        // For non-opaque input composite on the sRGB background - this requires inverting the
                        // encoding for each component.  The input is still converted to the sRGB encoding because
                        // this is a reasonable approximate to the logarithmic curve of human visual sensitivity, at
                        // least over the narrow range which PNG represents.  Consequently 'G' is always sRGB
                        // encoded, while 'A' is linear.  We need the linear background colors.
                        if output_encoding == P_SRGB {
                            // else already linear
                            // This may produce a value not exactly matching the background, but that's ok because
                            // these numbers are only used when alpha != 0
                            back_r = srgb_table(back_r);
                            back_g = srgb_table(back_g);
                            back_b = srgb_table(back_b);
                        }

                        for a in 1..5u32 {
                            // PNG_sRGB_FROM_LINEAR expects a 16-bit linear value scaled by an 8-bit alpha value
                            // (0..255).
                            let alpha: u32 = 51 * a;
                            let back_rx = (255 - alpha).wrapping_mul(back_r);
                            let back_gx = (255 - alpha).wrapping_mul(back_g);
                            let back_bx = (255 - alpha).wrapping_mul(back_b);

                            for g in 0..6u32 {
                                let gray = srgb_table(g * 51).wrapping_mul(alpha);

                                png_create_colormap_entry(
                                    display,
                                    png_ptr,
                                    fmt,
                                    i,
                                    srgb_from_linear(gray.wrapping_add(back_rx)) as u32,
                                    srgb_from_linear(gray.wrapping_add(back_gx)) as u32,
                                    srgb_from_linear(gray.wrapping_add(back_bx)) as u32,
                                    255,
                                    P_SRGB,
                                )?;
                                i += 1;
                            }
                        }

                        cmap_entries = i;
                        output_processing = PNG_CMAP_GA;
                    }
                }
            }

            PNG_COLOR_TYPE_RGB | PNG_COLOR_TYPE_RGB_ALPHA => {
                // Exclude the case where the output is gray; we can always handle this with the cases above.
                if output_format & FORMAT_FLAG_COLOR == 0 {
                    // The color-map will be grayscale, so we may as well convert the input RGB values to a simple
                    // grayscale and use the grayscale code above.
                    //
                    // NOTE: calling this apparently damages the recognition of the transparent color in background
                    // color handling; call png_set_tRNS_to_alpha before png_set_background_fixed.
                    png_ptr.set_rgb_to_gray_fixed(PNG_ERROR_ACTION_NONE, -1, -1)?;
                    data_encoding = P_SRGB;

                    // The output will now be one or two 8-bit gray or gray+alpha channels.  The more complex case
                    // arises when the input has alpha.
                    if (png_ptr.color_type == PNG_COLOR_TYPE_RGB_ALPHA || png_ptr.num_trans > 0)
                        && output_format & FORMAT_FLAG_ALPHA != 0
                    {
                        // Both input and output have an alpha channel, so no background processing is required; just
                        // map the GA bytes to the right color-map entry.
                        expand_trns = true;

                        if PNG_GA_COLORMAP_ENTRIES > image.colormap_entries {
                            return Err(png_ptr.error("rgb[ga] color-map: too few entries"));
                        }

                        cmap_entries = make_ga_colormap(display, png_ptr, fmt)?;
                        background_index = PNG_CMAP_GA_BACKGROUND;
                        output_processing = PNG_CMAP_GA;
                    } else {
                        let gamma = png_ptr.resolve_file_gamma();

                        // Either the input or the output has no alpha channel, so there will be no non-opaque pixels
                        // in the color-map; it will just be grayscale.
                        if PNG_GRAY_COLORMAP_ENTRIES > image.colormap_entries {
                            return Err(png_ptr.error("rgb[gray] color-map: too few entries"));
                        }

                        // Ideally this code would use libpng to do the gamma correction, but if an input alpha
                        // channel is to be removed we will hit the libpng bug in gamma+compose+rgb-to-gray (the
                        // double gamma correction bug).  Fix this by dropping the gamma correction in this case and
                        // doing it in the palette; this will result in duplicate palette entries, but that's better
                        // than the alternative of double gamma correction.
                        //
                        // NOTE: PNGv3: check the resolved result of all the potentially different colour space
                        // chunks.
                        if (png_ptr.color_type == PNG_COLOR_TYPE_RGB_ALPHA || png_ptr.num_trans > 0)
                            && png_gamma_not_srgb(gamma)
                        {
                            cmap_entries = make_gray_file_colormap(display, png_ptr, fmt)?;
                            data_encoding = P_FILE;
                        } else {
                            cmap_entries = make_gray_colormap(display, png_ptr, fmt)?;
                        }

                        // But if the input has alpha or transparency it must be removed
                        if png_ptr.color_type == PNG_COLOR_TYPE_RGB_ALPHA || png_ptr.num_trans > 0 {
                            let mut gray = back_g;

                            // We need to ensure that the application background exists in the colormap and that
                            // completely transparent pixels map to it.  Achieve this simply by ensuring that the
                            // entry selected for the background really is the background color.
                            if data_encoding == P_FILE {
                                // from the fixup above
                                // The app supplied a gray which is in output_encoding, we need to convert it to a
                                // value of the input (P_FILE) encoding then set this palette entry to the required
                                // output encoding.
                                if output_encoding == P_SRGB {
                                    gray = srgb_table(gray); // now P_LINEAR
                                }

                                gray = div257(gamma_16bit_correct(gray, gamma) as u32);
                                // now P_FILE

                                // And make sure the corresponding palette entry contains exactly the required sRGB
                                // value.
                                png_create_colormap_entry(
                                    display,
                                    png_ptr,
                                    fmt,
                                    gray,
                                    back_g,
                                    back_g,
                                    back_g,
                                    0, /*unused*/
                                    output_encoding,
                                )?;
                            } else if output_encoding == P_LINEAR {
                                gray = srgb_from_linear(gray.wrapping_mul(255)) as u32;

                                // And make sure the corresponding palette entry matches.
                                png_create_colormap_entry(
                                    display, png_ptr, fmt, gray, back_g, back_g, back_g, 0,
                                    /*unused*/ P_LINEAR,
                                )?;
                            }

                            // The background passed to libpng, however, must be the output (normally sRGB) value.
                            let c = Color16 {
                                index: 0, /*unused*/
                                red: gray as u16,
                                green: gray as u16,
                                blue: gray as u16,
                                gray: gray as u16,
                            };

                            // NOTE: the following is apparently a bug in libpng. Without it the transparent color
                            // recognition in png_set_background_fixed seems to go wrong.
                            expand_trns = true;
                            png_ptr.set_background_fixed(
                                Some(&c),
                                PNG_BACKGROUND_GAMMA_SCREEN,
                                0, /*need_expand*/
                                0, /*gamma: not used*/
                            )?;
                        }

                        output_processing = PNG_CMAP_NONE;
                    }
                } else {
                    // output is color
                    // We could use png_quantize here so long as there is no transparent color or alpha;
                    // png_quantize ignores alpha.  Easier overall just to do it once and using PNG_DIV51 on the 6x6x6
                    // reduced RGB cube.  Consequently we always want libpng to produce sRGB data.
                    data_encoding = P_SRGB;

                    // Is there any transparency or alpha?
                    if png_ptr.color_type == PNG_COLOR_TYPE_RGB_ALPHA || png_ptr.num_trans > 0 {
                        // Is there alpha in the output too?  If so all four channels are processed into a special RGB
                        // cube with alpha support.
                        if output_format & FORMAT_FLAG_ALPHA != 0 {
                            if PNG_RGB_COLORMAP_ENTRIES + 1 + 27 > image.colormap_entries {
                                return Err(png_ptr.error("rgb+alpha color-map: too few entries"));
                            }

                            cmap_entries = make_rgb_colormap(display, png_ptr, fmt)?;

                            // Add a transparent entry.
                            png_create_colormap_entry(
                                display,
                                png_ptr,
                                fmt,
                                cmap_entries,
                                255,
                                255,
                                255,
                                0,
                                P_SRGB,
                            )?;

                            // This is stored as the background index for the processing algorithm.
                            background_index = cmap_entries;
                            cmap_entries += 1;

                            // Add 27 r,g,b entries each with alpha 0.5.
                            let mut r: u32 = 0;
                            while r < 256 {
                                let mut g: u32 = 0;
                                while g < 256 {
                                    // This generates components with the values 0, 127 and 255
                                    let mut b: u32 = 0;
                                    while b < 256 {
                                        png_create_colormap_entry(
                                            display,
                                            png_ptr,
                                            fmt,
                                            cmap_entries,
                                            r,
                                            g,
                                            b,
                                            128,
                                            P_SRGB,
                                        )?;
                                        cmap_entries += 1;
                                        b = (b << 1) | 0x7f;
                                    }
                                    g = (g << 1) | 0x7f;
                                }
                                r = (r << 1) | 0x7f;
                            }

                            expand_trns = true;
                            output_processing = PNG_CMAP_RGB_ALPHA;
                        } else {
                            // Alpha/transparency must be removed.  The background must exist in the color map
                            // (achieved by setting adding it after the 666 color-map).  If the standard processing
                            // code will pick up this entry automatically that's all that is required; libpng can be
                            // called to do the background processing.
                            let sample_size = image_sample_size(output_format) as usize;

                            if PNG_RGB_COLORMAP_ENTRIES + 1 + 27 > image.colormap_entries {
                                return Err(png_ptr.error("rgb-alpha color-map: too few entries"));
                            }

                            cmap_entries = make_rgb_colormap(display, png_ptr, fmt)?;

                            png_create_colormap_entry(
                                display,
                                png_ptr,
                                fmt,
                                cmap_entries,
                                back_r,
                                back_g,
                                back_b,
                                0, /*unused*/
                                output_encoding,
                            )?;

                            let (mut r, mut g, mut b): (u32, u32, u32);
                            if output_encoding == P_LINEAR {
                                r = srgb_from_linear(back_r.wrapping_mul(255)) as u32;
                                g = srgb_from_linear(back_g.wrapping_mul(255)) as u32;
                                b = srgb_from_linear(back_b.wrapping_mul(255)) as u32;
                            } else {
                                r = back_r;
                                g = back_g;
                                b = back_b;
                            }

                            // Compare the newly-created color-map entry with the one the PNG_CMAP_RGB algorithm will
                            // use.  If the two entries don't match, add the new one and set this as the background
                            // index.
                            let differs = {
                                let cm = display.colormap.as_deref().unwrap_or(&[]);
                                let a0 = sample_size * cmap_entries as usize;
                                let b0 = sample_size * rgb_index(r, g, b) as usize;
                                match (cm.get(a0..a0 + sample_size), cm.get(b0..b0 + sample_size)) {
                                    (Some(x), Some(y)) => x != y,
                                    _ => return Err(png_ptr.error("color-map index out of range")),
                                }
                            };
                            if differs {
                                // The background color must be added.
                                background_index = cmap_entries;
                                cmap_entries += 1;

                                // Add 27 r,g,b entries each with created by composing with the background at alpha
                                // 0.5.
                                r = 0;
                                while r < 256 {
                                    g = 0;
                                    while g < 256 {
                                        // This generates components with the values 0, 127 and 255
                                        b = 0;
                                        while b < 256 {
                                            let cr = png_colormap_compose(
                                                display,
                                                png_ptr,
                                                r,
                                                P_SRGB,
                                                128,
                                                back_r,
                                                output_encoding,
                                            )?;
                                            let cg = png_colormap_compose(
                                                display,
                                                png_ptr,
                                                g,
                                                P_SRGB,
                                                128,
                                                back_g,
                                                output_encoding,
                                            )?;
                                            let cb = png_colormap_compose(
                                                display,
                                                png_ptr,
                                                b,
                                                P_SRGB,
                                                128,
                                                back_b,
                                                output_encoding,
                                            )?;
                                            png_create_colormap_entry(
                                                display,
                                                png_ptr,
                                                fmt,
                                                cmap_entries,
                                                cr,
                                                cg,
                                                cb,
                                                0, /*unused*/
                                                output_encoding,
                                            )?;
                                            cmap_entries += 1;
                                            b = (b << 1) | 0x7f;
                                        }
                                        g = (g << 1) | 0x7f;
                                    }
                                    r = (r << 1) | 0x7f;
                                }

                                expand_trns = true;
                                output_processing = PNG_CMAP_RGB_ALPHA;
                            } else {
                                // background color is in the standard color-map
                                let c = Color16 {
                                    index: 0, /*unused*/
                                    red: back_r as u16,
                                    gray: back_g as u16,
                                    green: back_g as u16,
                                    blue: back_b as u16,
                                };

                                png_ptr.set_background_fixed(
                                    Some(&c),
                                    PNG_BACKGROUND_GAMMA_SCREEN,
                                    0, /*need_expand*/
                                    0, /*gamma: not used*/
                                )?;

                                output_processing = PNG_CMAP_RGB;
                            }
                        }
                    } else {
                        // no alpha or transparency in the input
                        // Alpha in the output is irrelevant, simply map the opaque input pixels to the 6x6x6
                        // color-map.
                        if PNG_RGB_COLORMAP_ENTRIES > image.colormap_entries {
                            return Err(png_ptr.error("rgb color-map: too few entries"));
                        }

                        cmap_entries = make_rgb_colormap(display, png_ptr, fmt)?;
                        output_processing = PNG_CMAP_RGB;
                    }
                }
            }

            PNG_COLOR_TYPE_PALETTE => {
                // It's already got a color-map.  It may be necessary to eliminate the tRNS entries though.
                let mut num_trans = png_ptr.num_trans as u32;
                let trans: Option<Vec<u8>> = if num_trans > 0 {
                    Some(png_ptr.trans_alpha.clone())
                } else {
                    None
                };
                let colormap: Vec<Color> = png_ptr.palette.clone();
                let do_background = trans.is_some() && output_format & FORMAT_FLAG_ALPHA == 0;

                // Just in case:
                if trans.is_none() {
                    num_trans = 0;
                }

                output_processing = PNG_CMAP_NONE;
                data_encoding = P_FILE; // Don't change from color-map indices
                cmap_entries = png_ptr.num_palette as u32;
                if cmap_entries > 256 {
                    cmap_entries = 256;
                }

                if cmap_entries > image.colormap_entries {
                    return Err(png_ptr.error("palette color-map: too few entries"));
                }

                let trans_at = |i: u32| -> u32 {
                    trans
                        .as_ref()
                        .and_then(|t| t.get(i as usize))
                        .copied()
                        .unwrap_or(255) as u32
                };
                let pal_at =
                    |i: u32| -> Color { colormap.get(i as usize).copied().unwrap_or_default() };

                for i in 0..cmap_entries {
                    if do_background && i < num_trans && trans_at(i) < 255 {
                        if trans_at(i) == 0 {
                            png_create_colormap_entry(
                                display,
                                png_ptr,
                                fmt,
                                i,
                                back_r,
                                back_g,
                                back_b,
                                0,
                                output_encoding,
                            )?;
                        } else {
                            // Must compose the PNG file color in the color-map entry on the sRGB color in 'back'.
                            let p = pal_at(i);
                            let t = trans_at(i);
                            let cr = png_colormap_compose(
                                display,
                                png_ptr,
                                p.red as u32,
                                P_FILE,
                                t,
                                back_r,
                                output_encoding,
                            )?;
                            let cg = png_colormap_compose(
                                display,
                                png_ptr,
                                p.green as u32,
                                P_FILE,
                                t,
                                back_g,
                                output_encoding,
                            )?;
                            let cb = png_colormap_compose(
                                display,
                                png_ptr,
                                p.blue as u32,
                                P_FILE,
                                t,
                                back_b,
                                output_encoding,
                            )?;
                            png_create_colormap_entry(
                                display,
                                png_ptr,
                                fmt,
                                i,
                                cr,
                                cg,
                                cb,
                                if output_encoding == P_LINEAR {
                                    t * 257
                                } else {
                                    t
                                },
                                output_encoding,
                            )?;
                        }
                    } else {
                        let p = pal_at(i);
                        png_create_colormap_entry(
                            display,
                            png_ptr,
                            fmt,
                            i,
                            p.red as u32,
                            p.green as u32,
                            p.blue as u32,
                            if i < num_trans { trans_at(i) } else { 255 },
                            P_FILE, /*8-bit*/
                        )?;
                    }
                }

                // The PNG data may have indices packed in fewer than 8 bits, it must be expanded if so.
                if png_ptr.bit_depth < 8 {
                    png_ptr.set_packing();
                }
            }

            _ => {
                return Err(png_ptr.error("invalid PNG color type"));
                // NOT REACHED
            }
        }
    }

    // Now deal with the output processing
    if expand_trns && png_ptr.num_trans > 0 && png_ptr.color_type & PNG_COLOR_MASK_ALPHA == 0 {
        png_ptr.set_tRNS_to_alpha()?;
    }

    match data_encoding {
        P_SRGB | P_FILE => {
            if data_encoding == P_SRGB {
                // Change to 8-bit sRGB
                png_ptr.set_alpha_mode_fixed(PNG_ALPHA_PNG, PNG_GAMMA_sRGB)?;
            }
            if png_ptr.bit_depth > 8 {
                png_ptr.set_scale_16()?;
            }
        }
        _ => return Err(png_ptr.error("bad data option (internal error)")),
    }

    if cmap_entries > 256 || cmap_entries > image.colormap_entries {
        return Err(png_ptr.error("color map overflow (BAD internal error)"));
    }

    image.colormap_entries = cmap_entries;

    // Double check using the recorded background index
    let bad_background = match output_processing {
        PNG_CMAP_NONE => background_index != PNG_CMAP_NONE_BACKGROUND,
        PNG_CMAP_GA => background_index != PNG_CMAP_GA_BACKGROUND,
        PNG_CMAP_TRANS => {
            background_index >= cmap_entries || background_index != PNG_CMAP_TRANS_BACKGROUND
        }
        PNG_CMAP_RGB => background_index != PNG_CMAP_RGB_BACKGROUND,
        PNG_CMAP_RGB_ALPHA => background_index != PNG_CMAP_RGB_ALPHA_BACKGROUND,
        _ => return Err(png_ptr.error("bad processing option (internal error)")),
    };
    if bad_background {
        return Err(png_ptr.error("bad background index (internal error)"));
    }

    display.colormap_processing = output_processing;

    Ok(true /*ok*/)
}

/// Absolute byte offset of the start of image row `y` (`first_row + y * row_step`).
#[inline]
fn row_offset(display: &Display, y: u32) -> usize {
    (display.first_row as isize).wrapping_add((y as isize).wrapping_mul(display.row_step)) as usize
}

/// The pass parameters of an interlaced / non-interlaced image: `(startx, stepx, y, stepy)` (in pixels) or `None` when
/// the pass is empty for a short image.
fn pass_params(interlaced: bool, width: u32, pass: i32) -> Option<(u32, u32, u32, u32)> {
    if interlaced {
        // The row may be empty for a short image:
        if png_pass_cols(width, pass as u32) == 0 {
            return None;
        }
        Some((
            png_pass_start_col(pass as u32),
            png_pass_col_offset(pass as u32),
            png_pass_start_row(pass as u32),
            png_pass_row_offset(pass as u32),
        ))
    } else {
        Some((0, 1, 0, 1))
    }
}

/// The `switch (png_ptr->interlaced)` that selects the number of passes.
fn interlace_passes(png_ptr: &mut Png) -> Result<i32> {
    match png_ptr.interlaced as i32 {
        PNG_INTERLACE_NONE => Ok(1),
        PNG_INTERLACE_ADAM7 => Ok(PNG_INTERLACE_ADAM7_PASSES),
        _ => Err(png_ptr.error("unknown interlace type")),
    }
}

/// The final part of the color-map read called from png_image_finish_read.
// C: pngread.c:png_image_read_and_map
fn png_image_read_and_map(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;

    // Called when the libpng data must be transformed into the color-mapped form.  There is a local row buffer in
    // display->local and this routine must do the interlace handling.
    let passes = interlace_passes(png_ptr)?;

    {
        let height = image.height;
        let width = image.width;
        let proc_ = display.colormap_processing;
        let interlaced = png_ptr.interlaced as i32 == PNG_INTERLACE_ADAM7;

        for pass in 0..passes {
            let (startx, stepx, mut y, stepy) = match pass_params(interlaced, width, pass) {
                Some(p) => p,
                None => continue,
            };

            while y < height {
                let base = row_offset(display, y);
                let row_end = base + width as usize;

                // Read the libpng data into the temporary buffer.
                png_ptr.read_row(Some(&mut display.local_row[..]), None)?;

                // Now process the row according to the processing option, note that the caller verifies that the
                // format of the libpng output data is as required.
                let inrow = &display.local_row;
                let out = &mut *display.buffer;
                let mut ip = 0usize;
                let mut o = base + startx as usize;
                match proc_ {
                    PNG_CMAP_GA => {
                        while o < row_end {
                            // The data is always in the PNG order
                            let gray = inrow[ip] as u32;
                            let alpha = inrow[ip + 1] as u32;
                            ip += 2;
                            let entry;

                            // NOTE: this code is copied as a comment in make_ga_colormap above.  Please update the
                            // comment if you change this code!
                            if alpha > 229 {
                                // opaque
                                entry = (231 * gray + 128) >> 8;
                            } else if alpha < 26 {
                                // transparent
                                entry = 231;
                            } else {
                                // partially opaque
                                entry = 226 + 6 * div51(alpha) + div51(gray);
                            }

                            out[o] = entry as u8;
                            o += stepx as usize;
                        }
                    }

                    PNG_CMAP_TRANS => {
                        while o < row_end {
                            let gray = inrow[ip];
                            let alpha = inrow[ip + 1];
                            ip += 2;

                            if alpha == 0 {
                                out[o] = PNG_CMAP_TRANS_BACKGROUND as u8;
                            } else if gray as u32 != PNG_CMAP_TRANS_BACKGROUND {
                                out[o] = gray;
                            } else {
                                out[o] = (PNG_CMAP_TRANS_BACKGROUND + 1) as u8;
                            }
                            o += stepx as usize;
                        }
                    }

                    PNG_CMAP_RGB => {
                        while o < row_end {
                            out[o] = rgb_index(
                                inrow[ip] as u32,
                                inrow[ip + 1] as u32,
                                inrow[ip + 2] as u32,
                            ) as u8;
                            ip += 3;
                            o += stepx as usize;
                        }
                    }

                    PNG_CMAP_RGB_ALPHA => {
                        while o < row_end {
                            let alpha = inrow[ip + 3] as u32;

                            // Because the alpha entries only hold alpha==0.5 values split the processing at
                            // alpha==0.25 (64) and 0.75 (196).
                            if alpha >= 196 {
                                out[o] = rgb_index(
                                    inrow[ip] as u32,
                                    inrow[ip + 1] as u32,
                                    inrow[ip + 2] as u32,
                                ) as u8;
                            } else if alpha < 64 {
                                out[o] = PNG_CMAP_RGB_ALPHA_BACKGROUND as u8;
                            } else {
                                // Likewise there are three entries for each of r, g and b.  We could select the entry
                                // by popcount on the top two bits on those architectures that support it, this is
                                // what the code below does, crudely.
                                let mut back_i: u32 = PNG_CMAP_RGB_ALPHA_BACKGROUND + 1;

                                // Here are how the values map:
                                //
                                // 0x00 .. 0x3f -> 0
                                // 0x40 .. 0xbf -> 1
                                // 0xc0 .. 0xff -> 2
                                //
                                // So, as above with the explicit alpha checks, the breakpoints are at 64 and 196.
                                if inrow[ip] & 0x80 != 0 {
                                    back_i += 9; // red
                                }
                                if inrow[ip] & 0x40 != 0 {
                                    back_i += 9;
                                }
                                if inrow[ip + 1] & 0x80 != 0 {
                                    back_i += 3; // green
                                }
                                if inrow[ip + 1] & 0x40 != 0 {
                                    back_i += 3;
                                }
                                if inrow[ip + 2] & 0x80 != 0 {
                                    back_i += 1; // blue
                                }
                                if inrow[ip + 2] & 0x40 != 0 {
                                    back_i += 1;
                                }

                                out[o] = back_i as u8;
                            }

                            ip += 4;
                            o += stepx as usize;
                        }
                    }

                    _ => {}
                }
                y += stepy;
            }
        }
    }

    Ok(true)
}

/// Compute `first_row` / `row_step` for the output buffer (`display->first_row`, `display->row_step`), handling a
/// negative stride: `row_step` is the byte step, and a negative step starts at the last row.
fn setup_rows(image_height: u32, display: &mut Display, comp_size: isize) {
    let mut first_row: usize = 0;
    let row_step: isize = (display.row_stride as isize) * comp_size;

    // The following adjustment is to ensure that calculations are correct, regardless whether row_step is positive or
    // negative.
    if row_step < 0 {
        first_row += (image_height as usize)
            .wrapping_sub(1)
            .wrapping_mul((-row_step) as usize);
    }

    display.first_row = first_row;
    display.row_step = row_step;
}

// C: pngread.c:png_image_read_colormapped
fn png_image_read_colormapped(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;
    let info_ptr = &mut ctl.info;

    let mut passes: i32 = 0; // As a flag

    png_image_skip_unused_chunks(png_ptr)?;

    // Update the 'info' structure and make sure the result is as required; first make sure to turn on the interlace
    // handling if it will be required (because it can't be turned on *after* the call to png_read_update_info!)
    if display.colormap_processing == PNG_CMAP_NONE {
        passes = png_ptr.set_interlace_handling();
    }

    png_ptr.read_update_info(info_ptr)?;

    // The expected output can be deduced from the colormap_processing option.
    let ok = match display.colormap_processing {
        PNG_CMAP_NONE => {
            // Output must be one channel and one byte per pixel, the output encoding can be anything.
            (info_ptr.color_type == PNG_COLOR_TYPE_PALETTE
                || info_ptr.color_type == PNG_COLOR_TYPE_GRAY)
                && info_ptr.bit_depth == 8
        }

        PNG_CMAP_TRANS | PNG_CMAP_GA => {
            // Output must be two channels and the 'G' one must be sRGB, the latter can be checked with an exact
            // number because it should have been set to this number above!
            info_ptr.color_type == PNG_COLOR_TYPE_GRAY_ALPHA
                && info_ptr.bit_depth == 8
                && png_ptr.screen_gamma == PNG_GAMMA_sRGB
                && image.colormap_entries == 256
        }

        PNG_CMAP_RGB => {
            // Output must be 8-bit sRGB encoded RGB
            info_ptr.color_type == PNG_COLOR_TYPE_RGB
                && info_ptr.bit_depth == 8
                && png_ptr.screen_gamma == PNG_GAMMA_sRGB
                && image.colormap_entries == 216
        }

        PNG_CMAP_RGB_ALPHA => {
            // Output must be 8-bit sRGB encoded RGBA
            info_ptr.color_type == PNG_COLOR_TYPE_RGB_ALPHA
                && info_ptr.bit_depth == 8
                && png_ptr.screen_gamma == PNG_GAMMA_sRGB
                && image.colormap_entries == 244 /* 216 + 1 + 27 */
        }

        _ => false,
    };
    if !ok {
        return Err(png_ptr.error("bad color-map processing (internal error)"));
    }

    // Now read the rows.  Do this here if it is possible to read directly into the output buffer, otherwise allocate
    // a local row buffer of the maximum size libpng requires and call the relevant processing routine safely.
    setup_rows(image.height, display, 1);

    if passes == 0 {
        let rowbytes = info_ptr.rowbytes;
        display.local_row = vec![0u8; rowbytes];
        let result = image.safe_execute(|image| png_image_read_and_map(image, display));
        display.local_row = Vec::new();

        Ok(result)
    } else {
        let row_step = display.row_step;

        passes -= 1;
        while passes >= 0 {
            let mut row = display.first_row as isize;
            let mut y = image.height;

            while y > 0 {
                png_ptr.read_row(Some(&mut display.buffer[row as usize..]), None)?;
                row = row.wrapping_add(row_step);
                y -= 1;
            }
            passes -= 1;
        }

        Ok(true)
    }
}

/// Row reading for interlaced 16-to-8 bit depth conversion with local buffer.
// C: pngread.c:png_image_read_direct_scaled
fn png_image_read_direct_scaled(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;
    let info_ptr = &mut ctl.info;
    let row_step = display.row_step;
    let row_bytes = info_ptr.rowbytes;

    // Handle interlacing.
    let mut passes = interlace_passes(png_ptr)?;

    // Read each pass using local_row as intermediate buffer.
    passes -= 1;
    while passes >= 0 {
        let mut y = image.height;
        let mut output_row = display.first_row as isize;

        while y > 0 {
            // Read into local_row (gets transformed 8-bit data).
            png_ptr.read_row(Some(&mut display.local_row[..]), None)?;

            // Copy from local_row to user buffer.  Use row_bytes (i.e. the actual size in bytes of the row data) for
            // copying into output_row. Use row_step for advancing output_row, to respect the caller's stride for
            // padding or negative (bottom-up) layouts.
            let o = output_row as usize;
            display.buffer[o..o + row_bytes].copy_from_slice(&display.local_row[..row_bytes]);
            output_row = output_row.wrapping_add(row_step);
            y -= 1;
        }
        passes -= 1;
    }

    Ok(true)
}

/// Just the row reading part of png_image_read.
// C: pngread.c:png_image_read_composite
fn png_image_read_composite(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;

    let passes = interlace_passes(png_ptr)?;

    {
        let height = image.height;
        let width = image.width;
        let channels: u32 = if image.format & FORMAT_FLAG_COLOR != 0 {
            3
        } else {
            1
        };
        let optimize_alpha = png_ptr.flags & PNG_FLAG_OPTIMIZE_ALPHA != 0;
        let interlaced = png_ptr.interlaced as i32 == PNG_INTERLACE_ADAM7;

        for pass in 0..passes {
            let (startx, stepx, mut y, stepy) = match pass_params(interlaced, width, pass) {
                Some((sx, stx, y, sty)) => (sx * channels, stx * channels, y, sty),
                None => continue,
            };

            while y < height {
                // Read the row, which is packed:
                png_ptr.read_row(Some(&mut display.local_row[..]), None)?;

                let base = row_offset(display, y);
                let row_end = base + (width * channels) as usize;
                let inrow = &display.local_row;
                let out = &mut *display.buffer;
                let mut ip = 0usize;

                // Now do the composition on each pixel in this row.
                let mut o = base + startx as usize;
                while o < row_end {
                    let alpha = inrow[ip + channels as usize];

                    if alpha > 0 {
                        // else no change to the output
                        for c in 0..channels as usize {
                            let mut component = inrow[ip + c] as u32;

                            if alpha < 255 {
                                // else just use component
                                if optimize_alpha {
                                    // This is PNG_OPTIMIZED_ALPHA, the component value is a linear 8-bit value.
                                    // Combine this with the current outrow[c] value which is sRGB encoded.
                                    // Arithmetic here is 16-bits to preserve the output values correctly.
                                    component = component.wrapping_mul(257 * 255); // =65535
                                    component = component.wrapping_add(
                                        (255 - alpha as u32)
                                            .wrapping_mul(srgb_table(out[o + c] as u32)),
                                    );

                                    // Clamp to the valid range to defend against unforeseen cases where the data
                                    // might be sRGB instead of linear premultiplied.  (Belt-and-suspenders for
                                    // CVE-2025-66293.)
                                    if component > 255 * 65535 {
                                        component = 255 * 65535;
                                    }

                                    // So 'component' is scaled by 255*65535 and is therefore appropriate for the
                                    // sRGB-to-linear conversion table.
                                    component = srgb_from_linear(component) as u32;
                                } else {
                                    // Compositing was already done on the palette entries.  The data is sRGB
                                    // premultiplied on black.  Composite with the background in sRGB space.  This is
                                    // not gamma-correct, but matches what was done to the palette.
                                    let background = out[o + c] as u32;
                                    component = component.wrapping_add(
                                        ((255 - alpha as u32) * background + 127) / 255,
                                    );
                                    if component > 255 {
                                        component = 255;
                                    }
                                }
                            }

                            out[o + c] = component as u8;
                        }
                    }

                    ip += channels as usize + 1; // components and alpha channel
                    o += stepx as usize;
                }
                y += stepy;
            }
        }
    }

    Ok(true)
}

/// The do_local_background case; called when all of PNG_RGB_TO_GRAY, PNG_COMPOSITE and PNG_GAMMA are to be done.
// C: pngread.c:png_image_read_background
fn png_image_read_background(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;
    let info_ptr = &mut ctl.info;
    let height = image.height;
    let width = image.width;

    // Double check the convoluted logic below.  We expect to get here with libpng doing rgb to gray and gamma
    // correction but background processing left to the png_image_read_background function.  The rows libpng produce
    // might be 8 or 16-bit but should always have two channels; gray plus alpha.
    if png_ptr.transformations & PNG_RGB_TO_GRAY == 0 {
        return Err(png_ptr.error("lost rgb to gray"));
    }

    if png_ptr.transformations & PNG_COMPOSE != 0 {
        return Err(png_ptr.error("unexpected compose"));
    }

    if info_ptr.channels != 2 {
        return Err(png_ptr.error("lost/gained channels"));
    }

    // Expect the 8-bit case to always remove the alpha channel
    if image.format & FORMAT_FLAG_LINEAR == 0 && image.format & FORMAT_FLAG_ALPHA != 0 {
        return Err(png_ptr.error("unexpected 8-bit transformation"));
    }

    let passes = interlace_passes(png_ptr)?;
    let interlaced = png_ptr.interlaced as i32 == PNG_INTERLACE_ADAM7;

    // Use direct access to info_ptr here because otherwise the simplified API would require PNG_EASY_ACCESS_SUPPORTED
    // (just for this.)  Note this is checking the value after libpng expansions, not the original value in the PNG.
    match info_ptr.bit_depth {
        8 => {
            // 8-bit sRGB gray values with an alpha channel; the alpha channel is to be removed by composing on a
            // background: either the row if display->background is NULL or display->background->green if not.
            // Unlike the code above ALPHA_OPTIMIZED has *not* been done.
            for pass in 0..passes {
                let (startx, stepx, mut y, stepy) = match pass_params(interlaced, width, pass) {
                    Some(p) => p,
                    None => continue,
                };

                if display.background.is_none() {
                    while y < height {
                        // Read the row, which is packed:
                        png_ptr.read_row(Some(&mut display.local_row[..]), None)?;

                        let base = row_offset(display, y);
                        let row_end = base + width as usize;
                        let inrow = &display.local_row;
                        let out = &mut *display.buffer;
                        let mut ip = 0usize;

                        // Now do the composition on each pixel in this row.
                        let mut o = base + startx as usize;
                        while o < row_end {
                            let alpha = inrow[ip + 1];

                            if alpha > 0 {
                                // else no change to the output
                                let mut component = inrow[ip] as u32;

                                if alpha < 255 {
                                    // else just use component
                                    // Since PNG_OPTIMIZED_ALPHA was not set it is necessary to invert the sRGB
                                    // transfer function and multiply the alpha out.
                                    component = srgb_table(component).wrapping_mul(alpha as u32);
                                    component = component.wrapping_add(
                                        srgb_table(out[o] as u32).wrapping_mul(255 - alpha as u32),
                                    );
                                    component = srgb_from_linear(component) as u32;
                                }

                                out[o] = component as u8;
                            }

                            ip += 2; // gray and alpha channel
                            o += stepx as usize;
                        }
                        y += stepy;
                    }
                } else {
                    // constant background value
                    let background8 = display.background.unwrap_or_default().green;
                    let background: u32 = srgb_table(background8 as u32);

                    while y < height {
                        // Read the row, which is packed:
                        png_ptr.read_row(Some(&mut display.local_row[..]), None)?;

                        let base = row_offset(display, y);
                        let row_end = base + width as usize;
                        let inrow = &display.local_row;
                        let out = &mut *display.buffer;
                        let mut ip = 0usize;

                        // Now do the composition on each pixel in this row.
                        let mut o = base + startx as usize;
                        while o < row_end {
                            let alpha = inrow[ip + 1];

                            if alpha > 0 {
                                // else use background
                                let mut component = inrow[ip] as u32;

                                if alpha < 255 {
                                    // else just use component
                                    component = srgb_table(component).wrapping_mul(alpha as u32);
                                    component = component
                                        .wrapping_add(background.wrapping_mul(255 - alpha as u32));
                                    component = srgb_from_linear(component) as u32;
                                }

                                out[o] = component as u8;
                            } else {
                                out[o] = background8;
                            }

                            ip += 2; // gray and alpha channel
                            o += stepx as usize;
                        }
                        y += stepy;
                    }
                }
            }
        }

        16 => {
            // 16-bit linear with pre-multiplied alpha; the pre-multiplication must still be done and, maybe, the
            // alpha channel removed.  This code also handles the alpha-first option.
            //
            // The division by two is safe because the caller passed in a stride which was multiplied by 2 (below) to
            // get row_step.
            let row_step = display.row_step / 2; // in components
            let first_row16 = display.first_row / 2;
            let preserve_alpha: u32 = if image.format & FORMAT_FLAG_ALPHA != 0 {
                1
            } else {
                0
            };
            let outchannels: u32 = 1 + preserve_alpha;
            let mut swap_alpha: usize = 0;

            if preserve_alpha != 0 && image.format & FORMAT_FLAG_AFIRST != 0 {
                swap_alpha = 1;
            }

            for pass in 0..passes {
                // The 'x' start and step are adjusted to output components here.
                let (startx, stepx, mut y, stepy) = match pass_params(interlaced, width, pass) {
                    Some((sx, stx, y, sty)) => (sx * outchannels, stx * outchannels, y, sty),
                    None => continue,
                };

                while y < height {
                    let base = (first_row16 as isize)
                        .wrapping_add((y as isize).wrapping_mul(row_step))
                        as usize;
                    let row_end = base + (width * outchannels) as usize;

                    // Read the row, which is packed:
                    png_ptr.read_row(Some(&mut display.local_row[..]), None)?;
                    let inrow = &display.local_row;
                    let out = &mut *display.buffer;
                    let mut ip = 0usize;

                    // Now do the pre-multiplication on each pixel in this row.
                    let mut o = base + startx as usize;
                    while o < row_end {
                        let mut component =
                            u16::from_ne_bytes([inrow[2 * ip], inrow[2 * ip + 1]]) as u32;
                        let alpha = u16::from_ne_bytes([inrow[2 * ip + 2], inrow[2 * ip + 3]]);

                        if alpha > 0 {
                            // else 0
                            if alpha < 65535 {
                                // else just use component
                                component = component.wrapping_mul(alpha as u32);
                                component = component.wrapping_add(32767);
                                component /= 65535;
                            }
                        } else {
                            component = 0;
                        }

                        put16(out, o + swap_alpha, component);
                        if preserve_alpha != 0 {
                            put16(out, o + (1 ^ swap_alpha), alpha as u32);
                        }

                        ip += 2; // components and alpha channel
                        o += stepx as usize;
                    }
                    y += stepy;
                }
            }
        }

        _ => return Err(png_ptr.error("unexpected bit depth")),
    }

    Ok(true)
}

/// The guts of png_image_finish_read as a png_safe_execute callback.
// C: pngread.c:png_image_read_direct
fn png_image_read_direct(image: &mut Image, display: &mut Display) -> Result<bool> {
    let ctl = ctl!(image);
    let png_ptr = &mut ctl.png;
    let info_ptr = &mut ctl.info;

    let mut format = image.format;
    let linear = format & FORMAT_FLAG_LINEAR != 0;
    let mut do_local_compose = false;
    let mut do_local_background: i32 = 0; // to avoid double gamma correction bug
    let mut do_local_scale = false; // for interlaced 16-to-8 bit conversion
    let mut passes: i32 = 0;

    // Add transforms to ensure the correct output format is produced then check that the required implementation
    // support is there.  Always expand; always need 8 bits minimum, no palette and expanded tRNS.
    png_ptr.set_expand()?;

    // Now check the format to see if it was modified.
    {
        let base_format = png_image_format(png_ptr) & !FORMAT_FLAG_COLORMAP /* removed by png_set_expand */;
        let mut change = format ^ base_format;
        let output_gamma: i32;
        let mut mode: i32; // alpha mode

        // Do this first so that we have a record if rgb to gray is happening.
        if change & FORMAT_FLAG_COLOR != 0 {
            // gray<->color transformation required.
            if format & FORMAT_FLAG_COLOR != 0 {
                png_ptr.set_gray_to_rgb()?;
            } else {
                // libpng can't do both rgb to gray and background/pre-multiplication if there is also significant
                // gamma correction, because both operations require linear colors and the code only supports one
                // transform doing the gamma correction.  Handle this by doing the pre-multiplication or background
                // operation in this code, if necessary.
                //
                // For the moment (given that fixing this in pngrtran.c is an enormous change) 'do_local_background'
                // is used to indicate that the problem exists.
                if base_format & FORMAT_FLAG_ALPHA != 0 {
                    do_local_background = 1 /*maybe*/;
                }

                png_ptr.set_rgb_to_gray_fixed(
                    PNG_ERROR_ACTION_NONE,
                    PNG_RGB_TO_GRAY_DEFAULT,
                    PNG_RGB_TO_GRAY_DEFAULT,
                )?;
            }

            change &= !FORMAT_FLAG_COLOR;
        }

        // Set the gamma appropriately, linear for 16-bit input, sRGB otherwise.
        {
            // This is safe but should no longer be necessary as png_ptr->default_gamma should have been set after
            // the info-before-IDAT was read in png_image_read_header.
            let input_gamma_default: i32 = if base_format & FORMAT_FLAG_LINEAR != 0
                && (image.flags & PNG_IMAGE_FLAG_16BIT_sRGB as u32) == 0
            {
                PNG_GAMMA_LINEAR
            } else {
                PNG_DEFAULT_sRGB
            };

            // Call png_set_alpha_mode to set the default for the input gamma; the output gamma is set by a second
            // call below.
            png_ptr.set_alpha_mode_fixed(PNG_ALPHA_PNG, input_gamma_default)?;
        }

        if linear {
            // If there *is* an alpha channel in the input it must be multiplied out; use PNG_ALPHA_STANDARD,
            // otherwise just use PNG_ALPHA_PNG.
            if base_format & FORMAT_FLAG_ALPHA != 0 {
                mode = PNG_ALPHA_STANDARD; // associated alpha
            } else {
                mode = PNG_ALPHA_PNG;
            }

            output_gamma = PNG_GAMMA_LINEAR;
        } else {
            mode = PNG_ALPHA_PNG;
            output_gamma = PNG_DEFAULT_sRGB;
        }

        if change & FORMAT_FLAG_ASSOCIATED_ALPHA != 0 {
            mode = PNG_ALPHA_OPTIMIZED;
            change &= !FORMAT_FLAG_ASSOCIATED_ALPHA;
        }

        // If 'do_local_background' is set check for the presence of gamma correction; this is part of the work-round
        // for the libpng bug described above.
        if do_local_background != 0 {
            // This is 'png_gamma_threshold' from pngrtran.c; the test used for gamma correction, the screen gamma
            // hasn't been set on png_struct yet; it's set below.  png_struct::gamma, however, is set to the final
            // value.
            let insignificant = match muldiv(output_gamma, png_ptr.resolve_file_gamma(), PNG_FP_1) {
                Some(gtest) => !gamma_significant(gtest),
                None => false,
            };
            if insignificant {
                do_local_background = 0;
            } else if mode == PNG_ALPHA_STANDARD {
                do_local_background = 2 /*required*/;
                mode = PNG_ALPHA_PNG; // prevent libpng doing it
            }
            // else leave as 1 for the checks below
        }

        // If the bit-depth changes then handle that here.
        if change & FORMAT_FLAG_LINEAR != 0 {
            if linear {
                /*16-bit output*/
                png_ptr.set_expand_16()?;
            } else {
                // 8-bit output
                png_ptr.set_scale_16()?;

                // For interlaced images, use local_row buffer to avoid overflow in png_combine_row() which writes
                // using IHDR bit-depth.
                if png_ptr.interlaced != 0 {
                    do_local_scale = true;
                }
            }

            change &= !FORMAT_FLAG_LINEAR;
        }

        // Now the background/alpha channel changes.
        if change & FORMAT_FLAG_ALPHA != 0 {
            // Removing an alpha channel requires composition for the 8-bit formats; for the 16-bit it is already
            // done, above, by the pre-multiplication and the channel just needs to be stripped.
            if base_format & FORMAT_FLAG_ALPHA != 0 {
                // If RGB->gray is happening the alpha channel must be left and the operation completed locally.
                if do_local_background != 0 {
                    do_local_background = 2 /*required*/;
                }
                // 16-bit output: just remove the channel
                else if linear {
                    // compose on black (well, pre-multiply)
                    png_ptr.set_strip_alpha()?;
                }
                // 8-bit output: do an appropriate compose
                else if let Some(bg) = display.background {
                    // This is always an 8-bit sRGB value, using the 'green' channel for gray is much better than
                    // calculating the luminance here; we can get off-by-one errors in that calculation relative to
                    // the app expectations and that will show up in transparent pixels.
                    let c = Color16 {
                        index: 0, /*unused*/
                        red: bg.red as u16,
                        green: bg.green as u16,
                        blue: bg.blue as u16,
                        gray: bg.green as u16,
                    };

                    png_ptr.set_background_fixed(
                        Some(&c),
                        PNG_BACKGROUND_GAMMA_SCREEN,
                        0, /*need_expand*/
                        0, /*gamma: not used*/
                    )?;
                } else {
                    // compose on row: implemented below.
                    do_local_compose = true;
                    // This leaves the alpha channel in the output, so it has to be removed by the code below.  Set
                    // the encoding to the 'OPTIMIZE' one so the code only has to hack on the pixels that require
                    // composition.
                    mode = PNG_ALPHA_OPTIMIZED;
                }
            } else {
                // output needs an alpha channel
                // This is tricky because it happens before the swap operation has been accomplished; however, the
                // swap does *not* swap the added alpha channel (weird API), so it must be added in the correct place.
                let filler: u32 = if linear { 65535 } else { 255 }; // opaque filler
                let where_: i32;

                if format & FORMAT_FLAG_AFIRST != 0 {
                    where_ = PNG_FILLER_BEFORE;
                    change &= !FORMAT_FLAG_AFIRST;
                } else {
                    where_ = PNG_FILLER_AFTER;
                }

                png_ptr.set_add_alpha(filler, where_)?;
            }

            // This stops the (irrelevant) call to swap_alpha below.
            change &= !FORMAT_FLAG_ALPHA;
        }

        // Now set the alpha mode correctly; this is always done, even if there is no alpha channel in either the
        // input or the output because it correctly sets the output gamma.
        png_ptr.set_alpha_mode_fixed(mode, output_gamma)?;

        if change & FORMAT_FLAG_BGR != 0 {
            // Check only the output format; PNG is never BGR; don't do this if the output is gray, but fix up the
            // 'format' value in that case.
            if format & FORMAT_FLAG_COLOR != 0 {
                png_ptr.set_bgr();
            } else {
                format &= !FORMAT_FLAG_BGR;
            }

            change &= !FORMAT_FLAG_BGR;
        }

        if change & FORMAT_FLAG_AFIRST != 0 {
            // Only relevant if there is an alpha channel - it's particularly important to handle this correctly
            // because do_local_compose may be set above and then libpng will keep the alpha channel for this code to
            // remove.
            if format & FORMAT_FLAG_ALPHA != 0 {
                // Disable this if doing a local background,
                if do_local_background != 2 {
                    png_ptr.set_swap_alpha();
                }
            } else {
                format &= !FORMAT_FLAG_AFIRST;
            }

            change &= !FORMAT_FLAG_AFIRST;
        }

        // If the *output* is 16-bit then we need to check for a byte-swap on this architecture.
        if linear {
            // `*(png_const_bytep)&le != 0` is true on a little-endian host
            if cfg!(target_endian = "little") {
                png_ptr.set_swap();
            }
        }

        // If change is not now 0 some transformation is missing - error out.
        if change != 0 {
            return Err(png_ptr.error("png_read_image: unsupported transformation"));
        }
    }

    png_image_skip_unused_chunks(png_ptr)?;

    // Update the 'info' structure and make sure the result is as required; first make sure to turn on the interlace
    // handling if it will be required (because it can't be turned on *after* the call to png_read_update_info!)
    if !do_local_compose && do_local_background != 2 {
        passes = png_ptr.set_interlace_handling();
    }

    png_ptr.read_update_info(info_ptr)?;

    {
        let mut info_format: u32 = 0;

        if info_ptr.color_type & PNG_COLOR_MASK_COLOR != 0 {
            info_format |= FORMAT_FLAG_COLOR;
        }

        if info_ptr.color_type & PNG_COLOR_MASK_ALPHA != 0 {
            // do_local_compose removes this channel below.
            if !do_local_compose {
                // do_local_background does the same if required.
                if do_local_background != 2 || format & FORMAT_FLAG_ALPHA != 0 {
                    info_format |= FORMAT_FLAG_ALPHA;
                }
            }
        } else if do_local_compose {
            // internal error
            return Err(png_ptr.error("png_image_read: alpha channel lost"));
        }

        if format & FORMAT_FLAG_ASSOCIATED_ALPHA != 0 {
            info_format |= FORMAT_FLAG_ASSOCIATED_ALPHA;
        }

        if info_ptr.bit_depth == 16 {
            info_format |= FORMAT_FLAG_LINEAR;
        }

        if png_ptr.transformations & PNG_BGR != 0 {
            info_format |= FORMAT_FLAG_BGR;
        }

        if do_local_background == 2 && format & FORMAT_FLAG_AFIRST != 0 {
            info_format |= FORMAT_FLAG_AFIRST;
        }

        if png_ptr.transformations & PNG_SWAP_ALPHA != 0
            || (png_ptr.transformations & PNG_ADD_ALPHA != 0
                && png_ptr.flags & PNG_FLAG_FILLER_AFTER == 0)
        {
            if do_local_background == 2 {
                return Err(png_ptr.error("unexpected alpha swap transformation"));
            }

            info_format |= FORMAT_FLAG_AFIRST;
        }

        // This is actually an internal error.
        if info_format != format {
            return Err(png_ptr.error("png_read_image: invalid transformations"));
        }
    }

    // Now read the rows.  If do_local_compose is set then it is necessary to use a local row buffer.  The output will
    // be GA, RGBA or BGRA and must be converted to G, RGB or BGR as appropriate.  The 'local_row' member of the
    // display acts as a flag.
    setup_rows(image.height, display, if linear { 2 } else { 1 });

    if do_local_compose {
        display.local_row = vec![0u8; info_ptr.rowbytes];
        let result = image.safe_execute(|image| png_image_read_composite(image, display));
        display.local_row = Vec::new();

        Ok(result)
    } else if do_local_background == 2 {
        display.local_row = vec![0u8; info_ptr.rowbytes];
        let result = image.safe_execute(|image| png_image_read_background(image, display));
        display.local_row = Vec::new();

        Ok(result)
    } else if do_local_scale {
        // For interlaced 16-to-8 conversion, use an intermediate row buffer to avoid buffer overflows in
        // png_combine_row. The local_row is sized for the transformed (8-bit) output, preventing the overflow that
        // would occur if png_combine_row wrote 16-bit data directly to the user buffer.
        display.local_row = vec![0u8; info_ptr.rowbytes];
        let result = image.safe_execute(|image| png_image_read_direct_scaled(image, display));
        display.local_row = Vec::new();

        Ok(result)
    } else {
        let row_step = display.row_step;

        passes -= 1;
        while passes >= 0 {
            let mut y = image.height;
            let mut row = display.first_row as isize;

            while y > 0 {
                png_ptr.read_row(Some(&mut display.buffer[row as usize..]), None)?;
                row = row.wrapping_add(row_step);
                y -= 1;
            }
            passes -= 1;
        }

        Ok(true)
    }
}

impl Image {
    /// `png_image_finish_read` without a background colour.
    pub fn finish_read(
        &mut self,
        buffer: &mut [u8],
        row_stride: i32,
        colormap: Option<&mut [u8]>,
    ) -> bool {
        self.finish_read_with_background(None, buffer, row_stride, colormap)
    }

    /// `png_image_finish_read`.  `background` is the `png_const_colorp background` argument (`None` = NULL).
    // C: pngread.c:png_image_finish_read
    pub fn finish_read_with_background(
        &mut self,
        background: Option<Color>,
        buffer: &mut [u8],
        row_stride: i32,
        colormap: Option<&mut [u8]>,
    ) -> bool {
        if self.version == PNG_IMAGE_VERSION as u32 {
            // Check for row_stride overflow.  This check is not performed on the original PNG format because it may
            // not occur in the output PNG format and libpng deals with the issues of reading the original.
            let channels = image_pixel_channels(self.format);

            // The following checks just the 'row_stride' calculation to ensure it fits in a signed 32-bit value.
            // Because channels/components can be either 1 or 2 bytes in size the length of a row can still overflow
            // 32 bits; this is just to verify that the 'row_stride' argument can be represented.
            if self.width <= 0x7fffffffu32 / channels {
                // no overflow
                let png_row_stride: u32 = self.width.wrapping_mul(channels);
                let mut row_stride = row_stride;

                if row_stride == 0 {
                    row_stride = png_row_stride as i32;
                }

                let check: u32 = if row_stride < 0 {
                    (row_stride as u32).wrapping_neg()
                } else {
                    row_stride as u32
                };

                // Buffer needed by the Rust API (the C trusts the caller): the last row must fit.
                let comp = image_pixel_component_size(self.format) as usize;
                let needed = (self.height as usize)
                    .saturating_sub(1)
                    .saturating_mul(check as usize)
                    .saturating_mul(comp)
                    .saturating_add(self.width as usize * image_pixel_size(self.format) as usize);

                // This verifies 'check', the absolute value of the actual stride passed in and detects overflow in
                // the application calculation (i.e. if the app did actually pass in a non-zero 'row_stride'.
                if self.opaque.is_some() && buffer.len() >= needed && check >= png_row_stride {
                    // Now check for overflow of the image buffer calculation; this limits the whole image size to 32
                    // bits for API compatibility with the current, 32-bit, PNG_IMAGE_BUFFER_SIZE macro.
                    //
                    // The PNG_IMAGE_BUFFER_SIZE macro is:
                    //
                    //    (PNG_IMAGE_PIXEL_COMPONENT_SIZE(fmt)*height*(row_stride))
                    //
                    // And the component size is always 1 or 2, so make sure that the number of *bytes* that the
                    // application is saying are available does actually fit into a 32-bit number.
                    let lim = (0xffffffffu32 / image_pixel_component_size(self.format))
                        .checked_div(check)
                        .unwrap_or(u32::MAX);
                    if self.height <= lim {
                        let cm_needed = image_colormap_size(self);
                        let cm_ok = self.format & FORMAT_FLAG_COLORMAP == 0
                            || (self.colormap_entries > 0
                                && colormap
                                    .as_ref()
                                    .is_some_and(|c| c.len() >= cm_needed as usize));
                        if cm_ok {
                            let mut display = Display {
                                buffer,
                                row_stride,
                                colormap,
                                background,
                                local_row: Vec::new(),
                                first_row: 0,
                                row_step: 0,
                                file_encoding: P_NOTSET,
                                gamma_to_linear: 0,
                                colormap_processing: 0,
                            };

                            // Choose the correct 'end' routine; for the color-map case all the setup has already
                            // been done.
                            let result = if self.format & FORMAT_FLAG_COLORMAP != 0 {
                                self.safe_execute(|image| {
                                    png_image_read_colormap(image, &mut display)
                                }) && self.safe_execute(|image| {
                                    png_image_read_colormapped(image, &mut display)
                                })
                            } else {
                                self.safe_execute(|image| {
                                    png_image_read_direct(image, &mut display)
                                })
                            };

                            self.free();
                            return result;
                        } else {
                            return self.error("png_image_finish_read[color-map]: no color-map");
                        }
                    } else {
                        return self.error("png_image_finish_read: image too large");
                    }
                } else {
                    return self.error("png_image_finish_read: invalid argument");
                }
            } else {
                return self.error("png_image_finish_read: row_stride too large");
            }
        }

        self.error("png_image_finish_read: damaged PNG_IMAGE_VERSION")
    }
}
