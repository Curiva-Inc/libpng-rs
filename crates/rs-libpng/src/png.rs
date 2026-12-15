//! png.c: struct creation/destruction, CRC, IHDR checks, colour-space, gamma helper maths. Owner: worker "png".
//! (`png_image_free*` / `png_image_error` live in `simplified`.)
//!
//! Layout: this file holds everything of png.c that is not a large self-contained block; the ICC / chromaticity code,
//! the ASCII float helpers, the gamma maths and tables and the sRGB tables are submodules re-exported here, so every
//! function is reachable as `crate::png::<name>` (free functions) or `Png::<name>` (methods).
use crate::consts::*;
use crate::error::*;
use crate::types::*;

pub mod fp;
pub mod gamma;
pub mod icc;
pub mod srgb;

pub use fp::*;
pub use gamma::*;
pub use icc::*;
pub use srgb::*;

/// `PNG_LIBPNG_VER_STRING`
pub const PNG_LIBPNG_VER_STRING: &str = "1.6.59";
/// `PNG_CHUNK_ANCILLARY(c)`
pub fn png_chunk_ancillary(c: u32) -> bool {
    (1 & (c >> 29)) != 0
}
/// `PNG_HEADER_VERSION_STRING`
pub const PNG_HEADER_VERSION_STRING: &str = " libpng version 1.6.59\n";

/// `png_sig_cmp`: memcmp-style comparison of `sig[start..]` against the PNG signature.
// C: png.c:png_sig_cmp
pub fn sig_cmp(sig: &[u8], start: usize, num_to_check: usize) -> i32 {
    const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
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
    // memcmp (glibc returns the difference of the first differing bytes)
    for i in 0..num_to_check {
        let a = sig.get(start + i).copied().unwrap_or(0) as i32;
        let b = SIGNATURE[start + i] as i32;
        if a != b {
            return a - b;
        }
    }
    0
}

/// `png_get_copyright`
// C: png.c:png_get_copyright
pub fn get_copyright() -> &'static str {
    "\nlibpng version 1.6.59\nCopyright (c) 2018-2026 Cosmin Truta\nCopyright (c) 1998-2002,2004,2006-2018 Glenn Randers-Pehrson\nCopyright (c) 1996-1997 Andreas Dilger\nCopyright (c) 1995-1996 Guy Eric Schalnat, Group 42, Inc.\n"
}
/// `png_get_libpng_ver`
// C: png.c:png_get_libpng_ver
pub fn get_libpng_ver() -> &'static str {
    get_header_ver()
}
/// `png_get_header_ver`
// C: png.c:png_get_header_ver
pub fn get_header_ver() -> &'static str {
    PNG_LIBPNG_VER_STRING
}
/// `png_get_header_version`
// C: png.c:png_get_header_version
pub fn get_header_version() -> &'static str {
    // FIX (progsa): the C returns PNG_HEADER_VERSION_STRING followed by PNG_STRING_NEWLINE ("\n"), i.e. the header
    // string plus one more newline (pngtest prints it: " library (10659): libpng version 1.6.59\n\n").
    " libpng version 1.6.59\n\n"
}
/// `png_access_version_number`
// C: png.c:png_access_version_number
pub fn access_version_number() -> u32 {
    PNG_LIBPNG_VER
}

/// `png_save_uint_32` (pngwutil.c in C, listed in the png.c assignment): big-endian store.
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
/// `png_save_int_32`
// C: png.c:png_save_int_32
pub fn save_int_32(buf: &mut [u8], i: i32) {
    save_uint_32(buf, i as u32)
}

