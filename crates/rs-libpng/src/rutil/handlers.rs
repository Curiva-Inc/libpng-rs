//! pngrutil.c: the `png_handle_*` handlers of the fixed-layout chunks (IHDR, PLTE, IEND, gAMA, sBIT, cHRM, sRGB,
//! tRNS, bKGD, cICP, cLLI, mDCV, eXIf, hIST, pHYs, oFFs, pCAL, sCAL, tIME). The text/iCCP/sPLT/unknown handlers
//! are in `text.rs`.
// C: pngrutil.c

use super::*;
use crate::png::fp::check_fp_number;

impl Png {
    /// `png_handle_IHDR`: read and check the IHDR chunk.
    // C: pngrutil.c:png_handle_IHDR
    pub(super) fn handle_ihdr(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        // Length and position are checked by the caller.
        self.mode |= PNG_HAVE_IHDR;
        let mut buf = [0u8; 13];
        self.crc_read(&mut buf)?;
        self.crc_finish(0)?;
        let width = self.get_uint_31(&buf)?;
        let height = self.get_uint_31(&buf[4..])?;
        let bit_depth = i32::from(buf[8]);
        let color_type = i32::from(buf[9]);
        let compression_type = i32::from(buf[10]);
        let filter_type = i32::from(buf[11]);
        let interlace_type = i32::from(buf[12]);

        // Set internal variables
        self.width = width;
        self.height = height;
        self.bit_depth = bit_depth as u8;
        self.interlaced = interlace_type as u8;
        self.color_type = color_type as u8;
        self.filter_type = filter_type as u8; // PNG_MNG_FEATURES_SUPPORTED
        self.compression_type = compression_type as u8;

        // Find number of channels
        self.channels = match self.color_type {
            PNG_COLOR_TYPE_RGB => 3,
            PNG_COLOR_TYPE_GRAY_ALPHA => 2,
            PNG_COLOR_TYPE_RGB_ALPHA => 4,
            // invalid, png_set_IHDR calls png_error
            _ => 1,
        };

        // Set up other useful info
        self.pixel_depth = (u32::from(self.bit_depth) * u32::from(self.channels)) as u8;
        self.rowbytes = png_rowbytes(usize::from(self.pixel_depth), self.width as usize);

        // Rely on png_set_IHDR to completely validate the data and call png_error if it's wrong.
        self.set_IHDR(
            info,
            width,
            height,
            bit_depth,
            color_type,
            interlace_type,
            compression_type,
            filter_type,
        )?;
        Ok(HandleResult::Ok)
    }

    /// `png_handle_PLTE`: read and check the palette.
    // C: pngrutil.c:png_handle_PLTE
    pub(super) fn handle_plte(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let errmsg: &str;
        if self.mode & PNG_HAVE_PLTE != 0 {
            errmsg = "duplicate";
        } else if self.mode & PNG_HAVE_IDAT != 0 {
            errmsg = "out of place";
        } else if self.color_type & PNG_COLOR_MASK_COLOR == 0 {
            errmsg = "ignored in grayscale PNG";
        } else if length > 3 * PNG_MAX_PALETTE_LENGTH || length % 3 != 0 {
            errmsg = "invalid";
        } else if self.color_type != PNG_COLOR_TYPE_PALETTE
            && (self.file_has_chunk(PNG_INDEX_TRNS) || self.file_has_chunk(PNG_INDEX_BKGD))
        {
            // This drops PLTE in favour of tRNS or bKGD because both of those chunks can have an effect on the
            // rendering of the image whereas PLTE only matters in the case of an 8-bit display.
            errmsg = "out of place";
        } else {
            // If the palette has 256 or fewer entries but is too large for the bit depth we don't issue an error
            // to preserve the behavior of previous libpng versions. We silently truncate the unused extra palette
            // entries here.
            let max_palette_length: u32 = if self.color_type == PNG_COLOR_TYPE_PALETTE {
                1u32.wrapping_shl(u32::from(self.bit_depth))
            } else {
                PNG_MAX_PALETTE_LENGTH
            };
            let num: u32 = if length > 3 * max_palette_length {
                max_palette_length
            } else {
                length / 3
            };
            let mut buf = [0u8; 3 * PNG_MAX_PALETTE_LENGTH as usize];
            let mut palette = [Color::default(); PNG_MAX_PALETTE_LENGTH as usize];

            // Read the chunk into the buffer then read to the end of the chunk.
            self.crc_read(&mut buf[..(num * 3) as usize])?;
            self.crc_finish_critical(
                length - 3 * num,
                // Handle as ancillary if PLTE is optional:
                self.color_type != PNG_COLOR_TYPE_PALETTE,
            )?;
            for i in 0..num as usize {
                palette[i].red = buf[3 * i];
                palette[i].green = buf[3 * i + 1];
                palette[i].blue = buf[3 * i + 2];
            }
            // A valid PLTE chunk has been read
            self.mode |= PNG_HAVE_PLTE;
            self.set_PLTE(info, &palette[..num as usize], num as i32)?;
            return Ok(HandleResult::Ok);
        }

        // Here on error: errmsg is set.
        if self.color_type == PNG_COLOR_TYPE_PALETTE {
            self.crc_finish(length)?;
            return Err(self.chunk_error(errmsg));
        }
        // not critical to this image
        self.crc_finish_critical(length, true)?;
        self.chunk_benign_error(errmsg)?;
        Ok(HandleResult::Error)
    }

