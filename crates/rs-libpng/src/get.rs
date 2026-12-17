//! pngget.c: the `png_get_*` accessors. Getters take `&self` / `&Info` (`&mut self` where the C code can emit a
//! warning or raise an error). Functions returning a status flag plus out-parameters return `Option<..>`
//! (`Some` iff the flag would be non-zero when every out-parameter is requested).
// C: pngget.c

use crate::consts::*;
use crate::mem::{muldiv, xyz_from_xy};
use crate::types::*;

/// Result of `png_get_IHDR`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ihdr {
    pub width: u32,
    pub height: u32,
    pub bit_depth: i32,
    pub color_type: i32,
    pub interlace_type: i32,
    pub compression_type: i32,
    pub filter_type: i32,
}

/// `png_get_cHRM` (doubles).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XyF64 {
    pub whitex: f64,
    pub whitey: f64,
    pub redx: f64,
    pub redy: f64,
    pub greenx: f64,
    pub greeny: f64,
    pub bluex: f64,
    pub bluey: f64,
}

/// `png_get_cHRM_XYZ` (doubles).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XyzF64 {
    pub red_x: f64,
    pub red_y: f64,
    pub red_z: f64,
    pub green_x: f64,
    pub green_y: f64,
    pub green_z: f64,
    pub blue_x: f64,
    pub blue_y: f64,
    pub blue_z: f64,
}

/// `png_get_iCCP`: `proflen` is read from the first four bytes of the profile (big-endian), exactly like C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IccpRef<'a> {
    pub name: &'a [u8],
    pub compression_type: i32,
    pub profile: &'a [u8],
    pub proflen: u32,
}

/// `png_get_mDCV_fixed`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MdcvFixed {
    pub white_x: i32,
    pub white_y: i32,
    pub red_x: i32,
    pub red_y: i32,
    pub green_x: i32,
    pub green_y: i32,
    pub blue_x: i32,
    pub blue_y: i32,
    pub mastering_max_dl: u32,
    pub mastering_min_dl: u32,
}

/// `png_get_mDCV`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MdcvF64 {
    pub white_x: f64,
    pub white_y: f64,
    pub red_x: f64,
    pub red_y: f64,
    pub green_x: f64,
    pub green_y: f64,
    pub blue_x: f64,
    pub blue_y: f64,
    pub mastering_max_dl: f64,
    pub mastering_min_dl: f64,
}

/// `png_get_pCAL`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcalRef<'a> {
    pub purpose: &'a [u8],
    pub x0: i32,
    pub x1: i32,
    pub pcal_type: i32,
    pub nparams: i32,
    pub units: &'a [u8],
    pub params: &'a [Vec<u8>],
}

/// `png_get_tRNS`: `trans_alpha` is `None` for non-palette images (or when no alpha array exists).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrnsRef<'a> {
    pub trans_alpha: Option<&'a [u8]>,
    pub num_trans: i32,
    pub trans_color: &'a Color16,
}

impl Png {
    // C: pngget.c:png_get_valid
    pub fn get_valid(&self, info: &Info, flag: u32) -> u32 {
        // png_handle_PLTE() may have canceled a valid tRNS chunk but left the 'valid' flag for duplicate detection.
        if flag == PNG_INFO_tRNS && self.num_trans == 0 {
            return 0;
        }
        info.valid & flag
    }

    /// `png_get_rowbytes`: the number of bytes in one row, after [`Png::read_update_info`] as the reader will
    /// deliver it.
    // C: pngget.c:png_get_rowbytes
    pub fn get_rowbytes(&self, info: &Info) -> usize {
        info.rowbytes
    }