/// `png_convert_to_rfc1123_buffer`: writes the NUL-terminated string into `out`, false on an invalid time.
// C: png.c:png_convert_to_rfc1123_buffer
pub fn convert_to_rfc1123_buffer(out: &mut [u8; 29], ptime: &Time) -> bool {
    const SHORT_MONTHS: [&[u8; 3]; 12] = [
        b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov",
        b"Dec",
    ];
    if ptime.year > 9999 /* RFC1123 limitation */
        || ptime.month == 0
        || ptime.month > 12
        || ptime.day == 0
        || ptime.day > 31
        || ptime.hour > 23
        || ptime.minute > 59
        || ptime.second > 60
    {
        return false;
    }
    let mut s: Vec<u8> = Vec::with_capacity(28);
    s.extend(format_number(PNG_NUMBER_FORMAT_U, ptime.day as u64));
    s.push(b' ');
    s.extend_from_slice(SHORT_MONTHS[(ptime.month - 1) as usize]);
    s.push(b' ');
    s.extend(format_number(PNG_NUMBER_FORMAT_U, ptime.year as u64));
    s.push(b' ');
    s.extend(format_number(PNG_NUMBER_FORMAT_02U, ptime.hour as u64));
    s.push(b':');
    s.extend(format_number(PNG_NUMBER_FORMAT_02U, ptime.minute as u64));
    s.push(b':');
    s.extend(format_number(PNG_NUMBER_FORMAT_02U, ptime.second as u64));
    s.extend_from_slice(b" +0000");
    s.truncate(28);
    out.fill(0);
    out[..s.len()].copy_from_slice(&s);
    true
}

/// `png_build_grayscale_palette`
// C: png.c:png_build_grayscale_palette
pub fn build_grayscale_palette(bit_depth: i32, palette: &mut [Color]) {
    let (num_palette, color_inc): (usize, i32) = match bit_depth {
        1 => (2, 0xff),
        2 => (4, 0x55),
        4 => (16, 0x11),
        8 => (256, 1),
        _ => (0, 0),
    };
    let mut v: i32 = 0;
    for i in 0..num_palette.min(palette.len()) {
        let b = (v & 0xff) as u8;
        palette[i] = Color {
            red: b,
            green: b,
            blue: b,
        };
        v += color_inc;
    }
}

/// `png_info_init_3` (the C compares `sizeof(png_info)` with the caller's struct size; the C-ABI crate passes the
/// size of the C struct it was built against as `sizeof_png_info`).
// C: png.c:png_info_init_3
pub fn info_init_3(
    info: &mut Option<Box<Info>>,
    png_info_struct_size: usize,
    sizeof_png_info: usize,
) {
    if let Some(b) = info {
        if sizeof_png_info > png_info_struct_size {
            *info = Some(Box::new(Info::new()));
            return;
        }
        **b = Info::new();
    }
}
/// The `memset(info_ptr, 0, sizeof *info_ptr)` part of `png_info_init_3`.
// C: png.c:png_info_init_3
pub fn info_init(info: &mut Info) {
    *info = Info::new();
}

impl Png {
    /// `png_malloc(png_ptr, size)` for the Rust allocator model: the C `png_error`s with "Out of memory" when the
    /// allocation fails; here `alloc_limit` models the failing allocator and the buffer itself is a `Vec`.
    // C: pngmem.c:png_malloc
    pub(crate) fn png_malloc_check(&mut self, size: usize) -> Result<()> {
        if size > self.alloc_limit {
            return Err(self.error("Out of memory")); // 'm' means png_malloc
        }
        Ok(())
    }

    /// `png_set_sig_bytes`
    // C: png.c:png_set_sig_bytes
    pub fn set_sig_bytes(&mut self, num_bytes: i32) -> Result<()> {
        let mut nb = num_bytes as u32;
        if num_bytes < 0 {
            nb = 0;
        }
        if nb > 8 {
            return Err(self.error("Too many bytes for PNG signature"));
        }
        self.sig_bytes = nb as u8;
        Ok(())
    }

    /// `png_zalloc` (zlib allocator): `None` on overflow or allocation failure.
    // C: png.c:png_zalloc
    pub fn zalloc(&mut self, items: u32, size: u32) -> Option<Vec<u8>> {
        if size != 0 && items as usize >= usize::MAX / size as usize {
            self.warning("Potential overflow in png_zalloc()");
            return None;
        }
        let num_bytes = (size as usize).wrapping_mul(items as usize);
        // png_malloc_warn
        if num_bytes > self.alloc_limit {
            self.warning("Out of memory");
            return None;
        }
        Some(vec![0u8; num_bytes])
    }

    /// `png_reset_crc`
    // C: png.c:png_reset_crc
    pub fn reset_crc(&mut self) {
        // The cast is safe because the crc is a 32-bit value.
        self.crc = rs_zlib::crc32(0, &[]);
    }

