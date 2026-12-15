//! pngwtran.c: write transforms. Owner: worker "wutil".
use crate::consts::*;
use crate::types::*;

/// `png_do_pack`: pack 8-bit-per-pixel gray/palette rows into `bit_depth` bits per pixel.
// C: pngwtran.c:png_do_pack
// line-by-line port of png_do_pack: sp/dp mirror the C pointer walks (dp advances conditionally).
#[allow(clippy::explicit_counter_loop)]
pub fn do_pack(row_info: &mut RowInfo, row: &mut [u8], bit_depth: u32) {
    if row_info.bit_depth == 8 && row_info.channels == 1 {
        match bit_depth as i32 {
            1 => {
                let row_width = row_info.width;
                let mut sp = 0usize;
                let mut dp = 0usize;
                let mut mask: i32 = 0x80;
                let mut v: i32 = 0;

                for _ in 0..row_width {
                    if row[sp] != 0 {
                        v |= mask;
                    }
                    sp += 1;

                    if mask > 1 {
                        mask >>= 1;
                    } else {
                        mask = 0x80;
                        row[dp] = v as u8;
                        dp += 1;
                        v = 0;
                    }
                }

                if mask != 0x80 {
                    row[dp] = v as u8;
                }
            }
            2 => {
                let row_width = row_info.width;
                let mut sp = 0usize;
                let mut dp = 0usize;
                let mut shift: u32 = 6;
                let mut v: i32 = 0;

                for _ in 0..row_width {
                    let value: u8 = row[sp] & 0x03;
                    v |= (value as i32) << shift;

                    if shift == 0 {
                        shift = 6;
                        row[dp] = v as u8;
                        dp += 1;
                        v = 0;
                    } else {
                        shift -= 2;
                    }
                    sp += 1;
                }

                if shift != 6 {
                    row[dp] = v as u8;
                }
            }
            4 => {
                let row_width = row_info.width;
                let mut sp = 0usize;
                let mut dp = 0usize;
                let mut shift: u32 = 4;
                let mut v: i32 = 0;

                for _ in 0..row_width {
                    let value: u8 = row[sp] & 0x0f;
                    v |= (value as i32) << shift;

                    if shift == 0 {
                        shift = 4;
                        row[dp] = v as u8;
                        dp += 1;
                        v = 0;
                    } else {
                        shift -= 4;
                    }
                    sp += 1;
                }

                if shift != 4 {
                    row[dp] = v as u8;
                }
            }
            _ => {}
        }

        row_info.bit_depth = bit_depth as u8;
        row_info.pixel_depth = (bit_depth.wrapping_mul(row_info.channels as u32)) as u8;
        row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_info.width as usize);
    }
}

/// `png_do_shift`
// C: pngwtran.c:png_do_shift
pub fn do_shift(row_info: &mut RowInfo, row: &mut [u8], bit_depth: &Color8) {
    if row_info.color_type != PNG_COLOR_TYPE_PALETTE {
        let mut shift_start = [0i32; 4];
        let mut shift_dec = [0i32; 4];
        let mut channels: usize = 0;
        let rbd = row_info.bit_depth as i32;

        if (row_info.color_type & PNG_COLOR_MASK_COLOR) != 0 {
            shift_start[channels] = rbd - bit_depth.red as i32;
            shift_dec[channels] = bit_depth.red as i32;
            channels += 1;

            shift_start[channels] = rbd - bit_depth.green as i32;
            shift_dec[channels] = bit_depth.green as i32;
            channels += 1;

            shift_start[channels] = rbd - bit_depth.blue as i32;
            shift_dec[channels] = bit_depth.blue as i32;
            channels += 1;
        } else {
            shift_start[channels] = rbd - bit_depth.gray as i32;
            shift_dec[channels] = bit_depth.gray as i32;
            channels += 1;
        }

        if (row_info.color_type & PNG_COLOR_MASK_ALPHA) != 0 {
            shift_start[channels] = rbd - bit_depth.alpha as i32;
            shift_dec[channels] = bit_depth.alpha as i32;
            channels += 1;
        }

        // With low row depths, could only be grayscale, so one channel
        if row_info.bit_depth < 8 {
            let row_bytes = row_info.rowbytes;

            let mask: u32 = if bit_depth.gray == 1 && row_info.bit_depth == 2 {
                0x55
            } else if row_info.bit_depth == 4 && bit_depth.gray == 3 {
                0x11
            } else {
                0xff
            };

            for bp in row.iter_mut().take(row_bytes) {
                let v: u32 = *bp as u32;
                let mut out: u32 = 0;

                let mut j = shift_start[0];
                // DEVIATION: a zero shift_dec (sBIT of 0) makes the C loop forever; stop instead.
                while j > -shift_dec[0] && shift_dec[0] > 0 {
                    if j > 0 {
                        out |= v.wrapping_shl(j as u32);
                    } else {
                        out |= v.wrapping_shr(j.wrapping_neg() as u32) & mask;
                    }
                    j -= shift_dec[0];
                }

                *bp = (out & 0xff) as u8;
            }
        } else if row_info.bit_depth == 8 {
            let istop = (channels as u32).wrapping_mul(row_info.width) as usize;

            for (i, bp) in row.iter_mut().take(istop).enumerate() {
                let c = i % channels;
                let v: u32 = *bp as u32;
                let mut out: u32 = 0;

                let mut j = shift_start[c];
                while j > -shift_dec[c] && shift_dec[c] > 0 {
                    if j > 0 {
                        out |= v.wrapping_shl(j as u32);
                    } else {
                        out |= v.wrapping_shr(j.wrapping_neg() as u32);
                    }
                    j -= shift_dec[c];
                }

                *bp = (out & 0xff) as u8;
            }
        } else {
            let istop = (channels as u32).wrapping_mul(row_info.width) as usize;
            let mut bp = 0usize;

            for i in 0..istop {
                let c = i % channels;
                let v: u32 = ((row[bp] as u32) << 8) | row[bp + 1] as u32; // png_get_uint_16
                let mut value: u32 = 0;

                let mut j = shift_start[c];
                while j > -shift_dec[c] && shift_dec[c] > 0 {
                    if j > 0 {
                        value |= v.wrapping_shl(j as u32);
                    } else {
                        value |= v.wrapping_shr(j.wrapping_neg() as u32);
                    }
                    j -= shift_dec[c];
                }
                row[bp] = ((value >> 8) & 0xff) as u8;
                bp += 1;
                row[bp] = (value & 0xff) as u8;
                bp += 1;
            }
        }
    }
}

