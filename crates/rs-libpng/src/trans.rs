//! pngtrans.c: transforms shared by read and write (swap, invert, bgr, packing, shift, interlace, filler, user transform info).
//! Owner: worker "rtran".
use crate::consts::*;
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct TransState {}

impl Png {
    /// Turn on BGR-to-RGB mapping.
    // C: pngtrans.c:png_set_bgr
    pub fn set_bgr(&mut self) {
        self.transformations |= PNG_BGR;
    }

    /// Turn on 16-bit byte swapping.
    // C: pngtrans.c:png_set_swap
    pub fn set_swap(&mut self) {
        if self.bit_depth == 16 {
            self.transformations |= PNG_SWAP_BYTES;
        }
    }

    /// Turn on pixel packing.
    // C: pngtrans.c:png_set_packing
    pub fn set_packing(&mut self) {
        if self.bit_depth < 8 {
            self.transformations |= PNG_PACK;
            // PNG_WRITE_SUPPORTED
            self.usr_bit_depth = 8;
        }
    }

    /// Turn on packed pixel swapping.
    // C: pngtrans.c:png_set_packswap
    pub fn set_packswap(&mut self) {
        if self.bit_depth < 8 {
            self.transformations |= PNG_PACKSWAP;
        }
    }

    // C: pngtrans.c:png_set_shift
    pub fn set_shift(&mut self, true_bits: Option<&Color8>) -> Result<()> {
        let true_bits = match true_bits {
            Some(t) => t,
            None => return Ok(()),
        };

        // Check the shift values before passing them on to png_do_shift.
        {
            let bit_depth = self.bit_depth;
            let mut invalid = false;

            if (self.color_type & PNG_COLOR_MASK_COLOR) != 0 {
                if true_bits.red == 0
                    || true_bits.red > bit_depth
                    || true_bits.green == 0
                    || true_bits.green > bit_depth
                    || true_bits.blue == 0
                    || true_bits.blue > bit_depth
                {
                    invalid = true;
                }
            } else if true_bits.gray == 0 || true_bits.gray > bit_depth {
                invalid = true;
            }

            if (self.color_type & PNG_COLOR_MASK_ALPHA) != 0
                && (true_bits.alpha == 0 || true_bits.alpha > bit_depth)
            {
                invalid = true;
            }

            if invalid {
                self.app_error("png_set_shift: invalid shift values")?;
                return Ok(());
            }
        }

        self.transformations |= PNG_SHIFT;
        self.shift = *true_bits;
        Ok(())
    }

    /// `png_set_interlace_handling`: let the library deal with Adam7 interlacing and return the number of
    /// passes (7 for an interlaced image, otherwise 1). When rows are read or written one at a time, every row
    /// must then be passed once per pass.
    // C: pngtrans.c:png_set_interlace_handling
    pub fn set_interlace_handling(&mut self) -> i32 {
        if self.interlaced != 0 {
            self.transformations |= PNG_INTERLACE;
            return 7;
        }
        1
    }

    /// Add a filler byte on read, or remove a filler or alpha byte on write.
    // C: pngtrans.c:png_set_filler
    pub fn set_filler(&mut self, filler: u32, filler_loc: i32) -> Result<()> {
        if (self.mode & PNG_IS_READ_STRUCT) != 0 {
            // PNG_READ_FILLER_SUPPORTED
            self.filler = filler as u16;
        } else {
            // write: PNG_WRITE_FILLER_SUPPORTED
            match self.color_type {
                PNG_COLOR_TYPE_RGB => {
                    self.usr_channels = 4;
                }
                PNG_COLOR_TYPE_GRAY => {
                    if self.bit_depth >= 8 {
                        self.usr_channels = 2;
                    } else {
                        self.app_error("png_set_filler is invalid for low bit depth gray output")?;
                        return Ok(());
                    }
                }
                _ => {
                    self.app_error("png_set_filler: inappropriate color type")?;
                    return Ok(());
                }
            }
        }

        // Here on success - libpng supports the operation, set the transformation and the flag to say where the
        // filler channel is.
        self.transformations |= PNG_FILLER;

        if filler_loc == PNG_FILLER_AFTER {
            self.flags |= PNG_FLAG_FILLER_AFTER;
        } else {
            self.flags &= !PNG_FLAG_FILLER_AFTER;
        }
        Ok(())
    }