    /// `png_calculate_crc`
    // C: png.c:png_calculate_crc
    pub fn calculate_crc(&mut self, ptr: &[u8]) {
        let mut need_crc = true;
        if png_chunk_ancillary(self.chunk_name) {
            if (self.flags & PNG_FLAG_CRC_ANCILLARY_MASK)
                == (PNG_FLAG_CRC_ANCILLARY_USE | PNG_FLAG_CRC_ANCILLARY_NOWARN)
            {
                need_crc = false;
            }
        } else if (self.flags & PNG_FLAG_CRC_CRITICAL_IGNORE) != 0 {
            // critical
            need_crc = false;
        }
        if need_crc && !ptr.is_empty() {
            self.crc = rs_zlib::crc32(self.crc, ptr);
        }
    }

    /// `png_user_version_check`: false when the library versions mismatch (a warning has been issued).
    // C: png.c:png_user_version_check
    pub fn user_version_check(&mut self, user_png_ver: Option<&str>) -> bool {
        let lib = PNG_LIBPNG_VER_STRING.as_bytes();
        let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
        if let Some(ver) = user_png_ver {
            let ver = ver.as_bytes();
            let mut i: usize = 0;
            let mut found_dots = 0;
            loop {
                if at(ver, i) != at(lib, i) {
                    self.flags |= PNG_FLAG_LIBRARY_MISMATCH;
                }
                if at(ver, i) == b'.' {
                    found_dots += 1;
                }
                let cont = found_dots < 2 && at(ver, i) != 0 && at(lib, i) != 0;
                i += 1;
                if !cont {
                    break;
                }
            }
        } else {
            self.flags |= PNG_FLAG_LIBRARY_MISMATCH;
        }

        if (self.flags & PNG_FLAG_LIBRARY_MISMATCH) != 0 {
            let mut m: Vec<u8> = Vec::new();
            let mut pos = safecat(&mut m, 128, 0, b"Application built with libpng-");
            pos = safecat(&mut m, 128, pos, user_png_ver.unwrap_or("").as_bytes());
            pos = safecat(&mut m, 128, pos, b" but running with ");
            let _ = safecat(&mut m, 128, pos, lib);
            self.warning(m);
            return false;
        }
        true
    }