    /// `png_handle_IEND`
    // C: pngrutil.c:png_handle_IEND
    pub(super) fn handle_iend(&mut self, _info: &mut Info, length: u32) -> Result<HandleResult> {
        self.mode |= PNG_AFTER_IDAT | PNG_HAVE_IEND;
        if length != 0 {
            self.chunk_benign_error("invalid")?;
        }
        self.crc_finish_critical(length, true)?;
        Ok(HandleResult::Ok)
    }

    /// `png_handle_gAMA`
    // C: pngrutil.c:png_handle_gAMA
    pub(super) fn handle_gama(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 4];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let ugamma = get_uint_32(&buf);
        if ugamma > PNG_UINT_31_MAX {
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        self.set_gAMA_fixed(info, ugamma as i32);
        // PNGv3: chunk precedence for gamma is cICP, [iCCP], sRGB, gAMA.  gAMA is at the end of the chain so simply
        // check for an unset value. (PNG_READ_GAMMA_SUPPORTED)
        if self.chunk_gamma == 0 {
            self.chunk_gamma = ugamma as i32;
        }
        Ok(HandleResult::Ok)
    }

    /// `png_handle_sBIT`
    // C: pngrutil.c:png_handle_sBIT
    pub(super) fn handle_sbit(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let (truelen, sample_depth): (u32, u8) = if self.color_type == PNG_COLOR_TYPE_PALETTE {
            (3, 8)
        } else {
            (u32::from(self.channels), self.bit_depth)
        };
        if length != truelen {
            self.crc_finish(length)?;
            self.chunk_benign_error("bad length")?;
            return Ok(HandleResult::Error);
        }
        let mut buf = [sample_depth; 4];
        self.crc_read(&mut buf[..truelen as usize])?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        for i in 0..truelen as usize {
            if buf[i] == 0 || buf[i] > sample_depth {
                self.chunk_benign_error("invalid")?;
                return Ok(HandleResult::Error);
            }
        }
        if self.color_type & PNG_COLOR_MASK_COLOR != 0 {
            self.sig_bit.red = buf[0];
            self.sig_bit.green = buf[1];
            self.sig_bit.blue = buf[2];
            self.sig_bit.alpha = buf[3];
        } else {
            // grayscale
            self.sig_bit.gray = buf[0];
            self.sig_bit.red = buf[0];
            self.sig_bit.green = buf[0];
            self.sig_bit.blue = buf[0];
            self.sig_bit.alpha = buf[1];
        }
        let sig_bit = self.sig_bit;
        self.set_sBIT(info, &sig_bit);
        Ok(HandleResult::Ok)
    }

    /// `png_handle_cHRM`
    // C: pngrutil.c:png_handle_cHRM
    pub(super) fn handle_chrm(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 32];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let mut error = false;
        let xy = Xy {
            whitex: get_int_32_checked(&buf[0..], &mut error),
            whitey: get_int_32_checked(&buf[4..], &mut error),
            redx: get_int_32_checked(&buf[8..], &mut error),
            redy: get_int_32_checked(&buf[12..], &mut error),
            greenx: get_int_32_checked(&buf[16..], &mut error),
            greeny: get_int_32_checked(&buf[20..], &mut error),
            bluex: get_int_32_checked(&buf[24..], &mut error),
            bluey: get_int_32_checked(&buf[28..], &mut error),
        };
        if error {
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        // png_set_cHRM may complain about some of the values but this doesn't matter because it was a cHRM and it
        // did have vaguely (if, perhaps, ridiculous) values.
        self.set_cHRM_fixed(
            info, xy.whitex, xy.whitey, xy.redx, xy.redy, xy.greenx, xy.greeny, xy.bluex, xy.bluey,
        );
        // We only use 'chromaticities' for RGB to gray (PNG_READ_RGB_TO_GRAY_SUPPORTED)
        if !self.file_has_chunk(PNG_INDEX_MDCV) {
            self.chromaticities = xy;
        }
        Ok(HandleResult::Ok)
    }