    // C: pngtrans.c:png_set_add_alpha
    pub fn set_add_alpha(&mut self, filler: u32, filler_loc: i32) -> Result<()> {
        self.set_filler(filler, filler_loc)?;
        // The above may fail to do anything.
        if (self.transformations & PNG_FILLER) != 0 {
            self.transformations |= PNG_ADD_ALPHA;
        }
        Ok(())
    }

    // C: pngtrans.c:png_set_swap_alpha
    pub fn set_swap_alpha(&mut self) {
        self.transformations |= PNG_SWAP_ALPHA;
    }

    // C: pngtrans.c:png_set_invert_alpha
    pub fn set_invert_alpha(&mut self) {
        self.transformations |= PNG_INVERT_ALPHA;
    }

    // C: pngtrans.c:png_set_invert_mono
    pub fn set_invert_mono(&mut self) {
        self.transformations |= PNG_INVERT_MONO;
    }

    /// Added at libpng-1.5.10. Examines `self.big_row_buf[ROW_OFF..]` (the row with its filter byte), like the C
    /// examines `png_ptr->row_buf`. Callers that have taken `big_row_buf` out of `self` use
    /// [`check_palette_indexes`] directly.
    // C: pngtrans.c:png_do_check_palette_indexes
    pub fn do_check_palette_indexes(&mut self, row_info: &RowInfo) {
        let buf = std::mem::take(&mut self.big_row_buf);
        let row_buf: &[u8] = if buf.len() >= ROW_OFF {
            &buf[ROW_OFF..]
        } else {
            &[]
        };
        let mut max = self.num_palette_max;
        check_palette_indexes(self.num_palette, &mut max, row_info, row_buf);
        self.num_palette_max = max;
        self.big_row_buf = buf;
    }

    // C: pngtrans.c:png_set_user_transform_info
    pub fn set_user_transform_info(
        &mut self,
        user_transform_ptr: usize,
        user_transform_depth: i32,
        user_transform_channels: i32,
    ) -> Result<()> {
        // PNG_READ_USER_TRANSFORM_SUPPORTED
        if (self.mode & PNG_IS_READ_STRUCT) != 0 && (self.flags & PNG_FLAG_ROW_INIT) != 0 {
            self.app_error("info change after png_start_read_image or png_read_update_info")?;
            return Ok(());
        }

        self.user_transform_ptr = user_transform_ptr;
        self.user_transform_depth = user_transform_depth as u8;
        self.user_transform_channels = user_transform_channels as u8;
        Ok(())
    }

    /// The `user_transform_ptr` associated with the user transform functions.
    // C: pngtrans.c:png_get_user_transform_ptr
    pub fn get_user_transform_ptr(&self) -> usize {
        self.user_transform_ptr
    }

    // C: pngtrans.c:png_get_current_row_number
    pub fn get_current_row_number(&self) -> u32 {
        // This is the sub-image row when reading an interlaced image.
        self.row_number
    }

    // C: pngtrans.c:png_get_current_pass_number
    pub fn get_current_pass_number(&self) -> u8 {
        self.pass
    }
}