    /// `row_pointers` (`None` = NULL).
    // C: pngget.c:png_get_rows
    pub fn get_rows<'a>(&self, info: &'a Info) -> Option<&'a [Vec<u8>]> {
        info.row_pointers.as_deref()
    }

    // C: pngget.c:png_get_image_width
    pub fn get_image_width(&self, info: &Info) -> u32 {
        info.width
    }

    // C: pngget.c:png_get_image_height
    pub fn get_image_height(&self, info: &Info) -> u32 {
        info.height
    }

    // C: pngget.c:png_get_bit_depth
    pub fn get_bit_depth(&self, info: &Info) -> u8 {
        info.bit_depth
    }

    // C: pngget.c:png_get_color_type
    pub fn get_color_type(&self, info: &Info) -> u8 {
        info.color_type
    }

    // C: pngget.c:png_get_filter_type
    pub fn get_filter_type(&self, info: &Info) -> u8 {
        info.filter_type
    }

    // C: pngget.c:png_get_interlace_type
    pub fn get_interlace_type(&self, info: &Info) -> u8 {
        info.interlace_type
    }

    // C: pngget.c:png_get_compression_type
    pub fn get_compression_type(&self, info: &Info) -> u8 {
        info.compression_type
    }

    // C: pngget.c:png_get_x_pixels_per_meter
    pub fn get_x_pixels_per_meter(&self, info: &Info) -> u32 {
        if info.valid & PNG_INFO_pHYs != 0 && info.phys_unit_type == PNG_RESOLUTION_METER {
            return info.x_pixels_per_unit;
        }
        0
    }

    // C: pngget.c:png_get_y_pixels_per_meter
    pub fn get_y_pixels_per_meter(&self, info: &Info) -> u32 {
        if info.valid & PNG_INFO_pHYs != 0 && info.phys_unit_type == PNG_RESOLUTION_METER {
            return info.y_pixels_per_unit;
        }
        0
    }

    // C: pngget.c:png_get_pixels_per_meter
    pub fn get_pixels_per_meter(&self, info: &Info) -> u32 {
        if info.valid & PNG_INFO_pHYs != 0
            && info.phys_unit_type == PNG_RESOLUTION_METER
            && info.x_pixels_per_unit == info.y_pixels_per_unit
        {
            return info.x_pixels_per_unit;
        }
        0
    }

    // C: pngget.c:png_get_pixel_aspect_ratio
    pub fn get_pixel_aspect_ratio(&self, info: &Info) -> f32 {
        if info.valid & PNG_INFO_pHYs != 0 && info.x_pixels_per_unit != 0 {
            return info.y_pixels_per_unit as f32 / info.x_pixels_per_unit as f32;
        }
        0.0
    }

    // C: pngget.c:png_get_pixel_aspect_ratio_fixed
    pub fn get_pixel_aspect_ratio_fixed(&self, info: &Info) -> i32 {
        if info.valid & PNG_INFO_pHYs != 0
            && info.x_pixels_per_unit > 0
            && info.y_pixels_per_unit > 0
            && info.x_pixels_per_unit <= PNG_UINT_31_MAX
            && info.y_pixels_per_unit <= PNG_UINT_31_MAX
        {
            if let Some(res) = muldiv(
                info.y_pixels_per_unit as i32,
                PNG_FP_1,
                info.x_pixels_per_unit as i32,
            ) {
                return res;
            }
        }
        0
    }

    // C: pngget.c:png_get_x_offset_microns
    pub fn get_x_offset_microns(&self, info: &Info) -> i32 {
        if info.valid & PNG_INFO_oFFs != 0 && info.offset_unit_type == PNG_OFFSET_MICROMETER {
            return info.x_offset;
        }
        0
    }

    // C: pngget.c:png_get_y_offset_microns
    pub fn get_y_offset_microns(&self, info: &Info) -> i32 {
        if info.valid & PNG_INFO_oFFs != 0 && info.offset_unit_type == PNG_OFFSET_MICROMETER {
            return info.y_offset;
        }
        0
    }

    // C: pngget.c:png_get_x_offset_pixels
    pub fn get_x_offset_pixels(&self, info: &Info) -> i32 {
        if info.valid & PNG_INFO_oFFs != 0 && info.offset_unit_type == PNG_OFFSET_PIXEL {
            return info.x_offset;
        }
        0
    }

    // C: pngget.c:png_get_y_offset_pixels
    pub fn get_y_offset_pixels(&self, info: &Info) -> i32 {
        if info.valid & PNG_INFO_oFFs != 0 && info.offset_unit_type == PNG_OFFSET_PIXEL {
            return info.y_offset;
        }
        0
    }

    // C: pngget.c:png_get_pixels_per_inch
    pub fn get_pixels_per_inch(&self, info: &Info) -> u32 {
        ppi_from_ppm(self.get_pixels_per_meter(info))
    }

    // C: pngget.c:png_get_x_pixels_per_inch
    pub fn get_x_pixels_per_inch(&self, info: &Info) -> u32 {
        ppi_from_ppm(self.get_x_pixels_per_meter(info))
    }

    // C: pngget.c:png_get_y_pixels_per_inch
    pub fn get_y_pixels_per_inch(&self, info: &Info) -> u32 {
        ppi_from_ppm(self.get_y_pixels_per_meter(info))
    }

    /// `png_fixed_inches_from_microns`: warns "fixed point overflow ignored" and returns 0 on overflow.
    // C: pngget.c:png_fixed_inches_from_microns
    fn fixed_inches_from_microns(&mut self, microns: i32) -> i32 {
        if let Some(result) = muldiv(microns, 500, 127) {
            return result;
        }
        self.warning("fixed point overflow ignored");
        0
    }

    // C: pngget.c:png_get_x_offset_inches_fixed
    pub fn get_x_offset_inches_fixed(&mut self, info: &Info) -> i32 {
        let microns = self.get_x_offset_microns(info);
        self.fixed_inches_from_microns(microns)
    }

    // C: pngget.c:png_get_y_offset_inches_fixed
    pub fn get_y_offset_inches_fixed(&mut self, info: &Info) -> i32 {
        let microns = self.get_y_offset_microns(info);
        self.fixed_inches_from_microns(microns)
    }

    // C: pngget.c:png_get_x_offset_inches
    pub fn get_x_offset_inches(&self, info: &Info) -> f32 {
        (self.get_x_offset_microns(info) as f64 * 0.00003937) as f32
    }

    // C: pngget.c:png_get_y_offset_inches
    pub fn get_y_offset_inches(&self, info: &Info) -> f32 {
        (self.get_y_offset_microns(info) as f64 * 0.00003937) as f32
    }

    /// `png_get_pHYs_dpi`: `(res_x, res_y, unit_type)`; unit type 1 (meters) is converted to dots per inch.
    // C: pngget.c:png_get_pHYs_dpi
    pub fn get_pHYs_dpi(&self, info: &Info) -> Option<(u32, u32, i32)> {
        if info.valid & PNG_INFO_pHYs == 0 {
            return None;
        }
        let mut res_x = info.x_pixels_per_unit;
        let mut res_y = info.y_pixels_per_unit;
        let unit_type = info.phys_unit_type as i32;
        if unit_type == 1 {
            res_x = (res_x as f64 * 0.0254 + 0.50) as u32;
            res_y = (res_y as f64 * 0.0254 + 0.50) as u32;
        }
        Some((res_x, res_y, unit_type))
    }

    // C: pngget.c:png_get_channels
    pub fn get_channels(&self, info: &Info) -> u8 {
        info.channels
    }

    // C: pngget.c:png_get_signature
    pub fn get_signature<'a>(&self, info: &'a Info) -> &'a [u8; 8] {
        &info.signature
    }

    // C: pngget.c:png_get_bKGD
    pub fn get_bKGD<'a>(&self, info: &'a Info) -> Option<&'a Color16> {
        if info.valid & PNG_INFO_bKGD != 0 {
            return Some(&info.background);
        }
        None
    }

    // C: pngget.c:png_get_cHRM
    pub fn get_cHRM(&self, info: &Info) -> Option<XyF64> {
        if info.valid & PNG_INFO_cHRM != 0 {
            return Some(XyF64 {
                whitex: png_float(info.chrm.whitex),
                whitey: png_float(info.chrm.whitey),
                redx: png_float(info.chrm.redx),
                redy: png_float(info.chrm.redy),
                greenx: png_float(info.chrm.greenx),
                greeny: png_float(info.chrm.greeny),
                bluex: png_float(info.chrm.bluex),
                bluey: png_float(info.chrm.bluey),
            });
        }
        None
    }

    // C: pngget.c:png_get_cHRM_XYZ
    pub fn get_cHRM_XYZ(&self, info: &Info) -> Option<XyzF64> {
        if info.valid & PNG_INFO_cHRM != 0 {
            if let Some(xyz) = xyz_from_xy(&info.chrm) {
                return Some(XyzF64 {
                    red_x: png_float(xyz.red_x),
                    red_y: png_float(xyz.red_y),
                    red_z: png_float(xyz.red_z),
                    green_x: png_float(xyz.green_x),
                    green_y: png_float(xyz.green_y),
                    green_z: png_float(xyz.green_z),
                    blue_x: png_float(xyz.blue_x),
                    blue_y: png_float(xyz.blue_y),
                    blue_z: png_float(xyz.blue_z),
                });
            }
        }
        None
    }

    // C: pngget.c:png_get_cHRM_XYZ_fixed
    pub fn get_cHRM_XYZ_fixed(&self, info: &Info) -> Option<Xyz> {
        if info.valid & PNG_INFO_cHRM != 0 {
            return xyz_from_xy(&info.chrm);
        }
        None
    }

    // C: pngget.c:png_get_cHRM_fixed
    pub fn get_cHRM_fixed(&self, info: &Info) -> Option<Xy> {
        if info.valid & PNG_INFO_cHRM != 0 {
            return Some(info.chrm);
        }
        None
    }

    // C: pngget.c:png_get_gAMA_fixed
    pub fn get_gAMA_fixed(&self, info: &Info) -> Option<i32> {
        if info.valid & PNG_INFO_gAMA != 0 {
            return Some(info.gamma);
        }
        None
    }

    // C: pngget.c:png_get_gAMA
    pub fn get_gAMA(&self, info: &Info) -> Option<f64> {
        if info.valid & PNG_INFO_gAMA != 0 {
            return Some(png_float(info.gamma));
        }
        None
    }

    // C: pngget.c:png_get_sRGB
    pub fn get_sRGB(&self, info: &Info) -> Option<i32> {
        if info.valid & PNG_INFO_sRGB != 0 {
            return Some(info.rendering_intent);
        }
        None
    }

    // C: pngget.c:png_get_iCCP
    pub fn get_iCCP<'a>(&self, info: &'a Info) -> Option<IccpRef<'a>> {
        if info.valid & PNG_INFO_iCCP != 0 {
            // proflen comes from the profile header (PNGv3 change); a profile shorter than 4 bytes reads as zero
            // padded (the C would read out of bounds).
            let mut hdr = [0u8; 4];
            for (d, s) in hdr.iter_mut().zip(info.iccp_profile.iter()) {
                *d = *s;
            }
            return Some(IccpRef {
                name: &info.iccp_name,
                compression_type: PNG_COMPRESSION_TYPE_BASE as i32,
                profile: &info.iccp_profile,
                proflen: u32::from_be_bytes(hdr),
            });
        }
        None
    }

    /// `png_get_sPLT`: the palette array (its length is the C return value).
    // C: pngget.c:png_get_sPLT
    pub fn get_sPLT<'a>(&self, info: &'a Info) -> &'a [SPlt] {
        &info.splt_palettes
    }

    // C: pngget.c:png_get_cICP
    pub fn get_cICP(&self, info: &Info) -> Option<(u8, u8, u8, u8)> {
        if info.valid & PNG_INFO_cICP != 0 {
            return Some((
                info.cicp_colour_primaries,
                info.cicp_transfer_function,
                info.cicp_matrix_coefficients,
                info.cicp_video_full_range_flag,
            ));
        }
        None
    }

    // C: pngget.c:png_get_cLLI_fixed
    pub fn get_cLLI_fixed(&self, info: &Info) -> Option<(u32, u32)> {
        if info.valid & PNG_INFO_cLLI != 0 {
            return Some((info.max_cll, info.max_fall));
        }
        None
    }

    // C: pngget.c:png_get_cLLI
    pub fn get_cLLI(&self, info: &Info) -> Option<(f64, f64)> {
        if info.valid & PNG_INFO_cLLI != 0 {
            return Some((info.max_cll as f64 * 0.0001, info.max_fall as f64 * 0.0001));
        }
        None
    }

    // C: pngget.c:png_get_mDCV_fixed
    pub fn get_mDCV_fixed(&self, info: &Info) -> Option<MdcvFixed> {
        if info.valid & PNG_INFO_mDCV != 0 {
            return Some(MdcvFixed {
                white_x: info.mastering_white_x as i32 * 2,
                white_y: info.mastering_white_y as i32 * 2,
                red_x: info.mastering_red_x as i32 * 2,
                red_y: info.mastering_red_y as i32 * 2,
                green_x: info.mastering_green_x as i32 * 2,
                green_y: info.mastering_green_y as i32 * 2,
                blue_x: info.mastering_blue_x as i32 * 2,
                blue_y: info.mastering_blue_y as i32 * 2,
                mastering_max_dl: info.mastering_max_dl,
                mastering_min_dl: info.mastering_min_dl,
            });
        }
        None
    }

    // C: pngget.c:png_get_mDCV
    pub fn get_mDCV(&self, info: &Info) -> Option<MdcvF64> {
        if info.valid & PNG_INFO_mDCV != 0 {
            return Some(MdcvF64 {
                white_x: info.mastering_white_x as f64 * 0.00002,
                white_y: info.mastering_white_y as f64 * 0.00002,
                red_x: info.mastering_red_x as f64 * 0.00002,
                red_y: info.mastering_red_y as f64 * 0.00002,
                green_x: info.mastering_green_x as f64 * 0.00002,
                green_y: info.mastering_green_y as f64 * 0.00002,
                blue_x: info.mastering_blue_x as f64 * 0.00002,
                blue_y: info.mastering_blue_y as f64 * 0.00002,
                mastering_max_dl: info.mastering_max_dl as f64 * 0.0001,
                mastering_min_dl: info.mastering_min_dl as f64 * 0.0001,
            });
        }
        None
    }

    /// `png_get_eXIf`: always warns and returns 0.
    // C: pngget.c:png_get_eXIf
    pub fn get_eXIf(&mut self) -> u32 {
        self.warning("png_get_eXIf does not work; use png_get_eXIf_1");
        0
    }

    /// `png_get_eXIf_1`: `(num_exif, exif)`.
    // C: pngget.c:png_get_eXIf_1
    pub fn get_eXIf_1<'a>(&self, info: &'a Info) -> Option<(u32, &'a [u8])> {
        if info.valid & PNG_INFO_eXIf != 0 {
            return Some((info.num_exif, &info.exif));
        }
        None
    }

    // C: pngget.c:png_get_hIST
    pub fn get_hIST<'a>(&self, info: &'a Info) -> Option<&'a [u16]> {
        if info.valid & PNG_INFO_hIST != 0 {
            return Some(&info.hist);
        }
        None
    }

    /// `png_get_IHDR`: always returns the header values, then runs `png_check_IHDR` on them (which may warn/error).
    // C: pngget.c:png_get_IHDR
    pub fn get_IHDR(&mut self, info: &Info) -> Result<Ihdr> {
        let r = Ihdr {
            width: info.width,
            height: info.height,
            bit_depth: info.bit_depth as i32,
            color_type: info.color_type as i32,
            interlace_type: info.interlace_type as i32,
            compression_type: info.compression_type as i32,
            filter_type: info.filter_type as i32,
        };
        // This is redundant if all values were assigned in png_set_IHDR(); the check is repeated anyhow.
        self.br_check_ihdr(
            info.width,
            info.height,
            info.bit_depth as i32,
            info.color_type as i32,
            info.interlace_type as i32,
            info.compression_type as i32,
            info.filter_type as i32,
        )?;
        Ok(r)
    }

    /// `png_get_oFFs`: `(offset_x, offset_y, unit_type)`.
    // C: pngget.c:png_get_oFFs
    pub fn get_oFFs(&self, info: &Info) -> Option<(i32, i32, i32)> {
        if info.valid & PNG_INFO_oFFs != 0 {
            return Some((info.x_offset, info.y_offset, info.offset_unit_type as i32));
        }
        None
    }

    // C: pngget.c:png_get_pCAL
    pub fn get_pCAL<'a>(&self, info: &'a Info) -> Option<PcalRef<'a>> {
        if info.valid & PNG_INFO_pCAL != 0 {
            return Some(PcalRef {
                purpose: &info.pcal_purpose,
                x0: info.pcal_x0,
                x1: info.pcal_x1,
                pcal_type: info.pcal_type as i32,
                nparams: info.pcal_nparams as i32,
                units: &info.pcal_units,
                params: &info.pcal_params,
            });
        }
        None
    }

    /// `png_get_sCAL_fixed`: `(unit, width, height)`; `png_fixed()` raises an error when the value does not fit.
    // C: pngget.c:png_get_sCAL_fixed
    pub fn get_sCAL_fixed(&mut self, info: &Info) -> Result<Option<(i32, i32, i32)>> {
        if info.valid & PNG_INFO_sCAL != 0 {
            let unit = info.scal_unit as i32;
            let w = self.br_fixed(atof(&info.scal_s_width), "sCAL width")?;
            let h = self.br_fixed(atof(&info.scal_s_height), "sCAL height")?;
            return Ok(Some((unit, w, h)));
        }
        Ok(None)
    }

    // C: pngget.c:png_get_sCAL
    pub fn get_sCAL(&self, info: &Info) -> Option<(i32, f64, f64)> {
        if info.valid & PNG_INFO_sCAL != 0 {
            return Some((
                info.scal_unit as i32,
                atof(&info.scal_s_width),
                atof(&info.scal_s_height),
            ));
        }
        None
    }

    // C: pngget.c:png_get_sCAL_s
    pub fn get_sCAL_s<'a>(&self, info: &'a Info) -> Option<(i32, &'a [u8], &'a [u8])> {
        if info.valid & PNG_INFO_sCAL != 0 {
            return Some((
                info.scal_unit as i32,
                &info.scal_s_width,
                &info.scal_s_height,
            ));
        }
        None
    }

    /// `png_get_pHYs`: `(res_x, res_y, unit_type)`.
    // C: pngget.c:png_get_pHYs
    pub fn get_pHYs(&self, info: &Info) -> Option<(u32, u32, i32)> {
        if info.valid & PNG_INFO_pHYs != 0 {
            return Some((
                info.x_pixels_per_unit,
                info.y_pixels_per_unit,
                info.phys_unit_type as i32,
            ));
        }
        None
    }

    /// `png_get_PLTE`: the palette buffer (256 entries once set by `png_set_PLTE`) and `num_palette`.
    // C: pngget.c:png_get_PLTE
    pub fn get_PLTE<'a>(&self, info: &'a Info) -> Option<(&'a [Color], i32)> {
        if info.valid & PNG_INFO_PLTE != 0 {
            return Some((&info.palette, info.num_palette as i32));
        }
        None
    }

    // C: pngget.c:png_get_sBIT
    pub fn get_sBIT<'a>(&self, info: &'a Info) -> Option<&'a Color8> {
        if info.valid & PNG_INFO_sBIT != 0 {
            return Some(&info.sig_bit);
        }
        None
    }

    /// `png_get_text`: the text array (its length is the C return value and `*num_text`).
    // C: pngget.c:png_get_text
    pub fn get_text<'a>(&self, info: &'a Info) -> &'a [Text] {
        &info.text
    }

    // C: pngget.c:png_get_tIME
    pub fn get_tIME<'a>(&self, info: &'a Info) -> Option<&'a Time> {
        if info.valid & PNG_INFO_tIME != 0 {
            return Some(&info.mod_time);
        }
        None
    }

    // C: pngget.c:png_get_tRNS
    pub fn get_tRNS<'a>(&self, info: &'a Info) -> Option<TrnsRef<'a>> {
        if info.valid & PNG_INFO_tRNS != 0 {
            let trans_alpha =
                if info.color_type == PNG_COLOR_TYPE_PALETTE && !info.trans_alpha.is_empty() {
                    Some(&info.trans_alpha[..])
                } else {
                    None
                };
            return Some(TrnsRef {
                trans_alpha,
                num_trans: info.num_trans as i32,
                trans_color: &info.trans_color,
            });
        }
        None
    }

    /// `png_get_unknown_chunks`: the array (its length is the C return value).
    // C: pngget.c:png_get_unknown_chunks
    pub fn get_unknown_chunks<'a>(&self, info: &'a Info) -> &'a [UnknownChunk] {
        &info.unknown_chunks
    }

    // C: pngget.c:png_get_rgb_to_gray_status
    pub fn get_rgb_to_gray_status(&self) -> u8 {
        self.rgb_to_gray_status
    }

    // C: pngget.c:png_get_user_chunk_ptr
    pub fn get_user_chunk_ptr(&self) -> usize {
        self.user_chunk_ptr
    }

    // C: pngget.c:png_get_compression_buffer_size
    pub fn get_compression_buffer_size(&self) -> usize {
        if self.mode & PNG_IS_READ_STRUCT != 0 {
            self.idat_read_size
        } else {
            self.zbuffer_size
        }
    }

    // C: pngget.c:png_get_user_width_max
    pub fn get_user_width_max(&self) -> u32 {
        self.user_width_max
    }

    // C: pngget.c:png_get_user_height_max
    pub fn get_user_height_max(&self) -> u32 {
        self.user_height_max
    }

    // C: pngget.c:png_get_chunk_cache_max
    pub fn get_chunk_cache_max(&self) -> u32 {
        self.user_chunk_cache_max
    }

    // C: pngget.c:png_get_chunk_malloc_max
    pub fn get_chunk_malloc_max(&self) -> usize {
        self.user_chunk_malloc_max
    }

    // C: pngget.c:png_get_io_state
    pub fn get_io_state(&self) -> u32 {
        self.io_state
    }

    // C: pngget.c:png_get_io_chunk_type
    pub fn get_io_chunk_type(&self) -> u32 {
        self.chunk_name
    }

    // C: pngget.c:png_get_palette_max
    pub fn get_palette_max(&self, _info: &Info) -> i32 {
        self.num_palette_max
    }
}