    /// `png_handle_sRGB`
    // C: pngrutil.c:png_handle_sRGB
    pub(super) fn handle_srgb(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut intent = [0u8; 1];
        self.crc_read(&mut intent)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        // This checks the range of the "rendering intent" because it is specified in the PNG spec itself.
        if intent[0] > 3 {
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        self.set_sRGB(info, i32::from(intent[0]));
        // PNGv3: chunk precedence for gamma is cICP, [iCCP], sRGB, gAMA. (PNG_READ_GAMMA_SUPPORTED)
        if !self.file_has_chunk(PNG_INDEX_CICP) || self.chunk_gamma == 0 {
            self.chunk_gamma = PNG_GAMMA_sRGB_INVERSE;
        }
        Ok(HandleResult::Ok)
    }

    /// `png_handle_tRNS`
    // C: pngrutil.c:png_handle_tRNS
    pub(super) fn handle_trns(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let mut readbuf = [0u8; PNG_MAX_PALETTE_LENGTH as usize];
        if self.color_type == PNG_COLOR_TYPE_GRAY {
            let mut buf = [0u8; 2];
            if length != 2 {
                self.crc_finish(length)?;
                self.chunk_benign_error("invalid")?;
                return Ok(HandleResult::Error);
            }
            self.crc_read(&mut buf)?;
            self.num_trans = 1;
            self.trans_color.gray = get_uint_16(&buf);
        } else if self.color_type == PNG_COLOR_TYPE_RGB {
            let mut buf = [0u8; 6];
            if length != 6 {
                self.crc_finish(length)?;
                self.chunk_benign_error("invalid")?;
                return Ok(HandleResult::Error);
            }
            self.crc_read(&mut buf)?;
            self.num_trans = 1;
            self.trans_color.red = get_uint_16(&buf);
            self.trans_color.green = get_uint_16(&buf[2..]);
            self.trans_color.blue = get_uint_16(&buf[4..]);
        } else if self.color_type == PNG_COLOR_TYPE_PALETTE {
            if self.mode & PNG_HAVE_PLTE == 0 {
                self.crc_finish(length)?;
                self.chunk_benign_error("out of place")?;
                return Ok(HandleResult::Error);
            }
            if length > u32::from(self.num_palette)
                || length > PNG_MAX_PALETTE_LENGTH
                || length == 0
            {
                self.crc_finish(length)?;
                self.chunk_benign_error("invalid")?;
                return Ok(HandleResult::Error);
            }
            self.crc_read(&mut readbuf[..length as usize])?;
            self.num_trans = length as u16;
        } else {
            self.crc_finish(length)?;
            self.chunk_benign_error("invalid with alpha channel")?;
            return Ok(HandleResult::Error);
        }
        if self.crc_finish(0)? {
            self.num_trans = 0;
            return Ok(HandleResult::Error);
        }
        let trans_color = self.trans_color;
        let num_trans = i32::from(self.num_trans);
        self.set_tRNS(info, Some(&readbuf[..]), num_trans, Some(&trans_color))?;
        Ok(HandleResult::Ok)
    }

    /// `png_handle_bKGD`
    // C: pngrutil.c:png_handle_bKGD
    pub(super) fn handle_bkgd(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let truelen: u32;
        if self.color_type == PNG_COLOR_TYPE_PALETTE {
            if self.mode & PNG_HAVE_PLTE == 0 {
                self.crc_finish(length)?;
                self.chunk_benign_error("out of place")?;
                return Ok(HandleResult::Error);
            }
            truelen = 1;
        } else if self.color_type & PNG_COLOR_MASK_COLOR != 0 {
            truelen = 6;
        } else {
            truelen = 2;
        }
        if length != truelen {
            self.crc_finish(length)?;
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        let mut buf = [0u8; 6];
        self.crc_read(&mut buf[..truelen as usize])?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        // We convert the index value into RGB components so that we can allow arbitrary RGB values for background
        // when we have transparency, and so it is easy to determine the RGB values of the background color from
        // the info_ptr struct.
        let mut background = Color16::default();
        if self.color_type == PNG_COLOR_TYPE_PALETTE {
            background.index = buf[0];
            if info.num_palette != 0 {
                if u16::from(buf[0]) >= info.num_palette {
                    self.chunk_benign_error("invalid index")?;
                    return Ok(HandleResult::Error);
                }
                let p = self
                    .palette
                    .get(usize::from(buf[0]))
                    .copied()
                    .unwrap_or_default();
                background.red = u16::from(p.red);
                background.green = u16::from(p.green);
                background.blue = u16::from(p.blue);
            } else {
                background.red = 0;
                background.green = 0;
                background.blue = 0;
            }
            background.gray = 0;
        } else if self.color_type & PNG_COLOR_MASK_COLOR == 0 {
            // GRAY
            if self.bit_depth <= 8 && (buf[0] != 0 || u32::from(buf[1]) >= (1u32 << self.bit_depth))
            {
                self.chunk_benign_error("invalid gray level")?;
                return Ok(HandleResult::Error);
            }
            background.index = 0;
            let g = get_uint_16(&buf);
            background.red = g;
            background.green = g;
            background.blue = g;
            background.gray = g;
        } else {
            if self.bit_depth <= 8 && (buf[0] != 0 || buf[2] != 0 || buf[4] != 0) {
                self.chunk_benign_error("invalid color")?;
                return Ok(HandleResult::Error);
            }
            background.index = 0;
            background.red = get_uint_16(&buf);
            background.green = get_uint_16(&buf[2..]);
            background.blue = get_uint_16(&buf[4..]);
            background.gray = 0;
        }
        self.set_bKGD(info, &background);
        Ok(HandleResult::Ok)
    }

    /// `png_handle_cICP`
    // C: pngrutil.c:png_handle_cICP
    pub(super) fn handle_cicp(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 4];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        self.set_cICP(info, buf[0], buf[1], buf[2], buf[3]);
        // We only use 'chromaticities' for RGB to gray: `png_ptr->chromaticities = chromaticities` is a TODO in the
        // C, as is setting chunk_gamma.
        Ok(HandleResult::Ok)
    }

    /// `png_handle_cLLI`
    // C: pngrutil.c:png_handle_cLLI
    pub(super) fn handle_clli(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 8];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        // The error checking happens here, this puts it in just one place:
        self.set_cLLI_fixed(info, get_uint_32(&buf), get_uint_32(&buf[4..]))?;
        Ok(HandleResult::Ok)
    }