/// Invert monochrome grayscale data.
// C: pngtrans.c:png_do_invert
pub fn do_invert(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.color_type == PNG_COLOR_TYPE_GRAY {
        let istop = row_info.rowbytes;
        for b in row[..istop].iter_mut() {
            *b = !*b;
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA && row_info.bit_depth == 8 {
        let istop = row_info.rowbytes;
        let mut rp = 0usize;
        let mut i = 0usize;
        while i < istop {
            row[rp] = !row[rp];
            rp += 2;
            i += 2;
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA && row_info.bit_depth == 16 {
        let istop = row_info.rowbytes;
        let mut rp = 0usize;
        let mut i = 0usize;
        while i < istop {
            row[rp] = !row[rp];
            row[rp + 1] = !row[rp + 1];
            rp += 4;
            i += 4;
        }
    }
}

/// Swaps byte order on 16-bit depth images.
// C: pngtrans.c:png_do_swap
pub fn do_swap(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.bit_depth == 16 {
        let istop = row_info.width.wrapping_mul(row_info.channels as u32);
        let mut rp = 0usize;
        let mut i = 0u32;
        while i < istop {
            row.swap(rp, rp + 1);
            i += 1;
            rp += 2;
        }
    }
}

const ONEBPPSWAPTABLE: [u8; 256] = [
    0x00, 0x80, 0x40, 0xC0, 0x20, 0xA0, 0x60, 0xE0, 0x10, 0x90, 0x50, 0xD0, 0x30, 0xB0, 0x70, 0xF0,
    0x08, 0x88, 0x48, 0xC8, 0x28, 0xA8, 0x68, 0xE8, 0x18, 0x98, 0x58, 0xD8, 0x38, 0xB8, 0x78, 0xF8,
    0x04, 0x84, 0x44, 0xC4, 0x24, 0xA4, 0x64, 0xE4, 0x14, 0x94, 0x54, 0xD4, 0x34, 0xB4, 0x74, 0xF4,
    0x0C, 0x8C, 0x4C, 0xCC, 0x2C, 0xAC, 0x6C, 0xEC, 0x1C, 0x9C, 0x5C, 0xDC, 0x3C, 0xBC, 0x7C, 0xFC,
    0x02, 0x82, 0x42, 0xC2, 0x22, 0xA2, 0x62, 0xE2, 0x12, 0x92, 0x52, 0xD2, 0x32, 0xB2, 0x72, 0xF2,
    0x0A, 0x8A, 0x4A, 0xCA, 0x2A, 0xAA, 0x6A, 0xEA, 0x1A, 0x9A, 0x5A, 0xDA, 0x3A, 0xBA, 0x7A, 0xFA,
    0x06, 0x86, 0x46, 0xC6, 0x26, 0xA6, 0x66, 0xE6, 0x16, 0x96, 0x56, 0xD6, 0x36, 0xB6, 0x76, 0xF6,
    0x0E, 0x8E, 0x4E, 0xCE, 0x2E, 0xAE, 0x6E, 0xEE, 0x1E, 0x9E, 0x5E, 0xDE, 0x3E, 0xBE, 0x7E, 0xFE,
    0x01, 0x81, 0x41, 0xC1, 0x21, 0xA1, 0x61, 0xE1, 0x11, 0x91, 0x51, 0xD1, 0x31, 0xB1, 0x71, 0xF1,
    0x09, 0x89, 0x49, 0xC9, 0x29, 0xA9, 0x69, 0xE9, 0x19, 0x99, 0x59, 0xD9, 0x39, 0xB9, 0x79, 0xF9,
    0x05, 0x85, 0x45, 0xC5, 0x25, 0xA5, 0x65, 0xE5, 0x15, 0x95, 0x55, 0xD5, 0x35, 0xB5, 0x75, 0xF5,
    0x0D, 0x8D, 0x4D, 0xCD, 0x2D, 0xAD, 0x6D, 0xED, 0x1D, 0x9D, 0x5D, 0xDD, 0x3D, 0xBD, 0x7D, 0xFD,
    0x03, 0x83, 0x43, 0xC3, 0x23, 0xA3, 0x63, 0xE3, 0x13, 0x93, 0x53, 0xD3, 0x33, 0xB3, 0x73, 0xF3,
    0x0B, 0x8B, 0x4B, 0xCB, 0x2B, 0xAB, 0x6B, 0xEB, 0x1B, 0x9B, 0x5B, 0xDB, 0x3B, 0xBB, 0x7B, 0xFB,
    0x07, 0x87, 0x47, 0xC7, 0x27, 0xA7, 0x67, 0xE7, 0x17, 0x97, 0x57, 0xD7, 0x37, 0xB7, 0x77, 0xF7,
    0x0F, 0x8F, 0x4F, 0xCF, 0x2F, 0xAF, 0x6F, 0xEF, 0x1F, 0x9F, 0x5F, 0xDF, 0x3F, 0xBF, 0x7F, 0xFF,
];

const TWOBPPSWAPTABLE: [u8; 256] = [
    0x00, 0x40, 0x80, 0xC0, 0x10, 0x50, 0x90, 0xD0, 0x20, 0x60, 0xA0, 0xE0, 0x30, 0x70, 0xB0, 0xF0,
    0x04, 0x44, 0x84, 0xC4, 0x14, 0x54, 0x94, 0xD4, 0x24, 0x64, 0xA4, 0xE4, 0x34, 0x74, 0xB4, 0xF4,
    0x08, 0x48, 0x88, 0xC8, 0x18, 0x58, 0x98, 0xD8, 0x28, 0x68, 0xA8, 0xE8, 0x38, 0x78, 0xB8, 0xF8,
    0x0C, 0x4C, 0x8C, 0xCC, 0x1C, 0x5C, 0x9C, 0xDC, 0x2C, 0x6C, 0xAC, 0xEC, 0x3C, 0x7C, 0xBC, 0xFC,
    0x01, 0x41, 0x81, 0xC1, 0x11, 0x51, 0x91, 0xD1, 0x21, 0x61, 0xA1, 0xE1, 0x31, 0x71, 0xB1, 0xF1,
    0x05, 0x45, 0x85, 0xC5, 0x15, 0x55, 0x95, 0xD5, 0x25, 0x65, 0xA5, 0xE5, 0x35, 0x75, 0xB5, 0xF5,
    0x09, 0x49, 0x89, 0xC9, 0x19, 0x59, 0x99, 0xD9, 0x29, 0x69, 0xA9, 0xE9, 0x39, 0x79, 0xB9, 0xF9,
    0x0D, 0x4D, 0x8D, 0xCD, 0x1D, 0x5D, 0x9D, 0xDD, 0x2D, 0x6D, 0xAD, 0xED, 0x3D, 0x7D, 0xBD, 0xFD,
    0x02, 0x42, 0x82, 0xC2, 0x12, 0x52, 0x92, 0xD2, 0x22, 0x62, 0xA2, 0xE2, 0x32, 0x72, 0xB2, 0xF2,
    0x06, 0x46, 0x86, 0xC6, 0x16, 0x56, 0x96, 0xD6, 0x26, 0x66, 0xA6, 0xE6, 0x36, 0x76, 0xB6, 0xF6,
    0x0A, 0x4A, 0x8A, 0xCA, 0x1A, 0x5A, 0x9A, 0xDA, 0x2A, 0x6A, 0xAA, 0xEA, 0x3A, 0x7A, 0xBA, 0xFA,
    0x0E, 0x4E, 0x8E, 0xCE, 0x1E, 0x5E, 0x9E, 0xDE, 0x2E, 0x6E, 0xAE, 0xEE, 0x3E, 0x7E, 0xBE, 0xFE,
    0x03, 0x43, 0x83, 0xC3, 0x13, 0x53, 0x93, 0xD3, 0x23, 0x63, 0xA3, 0xE3, 0x33, 0x73, 0xB3, 0xF3,
    0x07, 0x47, 0x87, 0xC7, 0x17, 0x57, 0x97, 0xD7, 0x27, 0x67, 0xA7, 0xE7, 0x37, 0x77, 0xB7, 0xF7,
    0x0B, 0x4B, 0x8B, 0xCB, 0x1B, 0x5B, 0x9B, 0xDB, 0x2B, 0x6B, 0xAB, 0xEB, 0x3B, 0x7B, 0xBB, 0xFB,
    0x0F, 0x4F, 0x8F, 0xCF, 0x1F, 0x5F, 0x9F, 0xDF, 0x2F, 0x6F, 0xAF, 0xEF, 0x3F, 0x7F, 0xBF, 0xFF,
];

const FOURBPPSWAPTABLE: [u8; 256] = [
    0x00, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xA0, 0xB0, 0xC0, 0xD0, 0xE0, 0xF0,
    0x01, 0x11, 0x21, 0x31, 0x41, 0x51, 0x61, 0x71, 0x81, 0x91, 0xA1, 0xB1, 0xC1, 0xD1, 0xE1, 0xF1,
    0x02, 0x12, 0x22, 0x32, 0x42, 0x52, 0x62, 0x72, 0x82, 0x92, 0xA2, 0xB2, 0xC2, 0xD2, 0xE2, 0xF2,
    0x03, 0x13, 0x23, 0x33, 0x43, 0x53, 0x63, 0x73, 0x83, 0x93, 0xA3, 0xB3, 0xC3, 0xD3, 0xE3, 0xF3,
    0x04, 0x14, 0x24, 0x34, 0x44, 0x54, 0x64, 0x74, 0x84, 0x94, 0xA4, 0xB4, 0xC4, 0xD4, 0xE4, 0xF4,
    0x05, 0x15, 0x25, 0x35, 0x45, 0x55, 0x65, 0x75, 0x85, 0x95, 0xA5, 0xB5, 0xC5, 0xD5, 0xE5, 0xF5,
    0x06, 0x16, 0x26, 0x36, 0x46, 0x56, 0x66, 0x76, 0x86, 0x96, 0xA6, 0xB6, 0xC6, 0xD6, 0xE6, 0xF6,
    0x07, 0x17, 0x27, 0x37, 0x47, 0x57, 0x67, 0x77, 0x87, 0x97, 0xA7, 0xB7, 0xC7, 0xD7, 0xE7, 0xF7,
    0x08, 0x18, 0x28, 0x38, 0x48, 0x58, 0x68, 0x78, 0x88, 0x98, 0xA8, 0xB8, 0xC8, 0xD8, 0xE8, 0xF8,
    0x09, 0x19, 0x29, 0x39, 0x49, 0x59, 0x69, 0x79, 0x89, 0x99, 0xA9, 0xB9, 0xC9, 0xD9, 0xE9, 0xF9,
    0x0A, 0x1A, 0x2A, 0x3A, 0x4A, 0x5A, 0x6A, 0x7A, 0x8A, 0x9A, 0xAA, 0xBA, 0xCA, 0xDA, 0xEA, 0xFA,
    0x0B, 0x1B, 0x2B, 0x3B, 0x4B, 0x5B, 0x6B, 0x7B, 0x8B, 0x9B, 0xAB, 0xBB, 0xCB, 0xDB, 0xEB, 0xFB,
    0x0C, 0x1C, 0x2C, 0x3C, 0x4C, 0x5C, 0x6C, 0x7C, 0x8C, 0x9C, 0xAC, 0xBC, 0xCC, 0xDC, 0xEC, 0xFC,
    0x0D, 0x1D, 0x2D, 0x3D, 0x4D, 0x5D, 0x6D, 0x7D, 0x8D, 0x9D, 0xAD, 0xBD, 0xCD, 0xDD, 0xED, 0xFD,
    0x0E, 0x1E, 0x2E, 0x3E, 0x4E, 0x5E, 0x6E, 0x7E, 0x8E, 0x9E, 0xAE, 0xBE, 0xCE, 0xDE, 0xEE, 0xFE,
    0x0F, 0x1F, 0x2F, 0x3F, 0x4F, 0x5F, 0x6F, 0x7F, 0x8F, 0x9F, 0xAF, 0xBF, 0xCF, 0xDF, 0xEF, 0xFF,
];

/// Swaps pixel packing order within bytes.
// C: pngtrans.c:png_do_packswap
pub fn do_packswap(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.bit_depth < 8 {
        let table: &[u8; 256] = if row_info.bit_depth == 1 {
            &ONEBPPSWAPTABLE
        } else if row_info.bit_depth == 2 {
            &TWOBPPSWAPTABLE
        } else if row_info.bit_depth == 4 {
            &FOURBPPSWAPTABLE
        } else {
            return;
        };

        for b in row[..row_info.rowbytes].iter_mut() {
            *b = table[*b as usize];
        }
    }
}

/// Remove a channel - the channel must be the channel at the start or end (not in the middle) of each pixel.
/// `at_start` 0: convert AG, XG, ARGB, XRGB, AAGG, XXGG, etc.; nonzero: convert GA, GX, RGBA, RGBX, GGAA, RRGGBBXX.
// C: pngtrans.c:png_do_strip_channel
pub fn do_strip_channel(row_info: &mut RowInfo, row: &mut [u8], at_start: i32) {
    let mut sp = 0usize; // source pointer
    let mut dp = 0usize; // destination pointer
    let ep = row_info.rowbytes; // One beyond end of row

    // GA, GX, XG cases
    if row_info.channels == 2 {
        if row_info.bit_depth == 8 {
            if at_start != 0 {
                // Skip initial filler
                sp += 1;
            } else {
                // Skip initial channel and, for sp, the filler
                sp += 2;
                dp += 1;
            }

            // For a 1 pixel wide image there is nothing to do
            while sp < ep {
                row[dp] = row[sp];
                dp += 1;
                sp += 2;
            }

            row_info.pixel_depth = 8;
        } else if row_info.bit_depth == 16 {
            if at_start != 0 {
                sp += 2;
            } else {
                sp += 4;
                dp += 2;
            }

            while sp < ep {
                row[dp] = row[sp];
                dp += 1;
                sp += 1;
                row[dp] = row[sp];
                dp += 1;
                sp += 3;
            }

            row_info.pixel_depth = 16;
        } else {
            return; // bad bit depth
        }

        row_info.channels = 1;

        // Finally fix the color type if it records an alpha channel
        if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
            row_info.color_type = PNG_COLOR_TYPE_GRAY;
        }
    }
    // RGBA, RGBX, XRGB cases
    else if row_info.channels == 4 {
        if row_info.bit_depth == 8 {
            if at_start != 0 {
                sp += 1;
            } else {
                // Skip initial channels and, for sp, the filler
                sp += 4;
                dp += 3;
            }

            // Note that the loop adds 3 to dp and 4 to sp each time.
            while sp < ep {
                row[dp] = row[sp];
                dp += 1;
                sp += 1;
                row[dp] = row[sp];
                dp += 1;
                sp += 1;
                row[dp] = row[sp];
                dp += 1;
                sp += 2;
            }

            row_info.pixel_depth = 24;
        } else if row_info.bit_depth == 16 {
            if at_start != 0 {
                sp += 2;
            } else {
                sp += 8;
                dp += 6;
            }

            while sp < ep {
                // Copy 6 bytes, skip 2
                for _ in 0..5 {
                    row[dp] = row[sp];
                    dp += 1;
                    sp += 1;
                }
                row[dp] = row[sp];
                dp += 1;
                sp += 3;
            }

            row_info.pixel_depth = 48;
        } else {
            return; // bad bit depth
        }

        row_info.channels = 3;

        // Finally fix the color type if it records an alpha channel
        if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
            row_info.color_type = PNG_COLOR_TYPE_RGB;
        }
    } else {
        return; // The filler channel has gone already
    }

    // Fix the rowbytes value.
    row_info.rowbytes = dp;
}

/// Swaps red and blue bytes within a pixel.
// C: pngtrans.c:png_do_bgr
pub fn do_bgr(row_info: &mut RowInfo, row: &mut [u8]) {
    if (row_info.color_type & PNG_COLOR_MASK_COLOR) != 0 {
        let row_width = row_info.width;
        if row_info.bit_depth == 8 {
            if row_info.color_type == PNG_COLOR_TYPE_RGB {
                let mut rp = 0usize;
                for _ in 0..row_width {
                    row.swap(rp, rp + 2);
                    rp += 3;
                }
            } else if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
                let mut rp = 0usize;
                for _ in 0..row_width {
                    row.swap(rp, rp + 2);
                    rp += 4;
                }
            }
        } else if row_info.bit_depth == 16 {
            if row_info.color_type == PNG_COLOR_TYPE_RGB {
                let mut rp = 0usize;
                for _ in 0..row_width {
                    row.swap(rp, rp + 4);
                    row.swap(rp + 1, rp + 5);
                    rp += 6;
                }
            } else if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
                let mut rp = 0usize;
                for _ in 0..row_width {
                    row.swap(rp, rp + 4);
                    row.swap(rp + 1, rp + 5);
                    rp += 8;
                }
            }
        }
    }
}