    /// `png_create_png_struct` (`user_png_ver` NULL is [`Png::create_png_struct_opt`]).
    // C: png.c:png_create_png_struct
    pub fn create_png_struct(
        is_read: bool,
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Box<Png>> {
        Png::create_png_struct_opt(is_read, Some(user_png_ver), error_ptr, error_fn, warn_fn)
    }
    /// `png_create_png_struct` with a possibly NULL version string.
    // C: png.c:png_create_png_struct
    pub fn create_png_struct_opt(
        is_read: bool,
        user_png_ver: Option<&str>,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Box<Png>> {
        let mut png = Box::new(Png::new_raw(is_read));
        // The user limits (width/height/chunk cache/chunk malloc) are initialised by `Png::new_raw`.
        png.set_error_fn(error_ptr, error_fn, warn_fn);
        if png.user_version_check(user_png_ver) {
            // A warning callback that "longjmp"ed (png_longjmp on the temporary struct) lands in the C setjmp: NULL.
            if png.pending_jump.is_some() {
                return None;
            }
            // png_malloc_warn(&create_struct, sizeof *png_ptr)
            if std::mem::size_of::<Png>() > png.alloc_limit {
                png.warning("Out of memory");
                return None;
            }
            // The defaults png_create_read_struct / png_create_write_struct add right after this call.
            png.flags |= PNG_FLAG_APP_WARNINGS_WARN;
            if is_read {
                png.flags |= PNG_FLAG_BENIGN_ERRORS_WARN;
            }
            return Some(png);
        }
        None
    }

    /// `png_destroy_png_struct`
    // C: png.c (pngmem.c:png_destroy_png_struct)
    pub fn destroy_png_struct(self: Box<Png>) {
        drop(self);
    }

    /// `png_create_info_struct`
    // C: png.c:png_create_info_struct
    pub fn create_info_struct(&self) -> Option<Box<Info>> {
        // png_malloc_base(png_ptr, sizeof *info_ptr): does not raise errors
        if std::mem::size_of::<Info>() > self.alloc_limit {
            return None;
        }
        Some(Box::new(Info::new()))
    }

    /// `png_destroy_info_struct`
    // C: png.c:png_destroy_info_struct
    pub fn destroy_info_struct(&self, info: &mut Option<Box<Info>>) {
        if let Some(mut info_ptr) = info.take() {
            self.free_data(&mut info_ptr, PNG_FREE_ALL, -1);
            *info_ptr = Info::new();
        }
    }

    /// `png_data_freer`
    // C: png.c:png_data_freer
    pub fn data_freer(&mut self, info: &mut Info, freer: i32, mask: u32) -> Result<()> {
        if freer == PNG_DESTROY_WILL_FREE_DATA as i32 {
            info.free_me |= mask;
        } else if freer == PNG_USER_WILL_FREE_DATA {
            info.free_me &= !mask;
        } else {
            return Err(self.error("Unknown freer parameter in png_data_freer"));
        }
        Ok(())
    }

    /// `png_free_data` (`num == -1`: all items).
    // C: png.c:png_free_data
    pub fn free_data(&self, info: &mut Info, mask: u32, num: i32) {
        let mut mask = mask;
        // Free text item num or (if num == -1) all text items
        if !info.text.is_empty() && ((mask & PNG_FREE_TEXT) & info.free_me) != 0 {
            if num != -1 {
                if let Some(t) = info.text.get_mut(num as usize) {
                    t.key = Vec::new();
                }
            } else {
                info.text = Vec::new();
            }
        }

        // Free any tRNS entry
        if ((mask & PNG_FREE_TRNS) & info.free_me) != 0 {
            info.valid &= !PNG_INFO_tRNS;
            info.trans_alpha = Vec::new();
            info.num_trans = 0;
        }

        // Free any sCAL entry
        if ((mask & PNG_FREE_SCAL) & info.free_me) != 0 {
            info.scal_s_width = Vec::new();
            info.scal_s_height = Vec::new();
            info.valid &= !PNG_INFO_sCAL;
        }

        // Free any pCAL entry
        if ((mask & PNG_FREE_PCAL) & info.free_me) != 0 {
            info.pcal_purpose = Vec::new();
            info.pcal_units = Vec::new();
            if !info.pcal_params.is_empty() {
                info.pcal_params = Vec::new();
            }
            info.valid &= !PNG_INFO_pCAL;
        }

        // Free any profile entry
        if ((mask & PNG_FREE_ICCP) & info.free_me) != 0 {
            info.iccp_name = Vec::new();
            info.iccp_profile = Vec::new();
            info.valid &= !PNG_INFO_iCCP;
        }

        // Free a given sPLT entry, or (if num == -1) all sPLT entries
        if !info.splt_palettes.is_empty() && ((mask & PNG_FREE_SPLT) & info.free_me) != 0 {
            if num != -1 {
                if let Some(e) = info.splt_palettes.get_mut(num as usize) {
                    e.name = Vec::new();
                    e.entries = Vec::new();
                }
            } else {
                info.splt_palettes = Vec::new();
                info.valid &= !PNG_INFO_sPLT;
            }
        }

        if !info.unknown_chunks.is_empty() && ((mask & PNG_FREE_UNKN) & info.free_me) != 0 {
            if num != -1 {
                if let Some(e) = info.unknown_chunks.get_mut(num as usize) {
                    e.data = Vec::new();
                }
            } else {
                info.unknown_chunks = Vec::new();
            }
        }

        // Free any eXIf entry
        if ((mask & PNG_FREE_EXIF) & info.free_me) != 0 {
            if !info.exif.is_empty() {
                info.exif = Vec::new();
            }
            info.valid &= !PNG_INFO_eXIf;
        }

        // Free any hIST entry
        if ((mask & PNG_FREE_HIST) & info.free_me) != 0 {
            info.hist = Vec::new();
            info.valid &= !PNG_INFO_hIST;
        }

        // Free any PLTE entry that was internally allocated
        if ((mask & PNG_FREE_PLTE) & info.free_me) != 0 {
            info.palette = Vec::new();
            info.valid &= !PNG_INFO_PLTE;
            info.num_palette = 0;
        }

        // Free any image bits attached to the info structure
        if ((mask & PNG_FREE_ROWS) & info.free_me) != 0 {
            info.row_pointers = None;
            info.valid &= !PNG_INFO_IDAT;
        }

        if num != -1 {
            mask &= !PNG_FREE_MUL;
        }
        info.free_me &= !mask;
    }

    /// `png_get_io_ptr`
    // C: png.c:png_get_io_ptr
    pub fn get_io_ptr(&self) -> usize {
        self.io_ptr
    }

    /// `png_init_io`: only the non-stdio part (stores the opaque io token).
    // C: png.c:png_init_io
    pub fn init_io(&mut self, io_ptr: usize) {
        self.io_ptr = io_ptr;
    }

    /// `png_convert_to_rfc1123` (deprecated API): the string without NUL, `None` for an invalid time (after a warning).
    // C: png.c:png_convert_to_rfc1123
    pub fn convert_to_rfc1123(&mut self, ptime: &Time) -> Option<Vec<u8>> {
        let mut out = [0u8; 29];
        // The only failure is from an invalid ptime
        if !convert_to_rfc1123_buffer(&mut out, ptime) {
            self.warning("Ignoring invalid time value");
            return None;
        }
        let n = out.iter().position(|&c| c == 0).unwrap_or(28);
        Some(out[..n].to_vec())
    }

    /// `png_get_copyright` etc. as methods.
    pub fn get_copyright(&self) -> &'static str {
        get_copyright()
    }
    pub fn get_libpng_ver(&self) -> &'static str {
        get_libpng_ver()
    }
    pub fn get_header_ver(&self) -> &'static str {
        get_header_ver()
    }
    pub fn get_header_version(&self) -> &'static str {
        get_header_version()
    }

    /// `png_handle_as_unknown`: the "keep" value of `chunk_name` (first 4 bytes) or `PNG_HANDLE_CHUNK_AS_DEFAULT`.
    // C: png.c:png_handle_as_unknown
    pub fn handle_as_unknown(&self, chunk_name: &[u8]) -> i32 {
        if self.chunk_list.is_empty() || chunk_name.len() < 4 {
            return PNG_HANDLE_CHUNK_AS_DEFAULT;
        }
        // Historically searched from the end of the list.
        for p in self.chunk_list.iter().rev() {
            if chunk_name[..4] == p[..4] {
                return p[4] as i32;
            }
        }
        PNG_HANDLE_CHUNK_AS_DEFAULT
    }

    /// `png_chunk_unknown_handling`
    // C: png.c:png_chunk_unknown_handling
    pub fn chunk_unknown_handling(&self, chunk_name: u32) -> i32 {
        let chunk_string = chunk_name.to_be_bytes();
        self.handle_as_unknown(&chunk_string)
    }

    /// `png_reset_zstream`: `inflateReset` of the embedded stream (`Z_STREAM_ERROR` when not initialised).
    // C: png.c:png_reset_zstream
    pub fn reset_zstream(&mut self) -> i32 {
        match self.zstream.inf.as_mut() {
            Some(inf) => {
                // WARNING: this resets the window bits to the maximum!
                let r = inf.reset();
                self.zstream.msg = None;
                self.zstream.total_in = 0;
                self.zstream.total_out = 0;
                r
            }
            None => rs_zlib::Z_STREAM_ERROR,
        }
    }

    /// `png_zstream_error`: make `zstream.msg` hold a message for `ret`.
    // C: png.c:png_zstream_error
    pub fn zstream_error(&mut self, ret: i32) {
        use rs_zlib::*;
        if self.zstream.msg.is_none() {
            let m = match ret {
                Z_STREAM_END => "unexpected end of LZ stream",
                Z_NEED_DICT => "missing LZ dictionary",
                Z_ERRNO => "zlib IO error",
                Z_STREAM_ERROR => "bad parameters to zlib",
                Z_DATA_ERROR => "damaged LZ stream",
                Z_MEM_ERROR => "insufficient memory",
                Z_BUF_ERROR => "truncated",
                Z_VERSION_ERROR => "unsupported zlib version",
                PNG_UNEXPECTED_ZLIB_RETURN => "unexpected zlib return",
                // default and Z_OK
                _ => "unexpected zlib return code",
            };
            self.zstream.msg = Some(m.to_string());
        }
    }

    /// `png_check_IHDR`
    // C: png.c:png_check_IHDR
    pub fn check_ihdr(
        &mut self,
        width: u32,
        height: u32,
        bit_depth: i32,
        color_type: i32,
        interlace_type: i32,
        compression_type: i32,
        filter_type: i32,
    ) -> Result<()> {
        let mut error = false;

        // Check for width and height valid values
        if width == 0 {
            self.warning("Image width is zero in IHDR");
            error = true;
        }
        if width > PNG_UINT_31_MAX {
            self.warning("Invalid image width in IHDR");
            error = true;
        }
        // `width + 7` is a png_uint_32 sum in C (wraps), then widened to size_t
        if ((width.wrapping_add(7)) as usize & !7usize) > (((usize::MAX - 48 - 1) / 8) - 1) {
            self.warning("Image width is too large for this architecture");
            error = true;
        }
        if width > self.user_width_max {
            self.warning("Image width exceeds user limit in IHDR");
            error = true;
        }
        if height == 0 {
            self.warning("Image height is zero in IHDR");
            error = true;
        }
        if height > PNG_UINT_31_MAX {
            self.warning("Invalid image height in IHDR");
            error = true;
        }
        if height > self.user_height_max {
            self.warning("Image height exceeds user limit in IHDR");
            error = true;
        }

        // Check other values
        if bit_depth != 1 && bit_depth != 2 && bit_depth != 4 && bit_depth != 8 && bit_depth != 16 {
            self.warning("Invalid bit depth in IHDR");
            error = true;
        }
        if color_type < 0 || color_type == 1 || color_type == 5 || color_type > 6 {
            self.warning("Invalid color type in IHDR");
            error = true;
        }
        if (color_type == PNG_COLOR_TYPE_PALETTE as i32 && bit_depth > 8)
            || ((color_type == PNG_COLOR_TYPE_RGB as i32
                || color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32
                || color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32)
                && bit_depth < 8)
        {
            self.warning("Invalid color type/bit depth combination in IHDR");
            error = true;
        }
        if interlace_type >= PNG_INTERLACE_LAST {
            self.warning("Unknown interlace method in IHDR");
            error = true;
        }
        if compression_type != PNG_COMPRESSION_TYPE_BASE as i32 {
            self.warning("Unknown compression method in IHDR");
            error = true;
        }

        // PNG_MNG_FEATURES_SUPPORTED: accept filter_method 64 (intrapixel differencing) only if the application
        // permitted it, no PNG signature was read and the colour type is RGB or RGBA.
        if (self.mode & PNG_HAVE_PNG_SIGNATURE) != 0 && self.mng_features_permitted != 0 {
            self.warning("MNG features are not allowed in a PNG datastream");
        }
        if filter_type != PNG_FILTER_TYPE_BASE as i32 {
            if !((self.mng_features_permitted & PNG_FLAG_MNG_FILTER_64 as u32) != 0
                && filter_type == PNG_INTRAPIXEL_DIFFERENCING as i32
                && (self.mode & PNG_HAVE_PNG_SIGNATURE) == 0
                && (color_type == PNG_COLOR_TYPE_RGB as i32
                    || color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32))
            {
                self.warning("Unknown filter method in IHDR");
                error = true;
            }
            if (self.mode & PNG_HAVE_PNG_SIGNATURE) != 0 {
                self.warning("Invalid filter method in IHDR");
                error = true;
            }
        }

        if error {
            return Err(self.error("Invalid IHDR data"));
        }
        Ok(())
    }

    /// `png_set_option`: returns the previous setting (`PNG_OPTION_*`) or `PNG_OPTION_INVALID`.
    // C: png.c:png_set_option
    pub fn set_option(&mut self, option: i32, onoff: i32) -> i32 {
        if option >= 0 && option < PNG_OPTION_NEXT && (option & 1) == 0 {
            let mask = 3u32 << option;
            let setting = (2u32 + (onoff != 0) as u32) << option;
            let current = self.options;
            self.options = (current & !mask) | setting;
            return ((current & mask) as i32) >> option;
        }
        PNG_OPTION_INVALID
    }
}
