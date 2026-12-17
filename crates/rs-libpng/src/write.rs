//! pngwrite.c (non-simplified): `png_write_info`, `png_write_row(s)`, `png_write_png`, ... Owner: worker "write".
//!
//! Rust entry points used by tools and the C-ABI crate:
//! [`Png::create_write_struct`], [`Png::write_info`], [`Png::write_row`] (`row` is the user's row, at least
//! `PNG_ROWBYTES(usr_channels * usr_bit_depth, usr_width)` bytes), [`Png::write_rows`], [`Png::write_image`] (one slice
//! per image row), [`Png::write_end`], [`Png::write_png`], [`Png::destroy_write_struct`].
//!
//! # Writing a PNG
//!
//! ```
//! use rs_libpng::png::PNG_LIBPNG_VER_STRING;
//! use rs_libpng::*;
//! use std::cell::RefCell;
//! use std::rc::Rc;
//!
//! # fn main() -> Result<()> {
//! let mut png = Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version");
//! let mut info = Info::new();
//!
//! // Where the bytes go: a callback, or `png.init_io_write(Box::new(file))` for any `std::io::Write`.
//! let out = Rc::new(RefCell::new(Vec::new()));
//! let sink = out.clone();
//! let write: WriteFn = Box::new(move |_: &mut Png, bytes: &[u8]| {
//!     sink.borrow_mut().extend_from_slice(bytes);
//!     Ok(())
//! });
//! png.set_write_fn(0, Some(write), None);
//!
//! png.set_IHDR(&mut info, 2, 2, 8, PNG_COLOR_TYPE_RGB as i32, PNG_INTERLACE_NONE, 0, 0)?;
//! png.set_gAMA(&mut info, 0.45455)?; // metadata and encoder settings go before write_info
//! png.set_compression_level(9);
//! png.write_info(&mut info)?;
//!
//! let rows: [&[u8]; 2] = [&[255, 0, 0, 0, 255, 0], &[0, 0, 255, 255, 255, 255]];
//! png.write_image(&rows)?;
//! png.write_end(None)?;
//!
//! let file = out.borrow().clone();
//! assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
//! # Ok(())
//! # }
//! ```
//!
//! [`Png::write_png`] does the same from rows stored in `info` with [`Png::set_rows`].
use crate::consts::*;
use crate::types::*;

/// `struct tm` (the fields `png_convert_from_struct_tm` reads, plus the rest for completeness).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tm {
    pub tm_sec: i32,
    pub tm_min: i32,
    pub tm_hour: i32,
    pub tm_mday: i32,
    pub tm_mon: i32,
    pub tm_year: i32,
    pub tm_wday: i32,
    pub tm_yday: i32,
    pub tm_isdst: i32,
}

// C: pngwrite.c:png_convert_from_struct_tm
pub fn convert_from_struct_tm(ptime: &mut Time, ttime: &Tm) {
    ptime.year = (1900i32.wrapping_add(ttime.tm_year)) as u16;
    ptime.month = (ttime.tm_mon.wrapping_add(1)) as u8;
    ptime.day = ttime.tm_mday as u8;
    ptime.hour = ttime.tm_hour as u8;
    ptime.minute = ttime.tm_min as u8;
    ptime.second = ttime.tm_sec as u8;
}