/// The body of `png_do_check_palette_indexes`: `row_buf` is `png_ptr->row_buf` (index 0 is the filter byte, pixel data
/// follows), `num_palette_max` is `png_ptr->num_palette_max`.
// C: pngtrans.c:png_do_check_palette_indexes
pub fn check_palette_indexes(
    num_palette: u16,
    num_palette_max: &mut i32,
    row_info: &RowInfo,
    row_buf: &[u8],
) {
    let limit: i64 = if row_info.bit_depth < 62 {
        1i64 << row_info.bit_depth
    } else {
        i64::MAX
    };
    if (num_palette as i64) < limit && num_palette > 0 {
        // 'padding' is in *bits* within the last byte (PNG_PADBITS).
        let trailbits = (row_info.pixel_depth as u32).wrapping_mul(row_info.width % 8) % 8;
        let mut padding: u32 = (8u32.wrapping_sub(trailbits)) % 8;
        let mut rp = row_info.rowbytes;

        // The shifts below are by at most 7 (padding < 8).
        match row_info.bit_depth {
            1 => {
                // in this case, all bytes must be 0 so we don't need to unpack the pixels except for the
                // rightmost one.
                while rp > 0 {
                    if (row_buf[rp] >> padding) != 0 {
                        *num_palette_max = 1;
                    }
                    padding = 0;
                    rp -= 1;
                }
            }
            2 => {
                while rp > 0 {
                    let v = (row_buf[rp] >> padding) as i32;
                    let mut i = v & 0x03;
                    if i > *num_palette_max {
                        *num_palette_max = i;
                    }
                    i = (v >> 2) & 0x03;
                    if i > *num_palette_max {
                        *num_palette_max = i;
                    }
                    i = (v >> 4) & 0x03;
                    if i > *num_palette_max {
                        *num_palette_max = i;
                    }
                    i = (v >> 6) & 0x03;
                    if i > *num_palette_max {
                        *num_palette_max = i;
                    }
                    padding = 0;
                    rp -= 1;
                }
            }
            4 => {
                while rp > 0 {
                    let v = (row_buf[rp] >> padding) as i32;
                    let mut i = v & 0x0f;
                    if i > *num_palette_max {
                        *num_palette_max = i;
                    }
                    i = (v >> 4) & 0x0f;
                    if i > *num_palette_max {
                        *num_palette_max = i;
                    }
                    padding = 0;
                    rp -= 1;
                }
            }
            8 => {
                while rp > 0 {
                    if row_buf[rp] as i32 > *num_palette_max {
                        *num_palette_max = row_buf[rp] as i32;
                    }
                    rp -= 1;
                }
            }
            _ => {}
        }
    }
}