    /// `png_handle_mDCV`
    // C: pngrutil.c:png_handle_mDCV
    pub(super) fn handle_mdcv(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 24];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        // The odd /50000 scaling factor makes it more difficult but the (x.y) values are only two bytes so a <<1
        // is safe.
        let chromaticities = Xy {
            redx: i32::from(get_uint_16(&buf[0..])) << 1,
            redy: i32::from(get_uint_16(&buf[2..])) << 1,
            greenx: i32::from(get_uint_16(&buf[4..])) << 1,
            greeny: i32::from(get_uint_16(&buf[6..])) << 1,
            bluex: i32::from(get_uint_16(&buf[8..])) << 1,
            bluey: i32::from(get_uint_16(&buf[10..])) << 1,
            whitex: i32::from(get_uint_16(&buf[12..])) << 1,
            whitey: i32::from(get_uint_16(&buf[14..])) << 1,
        };
        self.set_mDCV_fixed(
            info,
            chromaticities.whitex,
            chromaticities.whitey,
            chromaticities.redx,
            chromaticities.redy,
            chromaticities.greenx,
            chromaticities.greeny,
            chromaticities.bluex,
            chromaticities.bluey,
            get_uint_32(&buf[16..]), // peak luminance
            get_uint_32(&buf[20..]), // minimum perceivable luminance
        )?;
        // We only use 'chromaticities' for RGB to gray (PNG_READ_RGB_TO_GRAY_SUPPORTED)
        self.chromaticities = chromaticities;
        Ok(HandleResult::Ok)
    }

    /// `png_handle_eXIf`
    // C: pngrutil.c:png_handle_eXIf
    pub(super) fn handle_exif(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        if !self.read_buffer(length as usize) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let buffer = self.read_buffer.take().unwrap_or_default();
        let r = self.handle_exif_body(info, length, &buffer);
        self.read_buffer = Some(buffer);
        r
    }

    fn handle_exif_body(
        &mut self,
        info: &mut Info,
        length: u32,
        buffer: &[u8],
    ) -> Result<HandleResult> {
        // PNGv3: the code used to check the byte order mark at the start for MM or II, however PNGv3 states that
        // the first 4 bytes should be checked. The caller ensures that there are four bytes available.
        let header = get_uint_32(buffer);
        // These numbers are copied from the PNGv3 spec:
        if header != 0x4949_2A00 && header != 0x4D4D_002A {
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        self.set_eXIf_1(info, &buffer[..length as usize]);
        Ok(HandleResult::Ok)
    }

    /// `png_handle_hIST`
    // C: pngrutil.c:png_handle_hIST
    pub(super) fn handle_hist(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let mut readbuf = [0u16; PNG_MAX_PALETTE_LENGTH as usize];
        // This cast is safe because the chunk definition limits the length to a maximum of 1024 bytes.
        let num: u32 = length / 2;
        if length != num * 2 || num != u32::from(self.num_palette) || num > PNG_MAX_PALETTE_LENGTH {
            self.crc_finish(length)?;
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        for i in 0..num as usize {
            let mut buf = [0u8; 2];
            self.crc_read(&mut buf)?;
            readbuf[i] = get_uint_16(&buf);
        }
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        self.set_hIST(info, &readbuf);
        Ok(HandleResult::Ok)
    }

    /// `png_handle_pHYs`
    // C: pngrutil.c:png_handle_pHYs
    pub(super) fn handle_phys(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 9];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let res_x = get_uint_32(&buf);
        let res_y = get_uint_32(&buf[4..]);
        let unit_type = i32::from(buf[8]);
        self.set_pHYs(info, res_x, res_y, unit_type);
        Ok(HandleResult::Ok)
    }

    /// `png_handle_oFFs`
    // C: pngrutil.c:png_handle_oFFs
    pub(super) fn handle_offs(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        let mut buf = [0u8; 9];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let offset_x = get_int_32(&buf);
        let offset_y = get_int_32(&buf[4..]);
        let unit_type = i32::from(buf[8]);
        self.set_oFFs(info, offset_x, offset_y, unit_type);
        Ok(HandleResult::Ok)
    }

    /// `png_handle_pCAL`: read the pCAL chunk (described in the PNG Extensions document).
    // C: pngrutil.c:png_handle_pCAL
    pub(super) fn handle_pcal(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        if !self.read_buffer(length as usize + 1) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let mut buffer = self.read_buffer.take().unwrap_or_default();
        buffer[length as usize] = 0; // Null terminate the last string
        let r = self.handle_pcal_body(info, &buffer, length as usize);
        self.read_buffer = Some(buffer);
        r
    }

    fn handle_pcal_body(
        &mut self,
        info: &mut Info,
        buffer: &[u8],
        length: usize,
    ) -> Result<HandleResult> {
        // Find the end of the purpose string.
        let mut buf = 0usize;
        while buffer[buf] != 0 {
            buf += 1;
        }
        let endptr = length;
        // We need to have at least 12 bytes after the purpose string in order to get the parameter information.
        if endptr as isize - buf as isize <= 12 {
            self.chunk_benign_error("invalid")?;
            return Ok(HandleResult::Error);
        }
        let x0 = get_int_32(&buffer[buf + 1..]);
        let x1 = get_int_32(&buffer[buf + 5..]);
        let ty = buffer[buf + 9];
        let nparams = buffer[buf + 10];
        let units = buf + 11;

        // Check that we have the right number of parameters for known equation types.
        if (u32::from(ty) == PNG_EQUATION_LINEAR && nparams != 2)
            || (u32::from(ty) == PNG_EQUATION_BASE_E && nparams != 3)
            || (u32::from(ty) == PNG_EQUATION_ARBITRARY && nparams != 3)
            || (u32::from(ty) == PNG_EQUATION_HYPERBOLIC && nparams != 4)
        {
            self.chunk_benign_error("invalid parameter count")?;
            return Ok(HandleResult::Error);
        } else if u32::from(ty) >= PNG_EQUATION_LAST {
            self.chunk_benign_error("unrecognized equation type")?;
        }

        // Move past the units string.
        buf = units;
        while buffer[buf] != 0 {
            buf += 1;
        }

        // png_malloc_warn(png_ptr, nparams * sizeof(png_charp)) can fail only when the allocator is limited.
        if self.malloc_warn_zeroed(usize::from(nparams) * 8).is_none() {
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }

        // Get pointers to the start of each parameter string.
        let mut params: Vec<&[u8]> = Vec::with_capacity(usize::from(nparams));
        for _ in 0..nparams {
            buf += 1; // Skip the null string terminator from previous parameter.
            let start = buf;
            while buf <= endptr && buffer[buf] != 0 {
                buf += 1;
            }
            // Make sure we haven't run out of data yet
            if buf > endptr {
                self.chunk_benign_error("invalid data")?;
                return Ok(HandleResult::Error);
            }
            params.push(&buffer[start..buf]);
        }

        self.set_pCAL(
            info,
            cstr(buffer),
            x0,
            x1,
            i32::from(ty),
            i32::from(nparams),
            cstr(&buffer[units..]),
            &params,
        )?;
        Ok(HandleResult::Ok)
    }

    /// `png_handle_sCAL`: read the sCAL chunk.
    // C: pngrutil.c:png_handle_sCAL
    pub(super) fn handle_scal(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        if !self.read_buffer(length as usize + 1) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        let mut buffer = self.read_buffer.take().unwrap_or_default();
        buffer[length as usize] = 0; // Null terminate the last string
        let r = match self.crc_finish(0) {
            Ok(true) => Ok(HandleResult::Error),
            Ok(false) => self.handle_scal_body(info, &buffer, length as usize),
            Err(e) => Err(e),
        };
        self.read_buffer = Some(buffer);
        r
    }

    fn handle_scal_body(
        &mut self,
        info: &mut Info,
        buffer: &[u8],
        length: usize,
    ) -> Result<HandleResult> {
        // Validate the unit.
        if buffer[0] != 1 && buffer[0] != 2 {
            self.chunk_benign_error("invalid unit")?;
            return Ok(HandleResult::Error);
        }
        // Validate the ASCII numbers, need two ASCII numbers separated by a '\0' and they need to fit exactly in
        // the chunk data.
        let mut i: usize = 1;
        let mut state: i32 = 0;
        let mut bad_width = !check_fp_number(buffer, length, &mut state, &mut i) || i >= length;
        if !bad_width {
            let c = buffer[i];
            i += 1;
            bad_width = c != 0;
        }
        if bad_width {
            self.chunk_benign_error("bad width format")?;
        } else if !fp_is_positive(state) {
            self.chunk_benign_error("non-positive width")?;
        } else {
            let heighti = i;
            state = 0;
            if !check_fp_number(buffer, length, &mut state, &mut i) || i != length {
                self.chunk_benign_error("bad height format")?;
            } else if !fp_is_positive(state) {
                self.chunk_benign_error("non-positive height")?;
            } else {
                // This is the (only) success case.
                self.set_sCAL_s(
                    info,
                    i32::from(buffer[0]),
                    cstr(&buffer[1..]),
                    cstr(&buffer[heighti..]),
                )?;
                return Ok(HandleResult::Ok);
            }
        }
        Ok(HandleResult::Error)
    }

    /// `png_handle_tIME`
    // C: pngrutil.c:png_handle_tIME
    pub(super) fn handle_time(&mut self, info: &mut Info, _length: u32) -> Result<HandleResult> {
        // TODO in the C: what is this doing here? It should happen in pngread.c and pngpread.c.
        if self.mode & PNG_HAVE_IDAT != 0 {
            self.mode |= PNG_AFTER_IDAT;
        }
        let mut buf = [0u8; 7];
        self.crc_read(&mut buf)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        let mod_time = Time {
            second: buf[6],
            minute: buf[5],
            hour: buf[4],
            day: buf[3],
            month: buf[2],
            year: get_uint_16(&buf),
        };
        self.set_tIME(info, &mod_time);
        Ok(HandleResult::Ok)
    }
}

/// `png_get_int_32_checked`: like `png_get_int_32` but `*error` is set for 0x80000000.
// C: pngrutil.c:png_get_int_32_checked
fn get_int_32_checked(buf: &[u8], error: &mut bool) -> i32 {
    let mut uval = get_uint_32(buf);
    if uval & 0x8000_0000 == 0 {
        return uval as i32;
    }
    uval = (uval ^ 0xffff_ffff).wrapping_add(1);
    if uval & 0x8000_0000 == 0 {
        return (uval as i32).wrapping_neg();
    }
    // This version of png_get_int_32 has a way of returning the error to the caller, so:
    *error = true;
    0
}
