//! pngread.c (non-simplified): `png_read_info`, `png_read_row(s)`, `png_read_image`, `png_read_end`, `png_read_png`, ... Owner: worker "read".
//!
//! # Reading a PNG
//!
//! The sequence is the one of the libpng manual: create the struct, say where the bytes come from, read the
//! header, choose transforms, read the rows, read the end.
//!
//! ```
//! use rs_libpng::png::PNG_LIBPNG_VER_STRING;
//! use rs_libpng::*;
//!
//! # fn main() -> Result<()> {
//! # let file = {
//! #     let mut image = simplified::Image::new();
//! #     (image.width, image.height, image.format) = (3, 2, PNG_FORMAT_GRAY as u32);
//! #     image.write_to_memory(false, &[10, 20, 30, 40, 50, 60], 0, None).unwrap()
//! # };
//! let mut png = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version");
//! let mut info = Info::new();
//! png.init_io_read(Box::new(std::io::Cursor::new(file))); // any `std::io::Read`
//!
//! png.read_info(&mut info)?;
//! let ihdr = png.get_IHDR(&info)?;
//! assert_eq!((ihdr.width, ihdr.height, ihdr.bit_depth), (3, 2, 8));
//!
//! png.set_gray_to_rgb()?; // transforms go here
//! png.set_interlace_handling();
//! png.read_update_info(&mut info)?; // `info` now describes the rows as delivered
//!
//! let mut rows = vec![vec![0u8; png.get_rowbytes(&info)]; ihdr.height as usize];
//! let mut refs: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
//! png.read_image(&mut refs)?;
//! png.read_end(Some(&mut info))?;
//! assert_eq!(rows[1], [40, 40, 40, 50, 50, 50, 60, 60, 60]);
//! # Ok(())
//! # }
//! ```
//!
//! [`Png::read_png`] does all of this in one call and leaves the rows in `info` ([`Png::get_rows`]).
use crate::consts::*;
use crate::rrow::{do_read_interlace, read_filter_row};
use crate::types::*;

/// `png_do_read_intrapixel`: undoes intrapixel differencing (MNG).
// C: pngread.c:png_do_read_intrapixel
fn do_read_intrapixel(row_info: &RowInfo, row: &mut [u8]) {
    if row_info.color_type & PNG_COLOR_MASK_COLOR != 0 {
        let row_width = row_info.width as usize;
        if row_info.bit_depth == 8 {
            let bytes_per_pixel = if row_info.color_type == PNG_COLOR_TYPE_RGB {
                3
            } else if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
                4
            } else {
                return;
            };
            for i in 0..row_width {
                let rp = i * bytes_per_pixel;
                if rp + 2 >= row.len() {
                    break;
                }
                row[rp] = ((256 + u32::from(row[rp]) + u32::from(row[rp + 1])) & 0xff) as u8;
                row[rp + 2] =
                    ((256 + u32::from(row[rp + 2]) + u32::from(row[rp + 1])) & 0xff) as u8;
            }
        } else if row_info.bit_depth == 16 {
            let bytes_per_pixel = if row_info.color_type == PNG_COLOR_TYPE_RGB {
                6
            } else if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
                8
            } else {
                return;
            };
            for i in 0..row_width {
                let rp = i * bytes_per_pixel;
                if rp + 5 >= row.len() {
                    break;
                }
                let s0 = (u32::from(row[rp]) << 8) | u32::from(row[rp + 1]);
                let s1 = (u32::from(row[rp + 2]) << 8) | u32::from(row[rp + 3]);
                let s2 = (u32::from(row[rp + 4]) << 8) | u32::from(row[rp + 5]);
                let red = (s0.wrapping_add(s1).wrapping_add(65536)) & 0xffff;
                let blue = (s2.wrapping_add(s1).wrapping_add(65536)) & 0xffff;
                row[rp] = ((red >> 8) & 0xff) as u8;
                row[rp + 1] = (red & 0xff) as u8;
                row[rp + 4] = ((blue >> 8) & 0xff) as u8;
                row[rp + 5] = (blue & 0xff) as u8;
            }
        }
    }
}