/// `png_float(png_ptr, fixed, s)`: `.00001 * fixed`.
// C: pngpriv.h:png_float
#[inline]
pub(crate) fn png_float(fixed: i32) -> f64 {
    0.00001 * fixed as f64
}

/// `ppi_from_ppm`: pixels per meter to pixels per inch (`*(2.54/100)`), 0 on overflow.
// C: pngget.c:ppi_from_ppm
fn ppi_from_ppm(ppm: u32) -> u32 {
    if ppm <= PNG_UINT_31_MAX {
        if let Some(result) = muldiv(ppm as i32, 127, 5000) {
            return result as u32;
        }
    }
    0
}

/// C `atof()` on a byte string: skips leading white space, parses the longest valid decimal floating-point prefix
/// (`[+-]digits[.digits][(e|E)[+-]digits]`) and returns 0.0 when there is none. (libpng only feeds it strings that
/// passed `png_check_fp_string`, so the `inf`/`nan`/hex forms of glibc's `strtod` cannot occur.)
// C: stdlib atof
pub(crate) fn atof(s: &[u8]) -> f64 {
    let n = s.len();
    let mut i = 0;
    while i < n && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let start = i;
    if i < n && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < n && s[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < n && s[i] == b'.' {
        i += 1;
        while i < n && s[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    if i < n && (s[i] == b'e' || s[i] == b'E') {
        let mut j = i + 1;
        if j < n && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        let es = j;
        while j < n && s[j].is_ascii_digit() {
            j += 1;
        }
        if j > es {
            i = j;
        }
    }
    std::str::from_utf8(&s[start..i])
        .ok()
        .and_then(|t| t.parse::<f64>().ok())
        .unwrap_or(0.0)
}