/// `png_do_write_swap_alpha`
// C: pngwtran.c:png_do_write_swap_alpha
pub fn do_write_swap_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    let row_width = row_info.width as usize;
    if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
        if row_info.bit_depth == 8 {
            // This converts from ARGB to RGBA
            let mut p = 0usize;
            for _ in 0..row_width {
                let save = row[p];
                row[p] = row[p + 1];
                row[p + 1] = row[p + 2];
                row[p + 2] = row[p + 3];
                row[p + 3] = save;
                p += 4;
            }
        } else {
            // This converts from AARRGGBB to RRGGBBAA
            let mut p = 0usize;
            for _ in 0..row_width {
                let save = [row[p], row[p + 1]];
                row.copy_within(p + 2..p + 8, p);
                row[p + 6] = save[0];
                row[p + 7] = save[1];
                p += 8;
            }
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
        if row_info.bit_depth == 8 {
            // This converts from AG to GA
            let mut p = 0usize;
            for _ in 0..row_width {
                row.swap(p, p + 1);
                p += 2;
            }
        } else {
            // This converts from AAGG to GGAA
            let mut p = 0usize;
            for _ in 0..row_width {
                let save = [row[p], row[p + 1]];
                row[p] = row[p + 2];
                row[p + 1] = row[p + 3];
                row[p + 2] = save[0];
                row[p + 3] = save[1];
                p += 4;
            }
        }
    }
}

/// `png_do_write_invert_alpha`
// C: pngwtran.c:png_do_write_invert_alpha
pub fn do_write_invert_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    let row_width = row_info.width as usize;
    if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
        if row_info.bit_depth == 8 {
            // This inverts the alpha channel in RGBA
            let mut p = 0usize;
            for _ in 0..row_width {
                row[p + 3] = 255 - row[p + 3];
                p += 4;
            }
        } else {
            // This inverts the alpha channel in RRGGBBAA
            let mut p = 0usize;
            for _ in 0..row_width {
                row[p + 6] = 255 - row[p + 6];
                row[p + 7] = 255 - row[p + 7];
                p += 8;
            }
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
        if row_info.bit_depth == 8 {
            // This inverts the alpha channel in GA
            let mut p = 0usize;
            for _ in 0..row_width {
                row[p + 1] = 255 - row[p + 1];
                p += 2;
            }
        } else {
            // This inverts the alpha channel in GGAA
            let mut p = 0usize;
            for _ in 0..row_width {
                row[p + 2] = 255 - row[p + 2];
                row[p + 3] = 255 - row[p + 3];
                p += 4;
            }
        }
    }
}

impl Png {
    /// `png_do_write_transformations`: operates on `row_buf + 1` (`big_row_buf[ROW_OFF + 1..]`).
    // C: pngwtran.c:png_do_write_transformations
    pub fn do_write_transformations(&mut self, row_info: &mut RowInfo) -> Result<()> {
        let mut buf = std::mem::take(&mut self.big_row_buf);
        let r = {
            let row: &mut [u8] = match buf.get_mut(ROW_OFF + 1..) {
                Some(r) => r,
                None => &mut [],
            };
            self.do_write_transformations_row(row_info, row)
        };
        self.big_row_buf = buf;
        r
    }

    fn do_write_transformations_row(
        &mut self,
        row_info: &mut RowInfo,
        row: &mut [u8],
    ) -> Result<()> {
        if (self.transformations as i32 & PNG_USER_TRANSFORM) != 0 {
            if let Some(mut f) = self.write_user_transform_fn.take() {
                // User write transform function
                let r = f(self, row_info, row);
                if self.write_user_transform_fn.is_none() {
                    self.write_user_transform_fn = Some(f);
                }
                r?;
            }
        }

        if (self.transformations & PNG_FILLER) != 0 {
            crate::trans::do_strip_channel(
                row_info,
                row,
                ((self.flags & PNG_FLAG_FILLER_AFTER) == 0) as i32,
            );
        }

        if (self.transformations & PNG_PACKSWAP) != 0 {
            crate::trans::do_packswap(row_info, row);
        }

        if (self.transformations & PNG_PACK) != 0 {
            do_pack(row_info, row, self.bit_depth as u32);
        }

        if (self.transformations & PNG_SWAP_BYTES) != 0 {
            crate::trans::do_swap(row_info, row);
        }

        if (self.transformations & PNG_SHIFT) != 0 {
            do_shift(row_info, row, &self.shift);
        }

        if (self.transformations & PNG_SWAP_ALPHA) != 0 {
            do_write_swap_alpha(row_info, row);
        }

        if (self.transformations & PNG_INVERT_ALPHA) != 0 {
            do_write_invert_alpha(row_info, row);
        }

        if (self.transformations & PNG_BGR) != 0 {
            crate::trans::do_bgr(row_info, row);
        }

        if (self.transformations & PNG_INVERT_MONO) != 0 {
            crate::trans::do_invert(row_info, row);
        }
        Ok(())
    }
}