impl Png {
    /// `png_handle_chunk(png_ptr, info_ptr, length)` for a possibly NULL `info_ptr` (png_read_end): a NULL info is
    /// modelled by a scratch `Info` that is dropped afterwards (the IHDR/IEND handlers only touch `info_ptr` after
    /// their "out of place"/"duplicate" checks, which fail first when this is reached).
    fn handle_chunk_opt(&mut self, info: Option<&mut Info>, length: u32) -> Result<()> {
        match info {
            Some(i) => self.handle_chunk(i, length).map(|_| ()),
            None => {
                let mut scratch = Info::new();
                self.handle_chunk(&mut scratch, length).map(|_| ())
            }
        }
    }

    /// `png_create_read_struct`: a new read struct. `user_png_ver` is the version the caller was built against,
    /// normally [`crate::png::PNG_LIBPNG_VER_STRING`]; `None` is returned when it does not match this library.
    /// `error_fn` / `warn_fn` replace the default handlers, which print to stderr; `error_ptr` is an opaque token
    /// (pass 0).
    // C: pngread.c:png_create_read_struct
    pub fn create_read_struct(
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Box<Png>> {
        Png::create_read_struct_2(user_png_ver, error_ptr, error_fn, warn_fn, 0)
    }

    /// `png_create_read_struct_2` (the malloc/free callbacks are the C-ABI crate's business; `mem_ptr` is the token).
    // C: pngread.c:png_create_read_struct_2
    pub fn create_read_struct_2(
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
        mem_ptr: usize,
    ) -> Option<Box<Png>> {
        let mut png = Png::create_png_struct(true, user_png_ver, error_ptr, error_fn, warn_fn)?;
        png.mem_ptr = mem_ptr;
        png.mode = PNG_IS_READ_STRUCT;
        // Added in libpng-1.6.0; can be used to detect a read structure.
        png.idat_read_size = PNG_IDAT_READ_SIZE;
        // PNG_BENIGN_READ_ERRORS_SUPPORTED
        png.flags |= PNG_FLAG_BENIGN_ERRORS_WARN;
        // In stable builds only warn if an application error can be completely handled (PNG_RELEASE_BUILD is 1).
        png.flags |= PNG_FLAG_APP_WARNINGS_WARN;
        png.set_read_fn(0, None);
        Some(png)
    }

    /// `png_read_info`: reads the signature and every chunk in front of the image data into `info`. Afterwards the
    /// `get_*` accessors work and the read transforms can be set.
    // C: pngread.c:png_read_info
    pub fn read_info(&mut self, info: &mut Info) -> Result<()> {
        // Read and check the PNG file signature.
        self.read_sig(info)?;

        loop {
            let (length, chunk_name) = self.read_chunk_header()?;

            // IDAT logic needs to happen here to simplify getting the two flags right.
            if chunk_name == CHUNK_IDAT {
                if self.mode & PNG_HAVE_IHDR == 0 {
                    return Err(self.chunk_error("Missing IHDR before IDAT"));
                } else if self.color_type == PNG_COLOR_TYPE_PALETTE
                    && self.mode & PNG_HAVE_PLTE == 0
                {
                    return Err(self.chunk_error("Missing PLTE before IDAT"));
                } else if self.mode & PNG_AFTER_IDAT != 0 {
                    self.chunk_benign_error("Too many IDATs found")?;
                }
                self.mode |= PNG_HAVE_IDAT;
            } else if self.mode & PNG_HAVE_IDAT != 0 {
                self.mode |= PNG_HAVE_CHUNK_AFTER_IDAT;
                self.mode |= PNG_AFTER_IDAT;
            }

            if chunk_name == CHUNK_IHDR || chunk_name == CHUNK_IEND {
                self.handle_chunk(info, length)?;
            } else {
                let keep = self.chunk_unknown_handling(chunk_name);
                if keep != 0 {
                    self.handle_unknown(info, length, keep)?;
                    if chunk_name == CHUNK_PLTE {
                        self.mode |= PNG_HAVE_PLTE;
                    } else if chunk_name == CHUNK_IDAT {
                        self.idat_size = 0; // it has been consumed
                        break;
                    }
                } else if chunk_name == CHUNK_IDAT {
                    self.idat_size = length;
                    break;
                } else {
                    self.handle_chunk(info, length)?;
                }
            }
        }
        Ok(())
    }

    /// `png_read_update_info`: applies the transforms requested so far to `info`, so that
    /// [`Png::get_rowbytes`], [`Png::get_channels`] and [`Png::get_bit_depth`] describe the rows the reader will
    /// deliver. Call it once, after the last `set_*` transform and before reading rows.
    // C: pngread.c:png_read_update_info
    pub fn read_update_info(&mut self, info: &mut Info) -> Result<()> {
        if self.flags & PNG_FLAG_ROW_INIT == 0 {
            self.read_start_row()?;
            self.read_transform_info(info)?;
        } else {
            // New in 1.6.0 this avoids the bug of doing the initializations twice
            self.app_error("png_read_update_info/png_start_read_image: duplicate call")?;
        }
        Ok(())
    }

    /// `png_start_read_image`
    // C: pngread.c:png_start_read_image
    pub fn start_read_image(&mut self) -> Result<()> {
        if self.flags & PNG_FLAG_ROW_INIT == 0 {
            self.read_start_row()?;
        } else {
            self.app_error("png_start_read_image/png_read_update_info: duplicate call")?;
        }
        Ok(())
    }

    /// `png_read_row(png_ptr, row, dsp_row)`; `None` is NULL. Reads the next row into `row` (at least
    /// [`Png::get_rowbytes`] bytes). For an interlaced file call [`Png::set_interlace_handling`] first and read
    /// every row once per pass it returned, into the same buffers.
    // C: pngread.c:png_read_row
    pub fn read_row(&mut self, row: Option<&mut [u8]>, dsp_row: Option<&mut [u8]>) -> Result<()> {
        // png_read_start_row sets the information (in particular iwidth) for this interlace pass.
        if self.flags & PNG_FLAG_ROW_INIT == 0 {
            self.read_start_row()?;
        }

        // row_info is a local; width is that of the current interlaced row.
        let mut row_info = RowInfo {
            width: self.iwidth,
            rowbytes: 0,
            color_type: self.color_type,
            bit_depth: self.bit_depth,
            channels: self.channels,
            pixel_depth: self.pixel_depth,
        };
        row_info.rowbytes =
            png_rowbytes(usize::from(row_info.pixel_depth), row_info.width as usize);

        // (The "transform defined out" warnings of the C only exist in de-configured builds.)

        // If interlaced and we do not need a new row, combine row and return. The pixels from previous rows
        // have been transformed already; like can only be combined with like.
        if self.interlaced != 0 && self.transformations & PNG_INTERLACE != 0 {
            let rn = self.row_number;
            let w = self.width;
            // (skip this row?, combine into dsp_row when skipping?)
            let (skip, dsp_cond) = match self.pass {
                0 => (rn & 0x07 != 0, true),
                1 => (rn & 0x07 != 0 || w < 5, true),
                2 => (rn & 0x07 != 4, rn & 4 != 0),
                3 => (rn & 3 != 0 || w < 3, true),
                4 => (rn & 3 != 2, rn & 2 != 0),
                5 => (rn & 1 != 0 || w < 2, true),
                _ => (rn & 1 == 0, false),
            };
            if skip {
                if dsp_cond {
                    if let Some(d) = dsp_row {
                        self.combine_row(d, 1)?;
                    }
                }
                self.read_finish_row()?;
                return Ok(());
            }
        }

        if self.mode & PNG_HAVE_IDAT == 0 {
            return Err(self.error("Invalid attempt to read row data"));
        }

        // Fill the row with IDAT data.
        let need = row_info.rowbytes + 1;
        let mut buf = std::mem::take(&mut self.big_row_buf);
        if buf.len() < ROW_OFF + need {
            // DEVIATION (UB in C): the row buffer was never allocated (or is too small).
            self.big_row_buf = buf;
            return Err(self.error("internal row buffer error"));
        }
        buf[ROW_OFF] = 255; // to force error if no data was found
        let r = self.read_idat_data(Some(&mut buf[ROW_OFF..ROW_OFF + need]), need);
        if let Err(e) = r {
            self.big_row_buf = buf;
            return Err(e);
        }

        let filter = buf[ROW_OFF];
        if filter > PNG_FILTER_VALUE_NONE {
            if filter < PNG_FILTER_VALUE_LAST {
                let prev = std::mem::take(&mut self.big_prev_row);
                read_filter_row(
                    self,
                    &row_info,
                    &mut buf[ROW_OFF + 1..],
                    prev.get(ROW_OFF + 1..).unwrap_or(&[]),
                    filter,
                );
                self.big_prev_row = prev;
            } else {
                self.big_row_buf = buf;
                return Err(self.error("bad adaptive filter value"));
            }
        }

        // prev_row = row_buf for this row's rowbytes + 1.
        if self.big_prev_row.len() >= ROW_OFF + need {
            self.big_prev_row[ROW_OFF..ROW_OFF + need]
                .copy_from_slice(&buf[ROW_OFF..ROW_OFF + need]);
        }

        // PNG_MNG_FEATURES_SUPPORTED: intrapixel differencing
        if self.mng_features_permitted & (PNG_FLAG_MNG_FILTER_64 as u32) != 0
            && u32::from(self.filter_type) == PNG_INTRAPIXEL_DIFFERENCING
        {
            do_read_intrapixel(&row_info, &mut buf[ROW_OFF + 1..]);
        }
        self.big_row_buf = buf;

        // PNG_READ_TRANSFORMS_SUPPORTED + PNG_CHECK_FOR_INVALID_INDEX_SUPPORTED
        if self.transformations != 0 || self.num_palette_max >= 0 {
            self.do_read_transformations(&mut row_info)?;
        }

        // The transformed pixel depth should match the depth now in row_info.
        if self.transformed_pixel_depth == 0 {
            self.transformed_pixel_depth = row_info.pixel_depth;
            if row_info.pixel_depth > self.maximum_pixel_depth {
                return Err(self.error("sequential row overflow"));
            }
        } else if self.transformed_pixel_depth != row_info.pixel_depth {
            return Err(self.error("internal sequential row size calculation error"));
        }

        // Expand interlaced rows to full size
        if self.interlaced != 0 && self.transformations & PNG_INTERLACE != 0 {
            if self.pass < 6 {
                let mut buf = std::mem::take(&mut self.big_row_buf);
                do_read_interlace(
                    &mut row_info,
                    &mut buf[ROW_OFF + 1..],
                    i32::from(self.pass),
                    self.transformations,
                );
                self.big_row_buf = buf;
            }
            if let Some(d) = dsp_row {
                self.combine_row(d, 1)?;
            }
            if let Some(r) = row {
                self.combine_row(r, 0)?;
            }
        } else {
            if let Some(r) = row {
                self.combine_row(r, -1)?;
            }
            if let Some(d) = dsp_row {
                self.combine_row(d, -1)?;
            }
        }
        self.read_finish_row()?;

        if let Some(mut f) = self.read_row_fn.take() {
            let (rn, pass) = (self.row_number, i32::from(self.pass));
            let r = f(self, rn, pass);
            if self.read_row_fn.is_none() {
                self.read_row_fn = Some(f);
            }
            r?;
        }
        Ok(())
    }

    /// `png_read_rows(png_ptr, row, display_row, num_rows)`
    // C: pngread.c:png_read_rows
    pub fn read_rows(
        &mut self,
        row: Option<&mut [&mut [u8]]>,
        display_row: Option<&mut [&mut [u8]]>,
        num_rows: u32,
    ) -> Result<()> {
        match (row, display_row) {
            (Some(rp), Some(dp)) => {
                for i in 0..num_rows as usize {
                    let rptr = rp.get_mut(i).map(|r| &mut **r);
                    let dptr = dp.get_mut(i).map(|r| &mut **r);
                    self.read_row(rptr, dptr)?;
                }
            }
            (Some(rp), None) => {
                for i in 0..num_rows as usize {
                    let rptr = rp.get_mut(i).map(|r| &mut **r);
                    self.read_row(rptr, None)?;
                }
            }
            (None, Some(dp)) => {
                for i in 0..num_rows as usize {
                    let dptr = dp.get_mut(i).map(|r| &mut **r);
                    self.read_row(None, dptr)?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// `png_read_image(png_ptr, image)`: reads the whole image, one slice per row, each at least
    /// [`Png::get_rowbytes`] bytes. Interlaced files are assembled here.
    // C: pngread.c:png_read_image
    pub fn read_image(&mut self, image: &mut [&mut [u8]]) -> Result<()> {
        let pass;
        // PNG_READ_INTERLACING_SUPPORTED
        if self.flags & PNG_FLAG_ROW_INIT == 0 {
            pass = self.set_interlace_handling();
            // And make sure transforms are initialized.
            self.start_read_image()?;
        } else {
            if self.interlaced != 0 && self.transformations & PNG_INTERLACE == 0 {
                // The caller called png_start_read_image or png_read_update_info without first turning on the
                // PNG_INTERLACE transform. This can be fixed here, but the caller should do it.
                self.warning("Interlace handling should be turned on when using png_read_image");
                // Make sure this is set correctly
                self.num_rows = self.height;
            }
            // Obtain the pass number, which also turns on the PNG_INTERLACE flag in the above error case.
            pass = self.set_interlace_handling();
        }

        let image_height = self.height;
        for _ in 0..pass {
            for i in 0..image_height as usize {
                let rp = image.get_mut(i).map(|r| &mut **r);
                self.read_row(rp, None)?;
            }
        }
        Ok(())
    }

    /// `png_read_end(png_ptr, info_ptr)`; `None` is a NULL `info_ptr`. Reads the chunks after the image data
    /// (into `info` when given) up to IEND; a file cut short after its pixels is detected here.
    // C: pngread.c:png_read_end
    pub fn read_end(&mut self, info: Option<&mut Info>) -> Result<()> {
        let mut info = info;
        // If png_read_end is called in the middle of reading the rows, there may still be pending IDAT data and
        // an owned zstream. If it is called before row reading starts, there is pending IDAT data but no owned
        // zstream.
        if self.chunk_unknown_handling(CHUNK_IDAT) == 0 {
            self.read_finish_idat()?;
        }

        // Report invalid palette index; added at libpng-1.5.10
        if self.color_type == PNG_COLOR_TYPE_PALETTE
            && self.num_palette_max >= i32::from(self.num_palette)
        {
            self.benign_error("Read palette index exceeding num_palette")?;
        }

        loop {
            let (length, chunk_name) = self.read_chunk_header()?;

            if chunk_name != CHUNK_IDAT {
                // These flags must be set consistently for all non-IDAT chunks, including the unknown chunks.
                self.mode |= PNG_HAVE_CHUNK_AFTER_IDAT | PNG_AFTER_IDAT;
            }

            if chunk_name == CHUNK_IEND || chunk_name == CHUNK_IHDR {
                self.handle_chunk_opt(info.as_deref_mut(), length)?;
            } else if info.is_none() {
                self.crc_finish(length)?;
            } else {
                let keep = self.chunk_unknown_handling(chunk_name);
                if keep != 0 {
                    if chunk_name == CHUNK_IDAT
                        && ((length > 0 && self.flags & PNG_FLAG_ZSTREAM_ENDED == 0)
                            || self.mode & PNG_HAVE_CHUNK_AFTER_IDAT != 0)
                    {
                        self.benign_error(".Too many IDATs found")?;
                    }
                    if let Some(i) = info.as_deref_mut() {
                        self.handle_unknown(i, length, keep)?;
                    }
                    if chunk_name == CHUNK_PLTE {
                        self.mode |= PNG_HAVE_PLTE;
                    }
                } else if chunk_name == CHUNK_IDAT {
                    // Zero length IDATs are legal after the last IDAT has been read, but not after other chunks
                    // have been read. 1.6 does not always read all the deflate data; specifically it cannot be
                    // relied upon to read the Adler32 at the end. If it doesn't ignore IDAT chunks which are
                    // longer than zero as well:
                    if (length > 0 && self.flags & PNG_FLAG_ZSTREAM_ENDED == 0)
                        || self.mode & PNG_HAVE_CHUNK_AFTER_IDAT != 0
                    {
                        self.benign_error("..Too many IDATs found")?;
                    }
                    self.crc_finish(length)?;
                } else {
                    self.handle_chunk_opt(info.as_deref_mut(), length)?;
                }
            }
            if self.mode & PNG_HAVE_IEND != 0 {
                break;
            }
        }
        Ok(())
    }

    /// `png_read_destroy`: free the memory the read side owns (the rest is freed by `Drop`).
    // C: pngread.c:png_read_destroy
    pub fn read_destroy(&mut self) {
        // png_destroy_gamma_table
        self.gamma_table = None;
        self.gamma_16_table = None;
        self.gamma_from_1 = None;
        self.gamma_to_1 = None;
        self.gamma_16_from_1 = None;
        self.gamma_16_to_1 = None;

        self.big_row_buf = Vec::new();
        self.big_prev_row = Vec::new();
        self.read_buffer = None;
        self.palette_lookup = Vec::new();
        self.quantize_index = Vec::new();
        self.palette = Vec::new();
        self.trans_alpha = Vec::new();
        // inflateEnd(&png_ptr->zstream)
        self.zstream.inf = None;
        self.zstream.input = Vec::new();
        self.zstream.in_pos = 0;
        self.unknown_chunk.data = Vec::new();
        self.chunk_list = Vec::new();
        self.riffled_palette = Vec::new();
        // NOTE: the memory and error callbacks stay set; they are required to finish destroying the png_struct.
    }

    /// `png_destroy_read_struct`: consumes everything (Rust `Drop` frees the memory).
    // C: pngread.c:png_destroy_read_struct
    pub fn destroy_read_struct(
        png: Box<Png>,
        info: Option<Box<Info>>,
        end_info: Option<Box<Info>>,
    ) {
        let mut png = png;
        // png_destroy_info_struct(end_info) then (info): dropped here.
        drop(end_info);
        drop(info);
        png.read_destroy();
        png.destroy_png_struct();
    }

    /// `png_set_read_status_fn`
    // C: pngread.c:png_set_read_status_fn
    pub fn set_read_status_fn(&mut self, read_row_fn: Option<StatusFn>) {
        self.read_row_fn = read_row_fn;
    }

    /// `png_read_png(png_ptr, info_ptr, transforms, params)` (`params` is unused by C): the whole file in one
    /// call. `transforms` is a combination of `PNG_TRANSFORM_*` bits; the rows are left in `info`
    /// ([`Png::get_rows`]).
    // C: pngread.c:png_read_png
    pub fn read_png(&mut self, info: &mut Info, transforms: i32) -> Result<()> {
        // png_read_info() gives us all of the information from the PNG file before the first IDAT.
        self.read_info(info)?;
        if (info.height as u64) > (u32::MAX as u64) / (std::mem::size_of::<usize>() as u64) {
            return Err(self.error("Image is too high to process with png_read_png()"));
        }

        // -------------- image transformations start here -------------------

        // Tell libpng to strip 16-bit/color files down to 8 bits per color.
        if transforms & PNG_TRANSFORM_SCALE_16 != 0 {
            self.set_scale_16()?;
        }

        // If both SCALE and STRIP are required pngrtran will effectively cancel the latter by doing SCALE first.
        if transforms & PNG_TRANSFORM_STRIP_16 != 0 {
            self.set_strip_16()?;
        }

        // Strip alpha bytes from the input data without combining with the background (not recommended).
        if transforms & PNG_TRANSFORM_STRIP_ALPHA != 0 {
            self.set_strip_alpha()?;
        }

        // Extract multiple pixels with bit depths of 1, 2, or 4 from a single byte into separate bytes.
        if transforms & PNG_TRANSFORM_PACKING != 0 {
            self.set_packing();
        }

        // Change the order of packed pixels to least significant bit first.
        if transforms & PNG_TRANSFORM_PACKSWAP != 0 {
            self.set_packswap();
        }

        // Expand paletted colors into true RGB triplets, grayscale to 8 bits, tRNS to alpha.
        if transforms & PNG_TRANSFORM_EXPAND != 0 {
            self.set_expand()?;
        }

        // We don't handle background color or gamma transformation or quantizing.

        // Invert monochrome files to have 0 as white and 1 as black
        if transforms & PNG_TRANSFORM_INVERT_MONO != 0 {
            self.set_invert_mono();
        }

        // Shift the pixel values from [0,255] or [0,65535] to the original range.
        if transforms & PNG_TRANSFORM_SHIFT != 0 && info.valid & PNG_INFO_sBIT != 0 {
            let sig_bit = info.sig_bit;
            self.set_shift(Some(&sig_bit))?;
        }

        // Flip the RGB pixels to BGR (or RGBA to BGRA)
        if transforms & PNG_TRANSFORM_BGR != 0 {
            self.set_bgr();
        }

        // Swap the RGBA or GA data to ARGB or AG (or BGRA to ABGR)
        if transforms & PNG_TRANSFORM_SWAP_ALPHA != 0 {
            self.set_swap_alpha();
        }

        // Swap bytes of 16-bit files to least significant byte first
        if transforms & PNG_TRANSFORM_SWAP_ENDIAN != 0 {
            self.set_swap();
        }

        // Added at libpng-1.2.41: invert the alpha channel from opacity to transparency
        if transforms & PNG_TRANSFORM_INVERT_ALPHA != 0 {
            self.set_invert_alpha();
        }

        // Added at libpng-1.2.41: expand grayscale image to RGB
        if transforms & PNG_TRANSFORM_GRAY_TO_RGB != 0 {
            self.set_gray_to_rgb()?;
        }

        // Added at libpng-1.5.4
        if transforms & PNG_TRANSFORM_EXPAND_16 != 0 {
            self.set_expand_16()?;
        }

        // We don't handle adding filler bytes.

        // png_read_image is used and relied on for interlace handling, but png_read_update_info is called too, so
        // interlace handling must be turned on now.
        let _ = self.set_interlace_handling();

        // Optional call to gamma correct and add the background to the palette and update info structure.
        self.read_update_info(info)?;

        // -------------- image transformations end here -------------------

        self.free_data(info, PNG_FREE_ROWS, 0);
        if info.row_pointers.is_none() {
            let height = info.height as usize;
            // png_malloc(height * sizeof(png_bytep)): "Out of memory" when it fails
            if height.saturating_mul(std::mem::size_of::<usize>()) > self.alloc_limit {
                return Err(self.error("Out of memory"));
            }
            let mut rows: Vec<Vec<u8>> = Vec::new();
            if rows.try_reserve_exact(height).is_err() {
                return Err(self.error("Out of memory"));
            }
            info.free_me |= PNG_FREE_ROWS;
            let rowbytes = info.rowbytes;
            for _ in 0..height {
                let mut r: Vec<u8> = Vec::new();
                if rowbytes > self.alloc_limit
                    || rowbytes == 0
                    || r.try_reserve_exact(rowbytes).is_err()
                {
                    info.row_pointers = Some(rows);
                    return Err(self.error("Out of memory"));
                }
                r.resize(rowbytes, 0);
                rows.push(r);
            }
            info.row_pointers = Some(rows);
        }

        // png_read_image(png_ptr, info_ptr->row_pointers)
        let mut rows = info.row_pointers.take().unwrap_or_default();
        let r = {
            let mut slices: Vec<&mut [u8]> = rows.iter_mut().map(|v| v.as_mut_slice()).collect();
            self.read_image(&mut slices)
        };
        info.row_pointers = Some(rows);
        r?;
        info.valid |= PNG_INFO_IDAT;

        // Read rest of file, and get additional chunks in info_ptr - REQUIRED
        self.read_end(Some(info))?;
        Ok(())
    }
}