/// `gmtime()` for a 64-bit `time_t`: `None` where glibc fails with `EOVERFLOW` (year does not fit an `int`).
fn gmtime(ttime: i64) -> Option<Tm> {
    let days = ttime.div_euclid(86400);
    let rem = ttime.rem_euclid(86400);
    // civil_from_days (H. Hinnant), valid for the whole i64 second range
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    let tm_year = year - 1900;
    if tm_year < i32::MIN as i64 || tm_year > i32::MAX as i64 {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    const CUM: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let mut yday = CUM[(m - 1) as usize] + d - 1;
    if leap && m > 2 {
        yday += 1;
    }
    Some(Tm {
        tm_sec: (rem % 60) as i32,
        tm_min: ((rem / 60) % 60) as i32,
        tm_hour: (rem / 3600) as i32,
        tm_mday: d as i32,
        tm_mon: (m - 1) as i32,
        tm_year: tm_year as i32,
        tm_wday: (days + 4).rem_euclid(7) as i32,
        tm_yday: yday as i32,
        tm_isdst: 0,
    })
}

// C: pngwrite.c:png_convert_from_time_t
pub fn convert_from_time_t(ptime: &mut Time, ttime: i64) {
    match gmtime(ttime) {
        // TODO in C: no png_error for an invalid time; the struct is zeroed
        None => *ptime = Time::default(),
        Some(tbuf) => convert_from_struct_tm(ptime, &tbuf),
    }
}

// C: pngwrite.c:png_do_write_intrapixel
pub(crate) fn do_write_intrapixel(row_info: &RowInfo, row: &mut [u8]) {
    if (row_info.color_type as u32) & PNG_COLOR_MASK_COLOR as u32 != 0 {
        let row_width = row_info.width as usize;
        if row_info.bit_depth == 8 {
            let bytes_per_pixel: usize = if row_info.color_type as i32 == PNG_COLOR_TYPE_RGB as i32
            {
                3
            } else if row_info.color_type as i32 == PNG_COLOR_TYPE_RGB_ALPHA as i32 {
                4
            } else {
                return;
            };
            let mut rp = 0usize;
            for _ in 0..row_width {
                if rp + 2 >= row.len() {
                    break;
                }
                row[rp] = row[rp].wrapping_sub(row[rp + 1]);
                row[rp + 2] = row[rp + 2].wrapping_sub(row[rp + 1]);
                rp += bytes_per_pixel;
            }
        } else if row_info.bit_depth == 16 {
            let bytes_per_pixel: usize = if row_info.color_type as i32 == PNG_COLOR_TYPE_RGB as i32
            {
                6
            } else if row_info.color_type as i32 == PNG_COLOR_TYPE_RGB_ALPHA as i32 {
                8
            } else {
                return;
            };
            let mut rp = 0usize;
            for _ in 0..row_width {
                if rp + 5 >= row.len() {
                    break;
                }
                let s0 = ((row[rp] as u32) << 8) | row[rp + 1] as u32;
                let s1 = ((row[rp + 2] as u32) << 8) | row[rp + 3] as u32;
                let s2 = ((row[rp + 4] as u32) << 8) | row[rp + 5] as u32;
                let red = s0.wrapping_sub(s1) & 0xffff;
                let blue = s2.wrapping_sub(s1) & 0xffff;
                row[rp] = (red >> 8) as u8;
                row[rp + 1] = red as u8;
                row[rp + 4] = (blue >> 8) as u8;
                row[rp + 5] = blue as u8;
                rp += bytes_per_pixel;
            }
        }
    }
}

/// The `PNG_RELEASE_BUILD` of libpng 1.6.59 (`PNG_LIBPNG_BUILD_BASE_TYPE >= PNG_LIBPNG_BUILD_RC`): true.
const PNG_RELEASE_BUILD: bool = true;

impl Png {
    /// `png_create_write_struct`: a new write struct. `user_png_ver` is the version the caller was built against,
    /// normally [`crate::png::PNG_LIBPNG_VER_STRING`]; `None` is returned when it does not match this library.
    /// `error_fn` / `warn_fn` replace the default handlers, which print to stderr; `error_ptr` is an opaque token
    /// (pass 0).
    // C: pngwrite.c:png_create_write_struct
    pub fn create_write_struct(
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Box<Png>> {
        Png::create_write_struct_2(user_png_ver, error_ptr, error_fn, warn_fn, 0)
    }

    // C: pngwrite.c:png_create_write_struct_2 (`mem_ptr` is the opaque user token for the memory callbacks)
    pub fn create_write_struct_2(
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
        mem_ptr: usize,
    ) -> Option<Box<Png>> {
        let mut png = Png::create_png_struct(false, user_png_ver, error_ptr, error_fn, warn_fn)?;
        png.mem_ptr = mem_ptr;

        // Set the zlib control values to defaults; the application may override them afterwards.
        png.zbuffer_size = PNG_ZBUF_SIZE;

        // 'zlib_strategy' is irrelevant: png_default_claim (pngwutil.c) picks it from the filter setting.
        png.zlib_strategy = PNG_Z_DEFAULT_STRATEGY;
        png.zlib_level = PNG_Z_DEFAULT_COMPRESSION;
        png.zlib_mem_level = 8;
        png.zlib_window_bits = 15;
        png.zlib_method = 8;

        // PNG_WRITE_COMPRESSED_TEXT_SUPPORTED
        png.zlib_text_strategy = PNG_TEXT_Z_DEFAULT_STRATEGY;
        png.zlib_text_level = PNG_TEXT_Z_DEFAULT_COMPRESSION;
        png.zlib_text_mem_level = 8;
        png.zlib_text_window_bits = 15;
        png.zlib_text_method = 8;

        // PNG_BENIGN_WRITE_ERRORS_SUPPORTED is not defined in the default libpng configuration (it requires
        // BENIGN_ERRORS to be disabled), so PNG_FLAG_BENIGN_ERRORS_WARN is not set there. The full-feature
        // pnglibconf.h defines every option regardless of such dependencies, and then pngwrite.c sets the flag
        // (found by difftest-write: "Wrote palette index exceeding num_palette" is a warning in the full config).
        #[cfg(feature = "full-config")]
        {
            png.flags |= PNG_FLAG_BENIGN_ERRORS_WARN;
        }

        // App warnings are warnings in release (or release candidate) builds but errors during development.
        if PNG_RELEASE_BUILD {
            png.flags |= PNG_FLAG_APP_WARNINGS_WARN;
        }

        png.set_write_fn(0, None, None);
        Some(png)
    }

    /// Write out all the unknown chunks for the current given location.
    // C: pngwrite.c:write_unknown_chunks
    fn write_unknown_chunks(&mut self, info: &Info, wh: u32) -> Result<()> {
        if !info.unknown_chunks.is_empty() {
            for up in info.unknown_chunks.iter() {
                if (up.location as u32) & wh != 0 {
                    // PNG_SET_UNKNOWN_CHUNKS_SUPPORTED: per-chunk handling, else write what the app set.
                    let keep = self.handle_as_unknown(&up.name[..4]);

                    if keep != PNG_HANDLE_CHUNK_NEVER
                        && ((up.name[3] & 0x20) != 0 // safe-to-copy overrides everything
                            || keep == PNG_HANDLE_CHUNK_ALWAYS
                            || (keep == PNG_HANDLE_CHUNK_AS_DEFAULT && self.unknown_default == PNG_HANDLE_CHUNK_ALWAYS))
                    {
                        if up.data.is_empty() {
                            self.warning("Writing zero-length unknown chunk");
                        }
                        self.write_chunk(&up.name[..4], &up.data)?;
                    }
                }
            }
        }
        Ok(())
    }

    // C: pngwrite.c:png_write_info_before_PLTE
    pub fn write_info_before_plte(&mut self, info: &Info) -> Result<()> {
        if self.mode & PNG_WROTE_INFO_BEFORE_PLTE == 0 {
            // Write PNG signature
            self.write_sig()?;

            // PNG_MNG_FEATURES_SUPPORTED
            if self.mode & PNG_HAVE_PNG_SIGNATURE != 0 && self.mng_features_permitted != 0 {
                self.warning("MNG features are not allowed in a PNG datastream");
                self.mng_features_permitted = 0;
            }

            // Write IHDR information.
            self.write_IHDR(
                info.width,
                info.height,
                info.bit_depth as i32,
                info.color_type as i32,
                info.compression_type as i32,
                info.filter_type as i32,
                info.interlace_type as i32,
            )?;

            // Unknown chunks first: PNG v3 colour-space chunk precedence.
            self.write_unknown_chunks(info, PNG_HAVE_IHDR)?;

            if info.valid & PNG_INFO_sBIT != 0 {
                self.write_sBIT(&info.sig_bit, info.color_type as i32)?;
            }

            // PNG v3: cLLI and mDCV precede the colour-space chunks themselves.
            if info.valid & PNG_INFO_cLLI != 0 {
                self.write_cLLI_fixed(info.max_cll, info.max_fall)?;
            }
            if info.valid & PNG_INFO_mDCV != 0 {
                self.write_mDCV_fixed(
                    info.mastering_red_x,
                    info.mastering_red_y,
                    info.mastering_green_x,
                    info.mastering_green_y,
                    info.mastering_blue_x,
                    info.mastering_blue_y,
                    info.mastering_white_x,
                    info.mastering_white_y,
                    info.mastering_max_dl,
                    info.mastering_min_dl,
                )?;
            }

            // Priority 4
            if info.valid & PNG_INFO_cICP != 0 {
                self.write_cICP(
                    info.cicp_colour_primaries,
                    info.cicp_transfer_function,
                    info.cicp_matrix_coefficients,
                    info.cicp_video_full_range_flag,
                )?;
            }

            // Priority 3
            if info.valid & PNG_INFO_iCCP != 0 {
                self.write_iCCP(&info.iccp_name, Some(&info.iccp_profile), info.iccp_proflen)?;
            }

            // Priority 2
            if info.valid & PNG_INFO_sRGB != 0 {
                self.write_sRGB(info.rendering_intent)?;
            }

            // Priority 1
            if info.valid & PNG_INFO_gAMA != 0 {
                self.write_gAMA_fixed(info.gamma)?;
            }

            // Also priority 1
            if info.valid & PNG_INFO_cHRM != 0 {
                self.write_cHRM_fixed(&info.chrm)?;
            }

            self.mode |= PNG_WROTE_INFO_BEFORE_PLTE;
        }
        Ok(())
    }

    /// `png_write_info`: writes the signature, IHDR and every chunk set on `info` that belongs in front of the
    /// image data. Set the image header ([`Png::set_IHDR`]), palette, metadata, filters and compression before
    /// this call, and write transforms (`set_bgr`, `set_packing`, ...) after it.
    // C: pngwrite.c:png_write_info
    pub fn write_info(&mut self, info: &mut Info) -> Result<()> {
        self.write_info_before_plte(info)?;

        if info.valid & PNG_INFO_PLTE != 0 {
            self.write_PLTE(&info.palette, info.num_palette as u32)?;
        } else if info.color_type as i32 == PNG_COLOR_TYPE_PALETTE as i32 {
            return Err(self.error("Valid palette required for paletted images"));
        }

        if info.valid & PNG_INFO_tRNS != 0 {
            // PNG_WRITE_INVERT_ALPHA_SUPPORTED: invert the alpha channel (in tRNS)
            if self.transformations & PNG_INVERT_ALPHA != 0
                && info.color_type as i32 == PNG_COLOR_TYPE_PALETTE as i32
            {
                let mut jend = info.num_trans as i32;
                if jend > PNG_MAX_PALETTE_LENGTH as i32 {
                    jend = PNG_MAX_PALETTE_LENGTH as i32;
                }
                for j in 0..jend as usize {
                    if let Some(a) = info.trans_alpha.get_mut(j) {
                        *a = 255u8.wrapping_sub(*a);
                    }
                }
            }
            self.write_tRNS(
                &info.trans_alpha,
                &info.trans_color,
                info.num_trans as i32,
                info.color_type as i32,
            )?;
        }

        if info.valid & PNG_INFO_bKGD != 0 {
            self.write_bKGD(&info.background, info.color_type as i32)?;
        }

        if info.valid & PNG_INFO_eXIf != 0 {
            self.write_eXIf(&info.exif, info.num_exif as i32)?;
            self.mode |= PNG_WROTE_eXIf;
        }

        if info.valid & PNG_INFO_hIST != 0 {
            self.write_hIST(&info.hist, info.num_palette as i32)?;
        }

        if info.valid & PNG_INFO_oFFs != 0 {
            self.write_oFFs(info.x_offset, info.y_offset, info.offset_unit_type as i32)?;
        }

        if info.valid & PNG_INFO_pCAL != 0 {
            self.write_pCAL(
                &info.pcal_purpose,
                info.pcal_x0,
                info.pcal_x1,
                info.pcal_type as i32,
                info.pcal_nparams as i32,
                &info.pcal_units,
                &info.pcal_params,
            )?;
        }

        if info.valid & PNG_INFO_sCAL != 0 {
            self.write_sCAL_s(
                info.scal_unit as i32,
                &info.scal_s_width,
                &info.scal_s_height,
            )?;
        }

        if info.valid & PNG_INFO_pHYs != 0 {
            self.write_pHYs(
                info.x_pixels_per_unit,
                info.y_pixels_per_unit,
                info.phys_unit_type as i32,
            )?;
        }

        if info.valid & PNG_INFO_tIME != 0 {
            self.write_tIME(&info.mod_time)?;
            self.mode |= PNG_WROTE_tIME;
        }

        if info.valid & PNG_INFO_sPLT != 0 {
            for i in 0..info.splt_palettes.len() {
                self.write_sPLT(&info.splt_palettes[i])?;
            }
        }

        // Check to see if we need to write text chunks
        for i in 0..info.text.len() {
            let compression = info.text[i].compression;
            // An internationalized chunk?
            if compression > 0 {
                // Write international chunk
                {
                    let t = &info.text[i];
                    self.write_iTXt(
                        t.compression,
                        &t.key,
                        t.lang.as_deref(),
                        t.lang_key.as_deref(),
                        t.text.as_deref(),
                    )?;
                }
                // Mark this chunk as written
                if info.text[i].compression == PNG_TEXT_COMPRESSION_NONE {
                    info.text[i].compression = PNG_TEXT_COMPRESSION_NONE_WR;
                } else {
                    info.text[i].compression = PNG_TEXT_COMPRESSION_zTXt_WR;
                }
            }
            // If we want a compressed text chunk
            else if compression == PNG_TEXT_COMPRESSION_zTXt {
                {
                    let t = &info.text[i];
                    self.write_zTXt(&t.key, t.text.as_deref(), t.compression)?;
                }
                info.text[i].compression = PNG_TEXT_COMPRESSION_zTXt_WR;
            } else if compression == PNG_TEXT_COMPRESSION_NONE {
                {
                    let t = &info.text[i];
                    self.write_tEXt(&t.key, t.text.as_deref(), 0)?;
                }
                info.text[i].compression = PNG_TEXT_COMPRESSION_NONE_WR;
            }
        }

        self.write_unknown_chunks(info, PNG_HAVE_PLTE)
    }

    /// `png_write_end`: finishes the image data, writes the text / time / unknown chunks of `info` that have not
    /// been written yet (pass a second `Info` to put chunks after the pixels) and the IEND chunk.
    // C: pngwrite.c:png_write_end
    pub fn write_end(&mut self, info: Option<&mut Info>) -> Result<()> {
        if self.mode & PNG_HAVE_IDAT == 0 {
            return Err(self.error("No IDATs written into file"));
        }

        // PNG_WRITE_CHECK_FOR_INVALID_INDEX_SUPPORTED
        if self.color_type as i32 == PNG_COLOR_TYPE_PALETTE as i32
            && self.num_palette_max >= self.num_palette as i32
        {
            self.benign_error("Wrote palette index exceeding num_palette")?;
        }

        // See if user wants us to write information chunks
        if let Some(info) = info {
            // Check to see if user has supplied a time chunk
            if info.valid & PNG_INFO_tIME != 0 && self.mode & PNG_WROTE_tIME == 0 {
                self.write_tIME(&info.mod_time)?;
            }

            // Loop through comment chunks
            for i in 0..info.text.len() {
                let compression = info.text[i].compression;
                // An internationalized chunk?
                if compression > 0 {
                    {
                        let t = &info.text[i];
                        self.write_iTXt(
                            t.compression,
                            &t.key,
                            t.lang.as_deref(),
                            t.lang_key.as_deref(),
                            t.text.as_deref(),
                        )?;
                    }
                    if info.text[i].compression == PNG_TEXT_COMPRESSION_NONE {
                        info.text[i].compression = PNG_TEXT_COMPRESSION_NONE_WR;
                    } else {
                        info.text[i].compression = PNG_TEXT_COMPRESSION_zTXt_WR;
                    }
                } else if compression >= PNG_TEXT_COMPRESSION_zTXt {
                    {
                        let t = &info.text[i];
                        self.write_zTXt(&t.key, t.text.as_deref(), t.compression)?;
                    }
                    info.text[i].compression = PNG_TEXT_COMPRESSION_zTXt_WR;
                } else if compression == PNG_TEXT_COMPRESSION_NONE {
                    {
                        let t = &info.text[i];
                        self.write_tEXt(&t.key, t.text.as_deref(), 0)?;
                    }
                    info.text[i].compression = PNG_TEXT_COMPRESSION_NONE_WR;
                }
            }

            if info.valid & PNG_INFO_eXIf != 0 && self.mode & PNG_WROTE_eXIf == 0 {
                self.write_eXIf(&info.exif, info.num_exif as i32)?;
            }

            self.write_unknown_chunks(info, PNG_AFTER_IDAT)?;
        }

        self.mode |= PNG_AFTER_IDAT;

        // Write end of PNG file
        self.write_IEND()?;

        // PNG_WRITE_FLUSH_AFTER_IEND_SUPPORTED is not defined in any libpng configuration.
        Ok(())
    }

    /// Write `num_rows` rows given as one slice per row (`png_write_rows`; `num_rows` is `rows.len()`).
    // C: pngwrite.c:png_write_rows
    pub fn write_rows(&mut self, rows: &[&[u8]]) -> Result<()> {
        for rp in rows.iter() {
            self.write_row(rp)?;
        }
        Ok(())
    }

    /// Write the whole image: one slice per image row (`image.len()` must be at least `self.height`, extra rows are
    /// ignored); for an interlaced image with `png_set_interlace_handling()` the rows are written once per pass.
    // C: pngwrite.c:png_write_image
    pub fn write_image(&mut self, image: &[&[u8]]) -> Result<()> {
        // Initialize interlace handling.  If image is not interlaced, this will set pass to 1
        let num_pass = self.set_interlace_handling();
        // Loop through passes
        for _pass in 0..num_pass {
            // Loop through image
            for i in 0..self.height as usize {
                // DEVIATION: C reads `image[i]` unchecked; a missing row is an error here (no panic).
                let rp: &[u8] = match image.get(i) {
                    Some(r) => r,
                    None => return Err(self.error("png_write_image: too few row pointers")),
                };
                self.write_row(rp)?;
            }
        }
        Ok(())
    }

    /// Write one row of user data. `row` must hold at least `PNG_ROWBYTES(usr_channels * usr_bit_depth, usr_width)`
    /// bytes unless the row is skipped by interlace handling (then it is not read, like C's NULL-safe skip).
    // C: pngwrite.c:png_write_row
    pub fn write_row(&mut self, row: &[u8]) -> Result<()> {
        // Initialize transformations and other stuff if first time
        if self.row_number == 0 && self.pass == 0 {
            // Make sure we wrote the header info
            if self.mode & PNG_WROTE_INFO_BEFORE_PLTE == 0 {
                return Err(self.error("png_write_info was never called before png_write_row"));
            }

            // (the "transform defined out" warnings of C cannot occur: every write transform is compiled in)

            self.write_start_row()?;
        }

        // If interlaced and not interested in row, return
        if self.interlaced != 0 && self.transformations & PNG_INTERLACE != 0 {
            let rn = self.row_number;
            let skip = match self.pass {
                0 => rn & 0x07 != 0,
                1 => rn & 0x07 != 0 || self.width < 5,
                2 => rn & 0x07 != 4,
                3 => rn & 0x03 != 0 || self.width < 3,
                4 => rn & 0x03 != 2,
                5 => rn & 0x01 != 0 || self.width < 2,
                6 => rn & 0x01 == 0,
                _ => false, // error: ignore it
            };
            if skip {
                return self.write_finish_row();
            }
        }

        // Set up row info for transformations
        let mut row_info = RowInfo {
            color_type: self.color_type,
            width: self.usr_width,
            channels: self.usr_channels,
            bit_depth: self.usr_bit_depth,
            pixel_depth: 0,
            rowbytes: 0,
        };
        row_info.pixel_depth =
            (row_info.bit_depth as u32).wrapping_mul(row_info.channels as u32) as u8;
        row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_info.width as usize);

        // Copy user's row into buffer, leaving room for filter byte.
        {
            let rb = row_info.rowbytes;
            // DEVIATION: C memcpy()s unchecked; a short user row is an error here (no panic).
            if row.len() < rb {
                return Err(self.error("png_write_row: row buffer too short"));
            }
            let start = ROW_OFF + 1;
            match self.big_row_buf.get_mut(start..start + rb) {
                Some(dst) => dst.copy_from_slice(&row[..rb]),
                None => return Err(self.error("png_write_row: internal row buffer too small")),
            }
        }

        // Handle interlacing
        if self.interlaced != 0 && self.pass < 6 && self.transformations & PNG_INTERLACE != 0 {
            let mut buf = std::mem::take(&mut self.big_row_buf);
            crate::wutil::do_write_interlace(
                &mut row_info,
                &mut buf[ROW_OFF + 1..],
                self.pass as i32,
            );
            self.big_row_buf = buf;
            // This should always get caught above, but still ...
            if row_info.width == 0 {
                return self.write_finish_row();
            }
        }

        // Handle other transformations
        if self.transformations != 0 {
            self.do_write_transformations(&mut row_info)?;
        }

        // At this point the row_info pixel depth must match the 'transformed' depth, which is also the output depth.
        if row_info.pixel_depth != self.pixel_depth
            || row_info.pixel_depth != self.transformed_pixel_depth
        {
            return Err(self.error("internal write transform logic error"));
        }

        // Write filter_method 64 (intrapixel differencing) only if the app called png_permit_mng_features with a
        // mask that included PNG_FLAG_MNG_FILTER_64, the filter_method is 64 and the color_type is RGB or RGBA.
        if self.mng_features_permitted & PNG_FLAG_MNG_FILTER_64 as u32 != 0
            && self.filter_type as u32 == PNG_INTRAPIXEL_DIFFERENCING
        {
            let mut buf = std::mem::take(&mut self.big_row_buf);
            do_write_intrapixel(&row_info, &mut buf[ROW_OFF + 1..]);
            self.big_row_buf = buf;
        }

        // Check for out-of-range palette index
        if row_info.color_type as i32 == PNG_COLOR_TYPE_PALETTE as i32 && self.num_palette_max >= 0
        {
            self.do_check_palette_indexes(&row_info);
        }

        // Find a filter if necessary, filter the row and write it out.
        self.write_find_filter(&row_info)?;

        if let Some(mut f) = self.write_row_fn.take() {
            let (rn, pass) = (self.row_number, self.pass as i32);
            let r = f(self, rn, pass);
            if self.write_row_fn.is_none() {
                self.write_row_fn = Some(f);
            }
            r?;
        }
        Ok(())
    }

    /// Set the automatic flush interval or 0 to turn flushing off.
    // C: pngwrite.c:png_set_flush
    pub fn set_flush(&mut self, nrows: i32) {
        self.flush_dist = if nrows < 0 { 0 } else { nrows as u32 };
    }

    /// Flush the current output buffers now.
    // C: pngwrite.c:png_write_flush
    pub fn write_flush(&mut self) -> Result<()> {
        // We have already written out all of the data
        if self.row_number >= self.num_rows {
            return Ok(());
        }

        self.compress_IDAT(&[], rs_zlib::Z_SYNC_FLUSH)?;
        self.flush_rows = 0;
        self.flush()
    }

    /// Free any memory used in the struct without dropping it.
    // C: pngwrite.c:png_write_destroy
    pub fn write_destroy(&mut self) {
        // Free any memory zlib uses
        if self.flags & PNG_FLAG_ZSTREAM_INITIALIZED != 0 {
            self.zstream.def = None; // deflateEnd
        }

        // Free our memory.
        self.free_buffer_list(0);
        self.big_row_buf = Vec::new();
        self.big_prev_row = Vec::new();
        self.try_row = Vec::new();
        self.tst_row = Vec::new();

        self.chunk_list = Vec::new();

        // Free the independent copy of trans_alpha owned by png_struct.
        self.trans_alpha = Vec::new();

        // Free the independent copy of the palette owned by png_struct.
        self.palette = Vec::new();
    }

    /// `png_destroy_write_struct`: free the info data (if given) and the write state; the struct itself is freed by
    /// being dropped.
    // C: pngwrite.c:png_destroy_write_struct
    pub fn destroy_write_struct(mut self: Box<Png>, info: Option<&mut Info>) {
        if let Some(info) = info {
            self.free_data(info, PNG_FREE_ALL, -1);
            *info = Info::new();
        }
        self.write_destroy();
        self.destroy_png_struct();
    }

    /// `png_set_filter`: allow the application to select one or more row filters to use. `method` is
    /// `PNG_FILTER_TYPE_BASE`; `filters` is a combination of `PNG_FILTER_NONE`, `_SUB`, `_UP`, `_AVG`, `_PAETH`
    /// (or `PNG_ALL_FILTERS`), from which the writer picks per row.
    // C: pngwrite.c:png_set_filter
    pub fn set_filter(&mut self, method: i32, filters: i32) -> Result<()> {
        let mut method = method;
        let mut filters = filters;

        // PNG_MNG_FEATURES_SUPPORTED
        if self.mng_features_permitted & PNG_FLAG_MNG_FILTER_64 as u32 != 0
            && method == PNG_INTRAPIXEL_DIFFERENCING as i32
        {
            method = PNG_FILTER_TYPE_BASE as i32;
        }

        if method == PNG_FILTER_TYPE_BASE as i32 {
            match filters & (PNG_ALL_FILTERS as i32 | 0x07) {
                5..=7 => {
                    self.app_error("Unknown row filter for method 0")?;
                    // FALLTHROUGH
                    self.do_filter = PNG_FILTER_NONE as u8;
                }
                x if x == PNG_FILTER_VALUE_NONE as i32 => self.do_filter = PNG_FILTER_NONE as u8,
                x if x == PNG_FILTER_VALUE_SUB as i32 => self.do_filter = PNG_FILTER_SUB as u8,
                x if x == PNG_FILTER_VALUE_UP as i32 => self.do_filter = PNG_FILTER_UP as u8,
                x if x == PNG_FILTER_VALUE_AVG as i32 => self.do_filter = PNG_FILTER_AVG as u8,
                x if x == PNG_FILTER_VALUE_PAETH as i32 => self.do_filter = PNG_FILTER_PAETH as u8,
                _ => self.do_filter = filters as u8,
            }

            // PNG_WRITE_FILTER_SUPPORTED: if the row buffer is allocated the image has started and the filter buffers
            // for the selected filters must exist (prev_row cannot be added late).
            if !self.big_row_buf.is_empty() {
                let up_avg_paeth = (PNG_FILTER_UP | PNG_FILTER_AVG | PNG_FILTER_PAETH) as i32;
                let sub_avg_paeth = (PNG_FILTER_SUB | PNG_FILTER_AVG | PNG_FILTER_PAETH) as i32;

                // Repeat the checks in png_write_start_row; 1 pixel high or wide images cannot benefit from certain
                // filters.
                if self.height == 1 {
                    filters &= !up_avg_paeth;
                }
                if self.width == 1 {
                    filters &= !sub_avg_paeth;
                }

                if filters & up_avg_paeth != 0 && self.big_prev_row.is_empty() {
                    // Benign: the previous row is not available so the filter can't be used.
                    self.app_warning("png_set_filter: UP/AVG/PAETH cannot be added after start")?;
                    filters &= !up_avg_paeth;
                }

                let mut num_filters = 0;
                if filters & PNG_FILTER_SUB as i32 != 0 {
                    num_filters += 1;
                }
                if filters & PNG_FILTER_UP as i32 != 0 {
                    num_filters += 1;
                }
                if filters & PNG_FILTER_AVG as i32 != 0 {
                    num_filters += 1;
                }
                if filters & PNG_FILTER_PAETH as i32 != 0 {
                    num_filters += 1;
                }

                // Allocate needed row buffers if they have not already been allocated.
                let buf_size = png_rowbytes(
                    self.usr_channels as usize * self.usr_bit_depth as usize,
                    self.width as usize,
                ) + 1;

                if self.try_row.is_empty() {
                    self.try_row = self.alloc_row_buffer(buf_size)?;
                }

                if num_filters > 1 && self.tst_row.is_empty() {
                    self.tst_row = self.alloc_row_buffer(buf_size)?;
                }
            }
            self.do_filter = filters as u8;
            Ok(())
        } else {
            Err(self.error("Unknown custom filter method"))
        }
    }

    /// `png_malloc(png_ptr, size)` for a filter work buffer: "Out of memory" error when the allocator refuses.
    fn alloc_row_buffer(&mut self, size: usize) -> Result<Vec<u8>> {
        if size > self.alloc_limit {
            return Err(self.error("Out of memory"));
        }
        Ok(vec![0u8; size])
    }

    /// DEPRECATED: does nothing (kept for API compatibility).
    // C: pngwrite.c:png_set_filter_heuristics
    pub fn set_filter_heuristics(
        &mut self,
        heuristic_method: i32,
        num_weights: i32,
        filter_weights: &[f64],
        filter_costs: &[f64],
    ) {
        let _ = (heuristic_method, num_weights, filter_weights, filter_costs);
    }

    /// DEPRECATED: does nothing (kept for API compatibility).
    // C: pngwrite.c:png_set_filter_heuristics_fixed
    pub fn set_filter_heuristics_fixed(
        &mut self,
        heuristic_method: i32,
        num_weights: i32,
        filter_weights: &[i32],
        filter_costs: &[i32],
    ) {
        let _ = (heuristic_method, num_weights, filter_weights, filter_costs);
    }

    /// `png_set_compression_level`: the zlib level for the image data, 0 (stored) to 9 (smallest).
    // C: pngwrite.c:png_set_compression_level
    pub fn set_compression_level(&mut self, level: i32) {
        self.zlib_level = level;
    }

    // C: pngwrite.c:png_set_compression_mem_level
    pub fn set_compression_mem_level(&mut self, mem_level: i32) {
        self.zlib_mem_level = mem_level;
    }

    // C: pngwrite.c:png_set_compression_strategy
    pub fn set_compression_strategy(&mut self, strategy: i32) {
        // The flag setting here prevents the libpng dynamic selection of strategy.
        self.flags |= PNG_FLAG_ZLIB_CUSTOM_STRATEGY;
        self.zlib_strategy = strategy;
    }

    /// If PNG_WRITE_OPTIMIZE_CMF_SUPPORTED is defined, libpng will use a smaller value of window_bits if it can do so
    /// safely.
    // C: pngwrite.c:png_set_compression_window_bits
    pub fn set_compression_window_bits(&mut self, window_bits: i32) {
        let mut window_bits = window_bits;
        if window_bits > 15 {
            self.warning("Only compression windows <= 32k supported by PNG");
            window_bits = 15;
        } else if window_bits < 8 {
            self.warning("Only compression windows >= 256 supported by PNG");
            window_bits = 8;
        }
        self.zlib_window_bits = window_bits;
    }

    // C: pngwrite.c:png_set_compression_method
    pub fn set_compression_method(&mut self, method: i32) {
        // This would produce an invalid PNG file if it worked, but deflate will fault it, so just warn here.
        if method != 8 {
            self.warning("Only compression method 8 is supported by PNG");
        }
        self.zlib_method = method;
    }

    // C: pngwrite.c:png_set_text_compression_level
    pub fn set_text_compression_level(&mut self, level: i32) {
        self.zlib_text_level = level;
    }

    // C: pngwrite.c:png_set_text_compression_mem_level
    pub fn set_text_compression_mem_level(&mut self, mem_level: i32) {
        self.zlib_text_mem_level = mem_level;
    }

    // C: pngwrite.c:png_set_text_compression_strategy
    pub fn set_text_compression_strategy(&mut self, strategy: i32) {
        self.zlib_text_strategy = strategy;
    }

    // C: pngwrite.c:png_set_text_compression_window_bits
    pub fn set_text_compression_window_bits(&mut self, window_bits: i32) {
        let mut window_bits = window_bits;
        if window_bits > 15 {
            self.warning("Only compression windows <= 32k supported by PNG");
            window_bits = 15;
        } else if window_bits < 8 {
            self.warning("Only compression windows >= 256 supported by PNG");
            window_bits = 8;
        }
        self.zlib_text_window_bits = window_bits;
    }

    // C: pngwrite.c:png_set_text_compression_method
    pub fn set_text_compression_method(&mut self, method: i32) {
        if method != 8 {
            self.warning("Only compression method 8 is supported by PNG");
        }
        self.zlib_text_method = method;
    }

    // C: pngwrite.c:png_set_write_status_fn
    pub fn set_write_status_fn(&mut self, write_row_fn: Option<StatusFn>) {
        self.write_row_fn = write_row_fn;
    }

    // C: pngwrite.c:png_set_write_user_transform_fn
    pub fn set_write_user_transform_fn(
        &mut self,
        write_user_transform_fn: Option<UserTransformFn>,
    ) {
        self.transformations |= PNG_USER_TRANSFORM as u32;
        self.write_user_transform_fn = write_user_transform_fn;
    }

    /// The high-level write: header, transforms selected by `PNG_TRANSFORM_*` bits, all rows from
    /// `info.row_pointers` (see `png_set_rows`) and the end of the file. (`params` of C is unused.)
    // C: pngwrite.c:png_write_png
    pub fn write_png(&mut self, info: &mut Info, transforms: i32) -> Result<()> {
        if !self.write_png_begin(info, transforms)? {
            return Ok(());
        }
        self.write_png_rows_and_end(info)
    }

    /// First half of `png_write_png`: the IDAT check, `png_write_info` and the `PNG_TRANSFORM_*` selection (split out
    /// so the C-ABI crate can supply the row data from application memory in between; see `png-capi`). Returns
    /// `Ok(false)` when C returns early (no rows set and the app error was only a warning).
    // C: pngwrite.c:png_write_png
    pub fn write_png_begin(&mut self, info: &mut Info, transforms: i32) -> Result<bool> {
        if info.valid & PNG_INFO_IDAT == 0 {
            self.app_error("no rows for png_write_image to write")?;
            return Ok(false);
        }

        // Write the file header information.
        self.write_info(info)?;

        // ------ these transformations don't touch the info structure -------

        // Invert monochrome pixels
        if transforms & PNG_TRANSFORM_INVERT_MONO != 0 {
            self.set_invert_mono();
        }

        // Shift the pixels up to a legal bit depth and fill in as appropriate to correctly scale the image.
        if transforms & PNG_TRANSFORM_SHIFT != 0 && info.valid & PNG_INFO_sBIT != 0 {
            let sig_bit = info.sig_bit;
            self.set_shift(Some(&sig_bit))?;
        }

        // Pack pixels into bytes
        if transforms & PNG_TRANSFORM_PACKING != 0 {
            self.set_packing();
        }

        // Swap location of alpha bytes from ARGB to RGBA
        if transforms & PNG_TRANSFORM_SWAP_ALPHA != 0 {
            self.set_swap_alpha();
        }

        // Remove a filler (X) from XRGB/RGBX/AG/GA into to convert it into RGB; the code expects the input color type
        // to be G or RGB; no alpha channel.
        if transforms & (PNG_TRANSFORM_STRIP_FILLER_AFTER | PNG_TRANSFORM_STRIP_FILLER_BEFORE) != 0
        {
            if transforms & PNG_TRANSFORM_STRIP_FILLER_AFTER != 0 {
                if transforms & PNG_TRANSFORM_STRIP_FILLER_BEFORE != 0 {
                    self.app_error("PNG_TRANSFORM_STRIP_FILLER: BEFORE+AFTER not supported")?;
                }
                // Continue if ignored - this is the pre-1.6.10 behavior
                self.set_filler(0, PNG_FILLER_AFTER)?;
            } else if transforms & PNG_TRANSFORM_STRIP_FILLER_BEFORE != 0 {
                self.set_filler(0, PNG_FILLER_BEFORE)?;
            }
        }

        // Flip BGR pixels to RGB
        if transforms & PNG_TRANSFORM_BGR != 0 {
            self.set_bgr();
        }

        // Swap bytes of 16-bit files to most significant byte first
        if transforms & PNG_TRANSFORM_SWAP_ENDIAN != 0 {
            self.set_swap();
        }

        // Swap bits of 1-bit, 2-bit, 4-bit packed pixel formats
        if transforms & PNG_TRANSFORM_PACKSWAP != 0 {
            self.set_packswap();
        }

        // Invert the alpha channel from opacity to transparency
        if transforms & PNG_TRANSFORM_INVERT_ALPHA != 0 {
            self.set_invert_alpha();
        }

        // ----------------------- end of transformations -------------------
        Ok(true)
    }

    /// Second half of `png_write_png`: `png_write_image(info->row_pointers)` and `png_write_end`.
    // C: pngwrite.c:png_write_png
    pub fn write_png_rows_and_end(&mut self, info: &mut Info) -> Result<()> {
        // Write the bits (png_write_image(png_ptr, info_ptr->row_pointers))
        let rows_owned = match info.row_pointers.take() {
            Some(r) => r,
            // DEVIATION: C dereferences a NULL row_pointers here.
            None => return Err(self.error("no rows for png_write_image to write")),
        };
        let r = {
            let rows: Vec<&[u8]> = rows_owned.iter().map(|v| v.as_slice()).collect();
            self.write_image(&rows)
        };
        info.row_pointers = Some(rows_owned);
        r?;

        // It is REQUIRED to call this to finish writing the rest of the file
        self.write_end(Some(info))
    }
}
