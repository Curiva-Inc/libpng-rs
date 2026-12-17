//! pngset.c: the `png_set_*` setters. Methods are `Png::set_xxx(&mut self, info: &mut Info, ..)`; a setter returns
//! `Result` iff the C can raise an error through it (png_error, png_app_error, png_chunk_report, png_fixed, ...).
//! C strings (`char *`) are byte slices; like the C `strlen()` calls they are cut at the first NUL. NULL
//! arguments that the C tests for are `Option`s (`*_opt` variants) or empty slices where noted.
// C: pngset.c

use crate::consts::*;
use crate::error::{WarningParams, PNG_NUMBER_FORMAT_02X};
use crate::mem::{
    check_fp_string, xy_from_xyz, SIZEOF_PNG_SPLT, SIZEOF_PNG_TEXT, SIZEOF_PNG_UNKNOWN_CHUNK,
};
use crate::types::*;

/// `PNG_sCAL_PRECISION`
const PNG_SCAL_PRECISION: i32 = 5;
/// `PNG_sCAL_MAX_DIGITS` (+1 for the NUL: the size of the C `swidth`/`sheight` buffers)
const PNG_SCAL_MAX_DIGITS: usize = PNG_SCAL_PRECISION as usize + 1 + 1 + 10;
/// `ZLIB_IO_MAX`: `(uInt)-1`
const ZLIB_IO_MAX: usize = u32::MAX as usize;
/// `sizeof(png_sPLT_entry)`
const SIZEOF_PNG_SPLT_ENTRY: usize = 10;

/// The bytes of `s` before the first NUL (C `strlen` view).
fn cstr(s: &[u8]) -> &[u8] {
    match s.iter().position(|&b| b == 0) {
        Some(n) => &s[..n],
        None => s,
    }
}

impl Png {
    // C: pngset.c:png_set_bKGD
    pub fn set_bKGD(&mut self, info: &mut Info, background: &Color16) {
        info.background = *background;
        info.valid |= PNG_INFO_bKGD;
    }

    // C: pngset.c:png_set_cHRM_fixed
    pub fn set_cHRM_fixed(
        &mut self,
        info: &mut Info,
        white_x: i32,
        white_y: i32,
        red_x: i32,
        red_y: i32,
        green_x: i32,
        green_y: i32,
        blue_x: i32,
        blue_y: i32,
    ) {
        info.chrm.redx = red_x;
        info.chrm.redy = red_y;
        info.chrm.greenx = green_x;
        info.chrm.greeny = green_y;
        info.chrm.bluex = blue_x;
        info.chrm.bluey = blue_y;
        info.chrm.whitex = white_x;
        info.chrm.whitey = white_y;

        info.valid |= PNG_INFO_cHRM;
    }

    // C: pngset.c:png_set_cHRM_XYZ_fixed
    pub fn set_cHRM_XYZ_fixed(
        &mut self,
        info: &mut Info,
        red_x: i32,
        red_y: i32,
        red_z: i32,
        green_x: i32,
        green_y: i32,
        green_z: i32,
        blue_x: i32,
        blue_y: i32,
        blue_z: i32,
    ) -> Result<()> {
        let xyz = Xyz {
            red_x,
            red_y,
            red_z,
            green_x,
            green_y,
            green_z,
            blue_x,
            blue_y,
            blue_z,
        };
        match xy_from_xyz(&xyz) {
            Some(xy) => {
                info.chrm = xy;
                info.valid |= PNG_INFO_cHRM;
                Ok(())
            }
            None => self.app_error("invalid cHRM XYZ"),
        }
    }

    // C: pngset.c:png_set_cHRM
    pub fn set_cHRM(
        &mut self,
        info: &mut Info,
        white_x: f64,
        white_y: f64,
        red_x: f64,
        red_y: f64,
        green_x: f64,
        green_y: f64,
        blue_x: f64,
        blue_y: f64,
    ) -> Result<()> {
        // C evaluates the png_fixed() arguments in an unspecified order; this port goes right to left (gcc).
        let by = self.br_fixed(blue_y, "cHRM Blue Y")?;
        let bx = self.br_fixed(blue_x, "cHRM Blue X")?;
        let gy = self.br_fixed(green_y, "cHRM Green Y")?;
        let gx = self.br_fixed(green_x, "cHRM Green X")?;
        let ry = self.br_fixed(red_y, "cHRM Red Y")?;
        let rx = self.br_fixed(red_x, "cHRM Red X")?;
        let wy = self.br_fixed(white_y, "cHRM White Y")?;
        let wx = self.br_fixed(white_x, "cHRM White X")?;
        self.set_cHRM_fixed(info, wx, wy, rx, ry, gx, gy, bx, by);
        Ok(())
    }

    // C: pngset.c:png_set_cHRM_XYZ
    pub fn set_cHRM_XYZ(
        &mut self,
        info: &mut Info,
        red_x: f64,
        red_y: f64,
        red_z: f64,
        green_x: f64,
        green_y: f64,
        green_z: f64,
        blue_x: f64,
        blue_y: f64,
        blue_z: f64,
    ) -> Result<()> {
        let bz = self.br_fixed(blue_z, "cHRM Blue Z")?;
        let by = self.br_fixed(blue_y, "cHRM Blue Y")?;
        let bx = self.br_fixed(blue_x, "cHRM Blue X")?;
        let gz = self.br_fixed(green_z, "cHRM Green Z")?;
        let gy = self.br_fixed(green_y, "cHRM Green Y")?;
        let gx = self.br_fixed(green_x, "cHRM Green X")?;
        let rz = self.br_fixed(red_z, "cHRM Red Z")?;
        let ry = self.br_fixed(red_y, "cHRM Red Y")?;
        let rx = self.br_fixed(red_x, "cHRM Red X")?;
        self.set_cHRM_XYZ_fixed(info, rx, ry, rz, gx, gy, gz, bx, by, bz)
    }

    // C: pngset.c:png_set_cICP
    pub fn set_cICP(
        &mut self,
        info: &mut Info,
        colour_primaries: u8,
        transfer_function: u8,
        matrix_coefficients: u8,
        video_full_range_flag: u8,
    ) {
        info.cicp_colour_primaries = colour_primaries;
        info.cicp_transfer_function = transfer_function;
        info.cicp_matrix_coefficients = matrix_coefficients;
        info.cicp_video_full_range_flag = video_full_range_flag;

        if info.cicp_matrix_coefficients != 0 {
            self.warning("Invalid cICP matrix coefficients");
            return;
        }

        info.valid |= PNG_INFO_cICP;
    }

    /// The values are in cd/m2 (nits) scaled by 10,000.
    // C: pngset.c:png_set_cLLI_fixed
    pub fn set_cLLI_fixed(&mut self, info: &mut Info, max_cll: u32, max_fall: u32) -> Result<()> {
        // Check the light level range:
        if max_cll > 0x7FFF_FFFF || max_fall > 0x7FFF_FFFF {
            return self.chunk_report("cLLI light level exceeds PNG limit", PNG_CHUNK_WRITE_ERROR);
        }

        info.max_cll = max_cll;
        info.max_fall = max_fall;
        info.valid |= PNG_INFO_cLLI;
        Ok(())
    }

    // C: pngset.c:png_set_cLLI
    pub fn set_cLLI(&mut self, info: &mut Info, max_cll: f64, max_fall: f64) -> Result<()> {
        let f = self.br_fixed_itu(max_fall, "png_set_cLLI(maxFALL)")?;
        let c = self.br_fixed_itu(max_cll, "png_set_cLLI(maxCLL)")?;
        self.set_cLLI_fixed(info, c, f)
    }

    // C: pngset.c:png_set_mDCV_fixed
    pub fn set_mDCV_fixed(
        &mut self,
        info: &mut Info,
        white_x: i32,
        white_y: i32,
        red_x: i32,
        red_y: i32,
        green_x: i32,
        green_y: i32,
        blue_x: i32,
        blue_y: i32,
        max_dl: u32,
        min_dl: u32,
    ) -> Result<()> {
        // Check the input values to ensure they are in the expected range:
        let mut error = false;
        let rx = itu_fixed_16(&mut error, red_x);
        let ry = itu_fixed_16(&mut error, red_y);
        let gx = itu_fixed_16(&mut error, green_x);
        let gy = itu_fixed_16(&mut error, green_y);
        let bx = itu_fixed_16(&mut error, blue_x);
        let by = itu_fixed_16(&mut error, blue_y);
        let wx = itu_fixed_16(&mut error, white_x);
        let wy = itu_fixed_16(&mut error, white_y);

        if error {
            return self.chunk_report(
                "mDCV chromaticities outside representable range",
                PNG_CHUNK_WRITE_ERROR,
            );
        }

        // Check the light level range:
        if max_dl > 0x7FFF_FFFF || min_dl > 0x7FFF_FFFF {
            return self.chunk_report(
                "mDCV display light level exceeds PNG limit",
                PNG_CHUNK_WRITE_ERROR,
            );
        }

        // All values are safe, the settings are accepted.
        info.mastering_red_x = rx;
        info.mastering_red_y = ry;
        info.mastering_green_x = gx;
        info.mastering_green_y = gy;
        info.mastering_blue_x = bx;
        info.mastering_blue_y = by;
        info.mastering_white_x = wx;
        info.mastering_white_y = wy;
        info.mastering_max_dl = max_dl;
        info.mastering_min_dl = min_dl;
        info.valid |= PNG_INFO_mDCV;
        Ok(())
    }

    // C: pngset.c:png_set_mDCV
    pub fn set_mDCV(
        &mut self,
        info: &mut Info,
        white_x: f64,
        white_y: f64,
        red_x: f64,
        red_y: f64,
        green_x: f64,
        green_y: f64,
        blue_x: f64,
        blue_y: f64,
        max_dl: f64,
        min_dl: f64,
    ) -> Result<()> {
        let mn = self.br_fixed_itu(min_dl, "png_set_mDCV(minDL)")?;
        let mx = self.br_fixed_itu(max_dl, "png_set_mDCV(maxDL)")?;
        let by = self.br_fixed(blue_y, "png_set_mDCV(blue(y))")?;
        let bx = self.br_fixed(blue_x, "png_set_mDCV(blue(x))")?;
        let gy = self.br_fixed(green_y, "png_set_mDCV(green(y))")?;
        let gx = self.br_fixed(green_x, "png_set_mDCV(green(x))")?;
        let ry = self.br_fixed(red_y, "png_set_mDCV(red(y))")?;
        let rx = self.br_fixed(red_x, "png_set_mDCV(red(x))")?;
        let wy = self.br_fixed(white_y, "png_set_mDCV(white(y))")?;
        let wx = self.br_fixed(white_x, "png_set_mDCV(white(x))")?;
        self.set_mDCV_fixed(info, wx, wy, rx, ry, gx, gy, bx, by, mx, mn)
    }

    /// `png_set_eXIf`: always warns (use `set_eXIf_1`).
    // C: pngset.c:png_set_eXIf
    pub fn set_eXIf(&mut self) {
        self.warning("png_set_eXIf does not work; use png_set_eXIf_1");
    }

    /// `png_set_eXIf_1`: `num_exif` is `exif.len()`.
    // C: pngset.c:png_set_eXIf_1
    pub fn set_eXIf_1(&mut self, info: &mut Info, exif: &[u8]) {
        if self.mode & PNG_WROTE_eXIf != 0 {
            return;
        }

        let num_exif = exif.len();
        let mut new_exif = match self.malloc_warn(num_exif) {
            Some(v) => v,
            None => {
                self.warning("Insufficient memory for eXIf chunk data");
                return;
            }
        };

        new_exif.copy_from_slice(exif);

        self.br_free_data(info, PNG_FREE_EXIF, 0);

        info.num_exif = num_exif as u32;
        info.exif = new_exif;
        info.free_me |= PNG_FREE_EXIF;
        info.valid |= PNG_INFO_eXIf;
    }

    // C: pngset.c:png_set_gAMA_fixed
    pub fn set_gAMA_fixed(&mut self, info: &mut Info, file_gamma: i32) {
        info.gamma = file_gamma;
        info.valid |= PNG_INFO_gAMA;
    }

    // C: pngset.c:png_set_gAMA
    pub fn set_gAMA(&mut self, info: &mut Info, file_gamma: f64) -> Result<()> {
        let g = self.br_fixed(file_gamma, "png_set_gAMA")?;
        self.set_gAMA_fixed(info, g);
        Ok(())
    }

    /// `png_set_hIST`: the first `info.num_palette` entries of `hist` are stored (the array is 256 entries long).
    // C: pngset.c:png_set_hIST
    pub fn set_hIST(&mut self, info: &mut Info, hist: &[u16]) {
        if info.num_palette == 0 || info.num_palette as u32 > PNG_MAX_PALETTE_LENGTH {
            self.warning("Invalid palette size, hIST allocation skipped");
            return;
        }

        // Snapshot the caller's hist before freeing (getter-to-setter aliasing).
        let n = info.num_palette as usize;
        let mut safe_hist = [0u16; PNG_MAX_PALETTE_LENGTH as usize];
        for (d, s) in safe_hist.iter_mut().zip(hist.iter()).take(n) {
            *d = *s;
        }

        self.br_free_data(info, PNG_FREE_HIST, 0);

        // Changed from info->num_palette to PNG_MAX_PALETTE_LENGTH in version 1.2.1
        info.hist = Vec::new();
        if self
            .malloc_warn(PNG_MAX_PALETTE_LENGTH as usize * 2)
            .is_none()
        {
            self.warning("Insufficient memory for hIST chunk data");
            return;
        }
        let mut h = vec![0u16; PNG_MAX_PALETTE_LENGTH as usize];
        h[..n].copy_from_slice(&safe_hist[..n]);
        info.hist = h;

        info.free_me |= PNG_FREE_HIST;
        info.valid |= PNG_INFO_hIST;
    }

    /// `png_set_IHDR`: the image header. `color_type` is a `PNG_COLOR_TYPE_*`, `interlace_type`
    /// `PNG_INTERLACE_NONE` or `PNG_INTERLACE_ADAM7`; the last two are `PNG_COMPRESSION_TYPE_BASE` and
    /// `PNG_FILTER_TYPE_BASE` (both 0). An invalid combination is the error "Invalid IHDR data".
    // C: pngset.c:png_set_IHDR
    pub fn set_IHDR(
        &mut self,
        info: &mut Info,
        width: u32,
        height: u32,
        bit_depth: i32,
        color_type: i32,
        interlace_type: i32,
        compression_type: i32,
        filter_type: i32,
    ) -> Result<()> {
        info.width = width;
        info.height = height;
        info.bit_depth = bit_depth as u8;
        info.color_type = color_type as u8;
        info.compression_type = compression_type as u8;
        info.filter_type = filter_type as u8;
        info.interlace_type = interlace_type as u8;

        self.br_check_ihdr(
            info.width,
            info.height,
            info.bit_depth as i32,
            info.color_type as i32,
            info.interlace_type as i32,
            info.compression_type as i32,
            info.filter_type as i32,
        )?;

        if info.color_type == PNG_COLOR_TYPE_PALETTE {
            info.channels = 1;
        } else if info.color_type & PNG_COLOR_MASK_COLOR != 0 {
            info.channels = 3;
        } else {
            info.channels = 1;
        }

        if info.color_type & PNG_COLOR_MASK_ALPHA != 0 {
            info.channels += 1;
        }

        info.pixel_depth = (info.channels as u32 * info.bit_depth as u32) as u8;

        info.rowbytes = png_rowbytes(info.pixel_depth as usize, width as usize);
        Ok(())
    }

    // C: pngset.c:png_set_oFFs
    pub fn set_oFFs(&mut self, info: &mut Info, offset_x: i32, offset_y: i32, unit_type: i32) {
        info.x_offset = offset_x;
        info.y_offset = offset_y;
        info.offset_unit_type = unit_type as u8;
        info.valid |= PNG_INFO_oFFs;
    }

    /// `png_set_pCAL`: `params` holds the `nparams` strings (`nparams > 0` with an empty `params` is the C
    /// `params == NULL` early return; a slice shorter than `nparams` makes the missing ones NULL).
    // C: pngset.c:png_set_pCAL
    pub fn set_pCAL(
        &mut self,
        info: &mut Info,
        purpose: &[u8],
        x0: i32,
        x1: i32,
        pcal_type: i32,
        nparams: i32,
        units: &[u8],
        params: &[&[u8]],
    ) -> Result<()> {
        if nparams > 0 && params.is_empty() {
            return Ok(());
        }

        let purpose = cstr(purpose);
        let units = cstr(units);
        let mut length = purpose.len() + 1;

        // TODO (C): validate format of calibration name and unit name

        // Check that the type matches the specification.
        if !(0..=3).contains(&pcal_type) {
            return self.chunk_report("Invalid pCAL equation type", PNG_CHUNK_WRITE_ERROR);
        }

        if !(0..=255).contains(&nparams) {
            return self.chunk_report("Invalid pCAL parameter count", PNG_CHUNK_WRITE_ERROR);
        }

        // Validate params[nparams]
        for i in 0..nparams as usize {
            match params.get(i) {
                Some(p) if check_fp_string(cstr(p)) => {}
                _ => {
                    return self
                        .chunk_report("Invalid format for pCAL parameter", PNG_CHUNK_WRITE_ERROR);
                }
            }
        }

        info.pcal_purpose = Vec::new();
        if self.malloc_warn(length).is_none() {
            return self.chunk_report(
                "Insufficient memory for pCAL purpose",
                PNG_CHUNK_WRITE_ERROR,
            );
        }
        info.pcal_purpose = purpose.to_vec();

        info.free_me |= PNG_FREE_PCAL;

        info.pcal_x0 = x0;
        info.pcal_x1 = x1;
        info.pcal_type = pcal_type as u8;
        info.pcal_nparams = nparams as u8;

        length = units.len() + 1;

        info.pcal_units = Vec::new();
        if self.malloc_warn(length).is_none() {
            self.warning("Insufficient memory for pCAL units");
            return Ok(());
        }
        info.pcal_units = units.to_vec();

        info.pcal_params = Vec::new();
        if self
            .malloc_warn((nparams as u32 as usize + 1) * 8)
            .is_none()
        {
            self.warning("Insufficient memory for pCAL params");
            return Ok(());
        }
        info.pcal_params = vec![Vec::new(); nparams as usize];

        for i in 0..nparams as usize {
            let p = cstr(params[i]);
            length = p.len() + 1;

            if self.malloc_warn(length).is_none() {
                self.warning("Insufficient memory for pCAL parameter");
                return Ok(());
            }
            info.pcal_params[i] = p.to_vec();
        }

        info.valid |= PNG_INFO_pCAL;
        Ok(())
    }

    // C: pngset.c:png_set_sCAL_s
    pub fn set_sCAL_s(
        &mut self,
        info: &mut Info,
        unit: i32,
        swidth: &[u8],
        sheight: &[u8],
    ) -> Result<()> {
        // Double check the unit (should never get here with an invalid unit unless this is an API call.)
        if unit != 1 && unit != 2 {
            return Err(self.error("Invalid sCAL unit"));
        }

        let swidth = cstr(swidth);
        if swidth.is_empty() || swidth[0] == 45 /* '-' */ || !check_fp_string(swidth) {
            return Err(self.error("Invalid sCAL width"));
        }

        let sheight = cstr(sheight);
        if sheight.is_empty() || sheight[0] == 45 /* '-' */ || !check_fp_string(sheight) {
            return Err(self.error("Invalid sCAL height"));
        }

        info.scal_unit = unit as u8;

        info.scal_s_width = Vec::new();
        if self.malloc_warn(swidth.len() + 1).is_none() {
            self.warning("Memory allocation failed while processing sCAL");
            return Ok(());
        }
        info.scal_s_width = swidth.to_vec();

        info.scal_s_height = Vec::new();
        if self.malloc_warn(sheight.len() + 1).is_none() {
            info.scal_s_width = Vec::new();

            self.warning("Memory allocation failed while processing sCAL");
            return Ok(());
        }
        info.scal_s_height = sheight.to_vec();

        info.free_me |= PNG_FREE_SCAL;
        info.valid |= PNG_INFO_sCAL;
        Ok(())
    }

    // C: pngset.c:png_set_sCAL
    pub fn set_sCAL(&mut self, info: &mut Info, unit: i32, width: f64, height: f64) -> Result<()> {
        // Check the arguments.
        if width <= 0.0 {
            self.warning("Invalid sCAL width ignored");
        } else if height <= 0.0 {
            self.warning("Invalid sCAL height ignored");
        } else {
            // Convert 'width' and 'height' to ASCII.
            let swidth =
                self.br_ascii_from_fp(PNG_SCAL_MAX_DIGITS + 1, width, PNG_SCAL_PRECISION)?;
            let sheight =
                self.br_ascii_from_fp(PNG_SCAL_MAX_DIGITS + 1, height, PNG_SCAL_PRECISION)?;

            self.set_sCAL_s(info, unit, &swidth, &sheight)?;
        }
        Ok(())
    }

    // C: pngset.c:png_set_sCAL_fixed
    pub fn set_sCAL_fixed(
        &mut self,
        info: &mut Info,
        unit: i32,
        width: i32,
        height: i32,
    ) -> Result<()> {
        // Check the arguments.
        if width <= 0 {
            self.warning("Invalid sCAL width ignored");
        } else if height <= 0 {
            self.warning("Invalid sCAL height ignored");
        } else {
            // Convert 'width' and 'height' to ASCII.
            let swidth = self.br_ascii_from_fixed(PNG_SCAL_MAX_DIGITS + 1, width)?;
            let sheight = self.br_ascii_from_fixed(PNG_SCAL_MAX_DIGITS + 1, height)?;

            self.set_sCAL_s(info, unit, &swidth, &sheight)?;
        }
        Ok(())
    }

    // C: pngset.c:png_set_pHYs
    pub fn set_pHYs(&mut self, info: &mut Info, res_x: u32, res_y: u32, unit_type: i32) {
        info.x_pixels_per_unit = res_x;
        info.y_pixels_per_unit = res_y;
        info.phys_unit_type = unit_type as u8;
        info.valid |= PNG_INFO_pHYs;
    }

    /// `png_set_PLTE`: `num_palette` is the C count; `palette` provides the entries (an empty slice with
    /// `num_palette > 0` is the C NULL palette). Both `info.palette` and `png.palette` get independent 256-entry
    /// zero-filled buffers.
    // C: pngset.c:png_set_PLTE
    pub fn set_PLTE(&mut self, info: &mut Info, palette: &[Color], num_palette: i32) -> Result<()> {
        let max_palette_length: u32 = if info.color_type == PNG_COLOR_TYPE_PALETTE {
            1u32.checked_shl(info.bit_depth as u32).unwrap_or(0)
        } else {
            PNG_MAX_PALETTE_LENGTH
        };

        if num_palette < 0 || num_palette > max_palette_length as i32 {
            if info.color_type == PNG_COLOR_TYPE_PALETTE {
                return Err(self.error("Invalid palette length"));
            } else {
                self.warning("Invalid palette length");
                return Ok(());
            }
        }

        if (num_palette > 0 && palette.is_empty())
            || (num_palette == 0
                && (self.mng_features_permitted & PNG_FLAG_MNG_EMPTY_PLTE as u32) == 0)
        {
            return Err(self.error("Invalid palette"));
        }

        // Snapshot the caller's palette before freeing (getter-to-setter aliasing).
        let n = num_palette as usize;
        let mut safe_palette = [Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
        if n > 0 {
            for (d, s) in safe_palette.iter_mut().zip(palette.iter()).take(n) {
                *d = *s;
            }
        }

        self.br_free_data(info, PNG_FREE_PLTE, 0);

        // Independent zero-filled buffers for info and png (png_calloc: "Out of memory" on failure).
        self.palette = Vec::new();
        self.calloc(PNG_MAX_PALETTE_LENGTH as usize * 3)?;
        self.palette = vec![Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
        info.palette = Vec::new();
        self.calloc(PNG_MAX_PALETTE_LENGTH as usize * 3)?;
        info.palette = vec![Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
        let np = num_palette as u16;
        self.num_palette = np;
        info.num_palette = np;

        if n > 0 {
            info.palette[..n].copy_from_slice(&safe_palette[..n]);
            self.palette[..n].copy_from_slice(&safe_palette[..n]);
        }

        info.free_me |= PNG_FREE_PLTE;
        info.valid |= PNG_INFO_PLTE;
        Ok(())
    }

    // C: pngset.c:png_set_sBIT
    pub fn set_sBIT(&mut self, info: &mut Info, sig_bit: &Color8) {
        info.sig_bit = *sig_bit;
        info.valid |= PNG_INFO_sBIT;
    }

    // C: pngset.c:png_set_sRGB
    pub fn set_sRGB(&mut self, info: &mut Info, srgb_intent: i32) {
        info.rendering_intent = srgb_intent;
        info.valid |= PNG_INFO_sRGB;
    }

    // C: pngset.c:png_set_sRGB_gAMA_and_cHRM
    pub fn set_sRGB_gAMA_and_cHRM(&mut self, info: &mut Info, srgb_intent: i32) {
        self.set_sRGB(info, srgb_intent);

        self.set_gAMA_fixed(info, PNG_GAMMA_sRGB_INVERSE);

        self.set_cHRM_fixed(
            info, // color      x       y
            31270, 32900, // white
            64000, 33000, // red
            30000, 60000, // green
            15000, 6000, // blue
        );
    }

    /// `png_set_iCCP`: `proflen` is `profile.len()`.
    // C: pngset.c:png_set_iCCP
    pub fn set_iCCP(
        &mut self,
        info: &mut Info,
        name: &[u8],
        compression_type: i32,
        profile: &[u8],
    ) -> Result<()> {
        if compression_type != PNG_COMPRESSION_TYPE_BASE as i32 {
            self.app_error("Invalid iCCP compression method")?;
        }

        let name = cstr(name);
        let length = name.len() + 1;
        if self.malloc_warn(length).is_none() {
            return self.benign_error("Insufficient memory to process iCCP chunk");
        }
        let new_iccp_name = name.to_vec();

        let proflen = profile.len();
        if self.malloc_warn(proflen).is_none() {
            drop(new_iccp_name);
            return self.benign_error("Insufficient memory to process iCCP profile");
        }
        let new_iccp_profile = profile.to_vec();

        self.br_free_data(info, PNG_FREE_ICCP, 0);

        info.iccp_proflen = proflen as u32;
        info.iccp_name = new_iccp_name;
        info.iccp_profile = new_iccp_profile;
        info.free_me |= PNG_FREE_ICCP;
        info.valid |= PNG_INFO_iCCP;
        Ok(())
    }

    /// `png_set_text`: adds text chunks. [`Text::compression`] selects the chunk type:
    /// `PNG_TEXT_COMPRESSION_NONE` (tEXt), `PNG_TEXT_COMPRESSION_zTXt` (zTXt), `PNG_ITXT_COMPRESSION_NONE` /
    /// `PNG_ITXT_COMPRESSION_zTXt` (iTXt, UTF-8, with `lang` and `lang_key`).
    // C: pngset.c:png_set_text
    pub fn set_text(&mut self, info: &mut Info, text: &[Text]) -> Result<()> {
        let v: Vec<Option<&Text>> = text.iter().map(Some).collect();
        self.set_text_opt(info, &v)
    }

    /// `png_set_text` with possibly-NULL entries (`None` = an entry whose `key` is NULL).
    // C: pngset.c:png_set_text
    pub fn set_text_opt(&mut self, info: &mut Info, text: &[Option<&Text>]) -> Result<()> {
        let ret = self.set_text_2_opt(info, text)?;

        if ret != 0 {
            return Err(self.error("Insufficient memory to store text"));
        }
        Ok(())
    }

    // C: pngset.c:png_set_text_2
    pub fn set_text_2(&mut self, info: &mut Info, text: &[Text]) -> Result<i32> {
        let v: Vec<Option<&Text>> = text.iter().map(Some).collect();
        self.set_text_2_opt(info, &v)
    }

    /// `png_set_text_2` with possibly-NULL entries. `max_text` of the C is modelled by `info.text.capacity()`.
    // C: pngset.c:png_set_text_2
    pub fn set_text_2_opt(&mut self, info: &mut Info, text: &[Option<&Text>]) -> Result<i32> {
        if text.is_empty() || text.len() > i32::MAX as usize {
            return Ok(0);
        }
        let num_text = text.len() as i32;

        // Make sure we have enough space in the "text" array in info_struct to hold all of the incoming text_ptr
        // objects.
        let old_num_text = info.text.len() as i32;
        let cur_max_text = (info.text.capacity().min(i32::MAX as usize)) as i32;
        if num_text > cur_max_text - old_num_text {
            let mut max_text = old_num_text;
            let mut new_ok = false;

            // Calculate an appropriate max_text, checking for overflow.
            if num_text <= i32::MAX - max_text {
                max_text += num_text;

                // Round up to a multiple of 8
                if max_text < i32::MAX - 8 {
                    max_text = (max_text + 8) & !0x7;
                } else {
                    max_text = i32::MAX;
                }

                // Now allocate a new array and copy the old members in; this does all the overflow checks.
                let has_old = info.text.capacity() > 0;
                new_ok = self.realloc_array_check(
                    has_old,
                    old_num_text,
                    max_text - old_num_text,
                    SIZEOF_PNG_TEXT,
                )?;
                if new_ok {
                    let mut new_text: Vec<Text> = Vec::new();
                    if new_text.try_reserve_exact(max_text as usize).is_err() {
                        new_ok = false;
                    } else {
                        new_text.append(&mut info.text);
                        info.text = new_text;
                    }
                }
            }

            if !new_ok {
                self.chunk_report("too many text chunks", PNG_CHUNK_WRITE_ERROR)?;

                return Ok(1);
            }

            info.free_me |= PNG_FREE_TEXT;
        }

        for entry in text.iter() {
            let t = match entry {
                Some(t) => t,
                None => continue, // text_ptr[i].key == NULL
            };

            if t.compression < PNG_TEXT_COMPRESSION_NONE
                || t.compression >= PNG_TEXT_COMPRESSION_LAST
            {
                self.chunk_report(
                    "text compression mode is out of range",
                    PNG_CHUNK_WRITE_ERROR,
                )?;
                continue;
            }

            let key = cstr(&t.key);
            let key_len = key.len();

            let (lang_len, lang_key_len);
            if t.compression <= 0 {
                lang_len = 0;
                lang_key_len = 0;
            } else {
                // Set iTXt data
                lang_len = t.lang.as_deref().map_or(0, |l| cstr(l).len());
                lang_key_len = t.lang_key.as_deref().map_or(0, |l| cstr(l).len());
            }

            let src_text: &[u8] = t.text.as_deref().map_or(&[][..], cstr);
            let text_length;
            let compression;
            if src_text.is_empty() {
                text_length = 0;
                compression = if t.compression > 0 {
                    PNG_ITXT_COMPRESSION_NONE
                } else {
                    PNG_TEXT_COMPRESSION_NONE
                };
            } else {
                text_length = src_text.len();
                compression = t.compression;
            }

            if self
                .malloc_base(key_len + text_length + lang_len + lang_key_len + 4)
                .is_none()
            {
                self.chunk_report("text chunk: out of memory", PNG_CHUNK_WRITE_ERROR)?;

                return Ok(1);
            }

            let mut textp = Text {
                compression,
                key: key.to_vec(),
                ..Text::default()
            };

            if t.compression > 0 {
                textp.lang = Some(t.lang.as_deref().map_or(Vec::new(), |l| cstr(l).to_vec()));
                textp.lang_key = Some(
                    t.lang_key
                        .as_deref()
                        .map_or(Vec::new(), |l| cstr(l).to_vec()),
                );
            } else {
                textp.lang = None;
                textp.lang_key = None;
            }
            textp.text = Some(src_text.to_vec());

            if textp.compression > 0 {
                textp.text_length = 0;
                textp.itxt_length = text_length;
            } else {
                textp.text_length = text_length;
                textp.itxt_length = 0;
            }

            info.text.push(textp);
        }

        Ok(0)
    }

    // C: pngset.c:png_set_tIME
    pub fn set_tIME(&mut self, info: &mut Info, mod_time: &Time) {
        if self.mode & PNG_WROTE_tIME != 0 {
            return;
        }

        if mod_time.month == 0
            || mod_time.month > 12
            || mod_time.day == 0
            || mod_time.day > 31
            || mod_time.hour > 23
            || mod_time.minute > 59
            || mod_time.second > 60
        {
            self.warning("Ignoring invalid time value");

            return;
        }

        info.mod_time = *mod_time;
        info.valid |= PNG_INFO_tIME;
    }

    // C: pngset.c:png_set_tRNS
    pub fn set_tRNS(
        &mut self,
        info: &mut Info,
        trans_alpha: Option<&[u8]>,
        num_trans: i32,
        trans_color: Option<&Color16>,
    ) -> Result<()> {
        let mut num_trans = num_trans;

        if let Some(trans_alpha) = trans_alpha {
            // Snapshot the caller's trans_alpha before freeing (getter-to-setter aliasing).
            let mut safe_trans = [0u8; PNG_MAX_PALETTE_LENGTH as usize];
            let in_range = num_trans > 0 && num_trans <= PNG_MAX_PALETTE_LENGTH as i32;

            if in_range {
                for (d, s) in safe_trans
                    .iter_mut()
                    .zip(trans_alpha.iter())
                    .take(num_trans as usize)
                {
                    *d = *s;
                }
            }

            self.br_free_data(info, PNG_FREE_TRNS, 0);

            if in_range {
                let n = num_trans as usize;
                // Allocate info's copy of the transparency data, all entries fully opaque (0xff) then overwritten.
                info.trans_alpha = Vec::new();
                self.malloc(PNG_MAX_PALETTE_LENGTH as usize)?;
                let mut ta = vec![0xffu8; PNG_MAX_PALETTE_LENGTH as usize];
                ta[..n].copy_from_slice(&safe_trans[..n]);
                info.trans_alpha = ta;
                info.free_me |= PNG_FREE_TRNS;
                info.valid |= PNG_INFO_tRNS;

                // An independent copy for png_struct.
                self.trans_alpha = Vec::new();
                self.malloc(PNG_MAX_PALETTE_LENGTH as usize)?;
                let mut pa = vec![0xffu8; PNG_MAX_PALETTE_LENGTH as usize];
                pa[..n].copy_from_slice(&safe_trans[..n]);
                self.trans_alpha = pa;
            } else {
                self.trans_alpha = Vec::new();
            }
        }

        if let Some(trans_color) = trans_color {
            if info.bit_depth < 16 {
                let sample_max: i32 = (1i32 << info.bit_depth) - 1;

                if (info.color_type == PNG_COLOR_TYPE_GRAY && trans_color.gray as i32 > sample_max)
                    || (info.color_type == PNG_COLOR_TYPE_RGB
                        && (trans_color.red as i32 > sample_max
                            || trans_color.green as i32 > sample_max
                            || trans_color.blue as i32 > sample_max))
                {
                    self.warning("tRNS chunk has out-of-range samples for bit_depth");
                }
            }

            info.trans_color = *trans_color;

            if num_trans == 0 {
                num_trans = 1;
            }
        }

        info.num_trans = num_trans as u16;

        if num_trans != 0 {
            info.free_me |= PNG_FREE_TRNS;
            info.valid |= PNG_INFO_tRNS;
        }
        Ok(())
    }

    // C: pngset.c:png_set_sPLT
    pub fn set_sPLT(&mut self, info: &mut Info, entries: &[SPlt]) -> Result<()> {
        let v: Vec<Option<&SPlt>> = entries.iter().map(Some).collect();
        self.set_sPLT_opt(info, &v)
    }

    /// `png_set_sPLT` with possibly-invalid entries (`None` = name or entries pointer NULL). Like the C do/while loop,
    /// an invalid entry does not advance the input pointer (it is reported again `nentries` times).
    // C: pngset.c:png_set_sPLT
    pub fn set_sPLT_opt(&mut self, info: &mut Info, entries: &[Option<&SPlt>]) -> Result<()> {
        if entries.is_empty() || entries.len() > i32::MAX as usize {
            return Ok(());
        }
        let mut nentries = entries.len() as i32;

        // Use the internal realloc function, which checks for all the possible overflows.
        let has_old = info.splt_palettes.capacity() > 0;
        let old_num = info.splt_palettes.len() as i32;
        if !self.realloc_array_check(has_old, old_num, nentries, SIZEOF_PNG_SPLT)? {
            // Out of memory or too many chunks
            return self.chunk_report("too many sPLT chunks", PNG_CHUNK_WRITE_ERROR);
        }
        let _ = info.splt_palettes.try_reserve_exact(nentries as usize);

        info.free_me |= PNG_FREE_SPLT;

        let mut idx = 0usize;
        loop {
            let e = entries[idx];
            // Skip invalid input entries
            match e {
                None => {
                    // png_handle_sPLT doesn't do this, so this is an app error
                    self.app_error("png_set_sPLT: invalid sPLT")?;
                    // Just skip the invalid entry (`continue`: the input pointer is not advanced)
                }
                Some(e) => {
                    let name = cstr(&e.name);
                    // In the event of out-of-memory just return - there's no point keeping on trying.
                    if self.malloc_base(name.len() + 1).is_none() {
                        break;
                    }

                    // png_malloc_array produces no warnings; a png_chunk_report is used below on failure.
                    if !self.malloc_array_check(e.entries.len() as i32, SIZEOF_PNG_SPLT_ENTRY)? {
                        break;
                    }

                    info.splt_palettes.push(SPlt {
                        name: name.to_vec(),
                        depth: e.depth,
                        entries: e.entries.clone(),
                    });
                    info.valid |= PNG_INFO_sPLT;
                    idx += 1;
                }
            }
            nentries -= 1;
            if nentries == 0 {
                break;
            }
        }

        if nentries > 0 {
            self.chunk_report("sPLT out of memory", PNG_CHUNK_WRITE_ERROR)?;
        }
        Ok(())
    }

    // C: pngset.c:check_location
    fn check_location(&mut self, location: i32) -> Result<u8> {
        let mask = (PNG_HAVE_IHDR | PNG_HAVE_PLTE | PNG_AFTER_IDAT) as i32;
        let mut location = location & mask;

        // New in 1.6.0; copy the location and check it.
        if location == 0 && self.mode & PNG_IS_READ_STRUCT == 0 {
            // Write struct, so unknown chunks come from the app
            self.app_warning("png_set_unknown_chunks now expects a valid location")?;
            // Use the old behavior
            location = (self.mode as i32 & mask) as u8 as i32;
        }

        // This need not be an internal error - if the app calls png_set_unknown_chunks on a read pointer it must
        // get the location right.
        if location == 0 {
            return Err(self.error("invalid location in png_set_unknown_chunks"));
        }

        // Now reduce the location to the top-most set bit by removing each least significant bit in turn.
        while location != location.isolate_lowest_one() {
            location &= !location.isolate_lowest_one();
        }

        Ok(location as u8)
    }

    // C: pngset.c:png_set_unknown_chunks
    pub fn set_unknown_chunks(&mut self, info: &mut Info, unknowns: &[UnknownChunk]) -> Result<()> {
        if unknowns.is_empty() || unknowns.len() > i32::MAX as usize {
            return Ok(());
        }

        // png_chunk_report is used to provide behavior appropriate to read or write.
        let has_old = info.unknown_chunks.capacity() > 0;
        let old_num = info.unknown_chunks.len() as i32;
        if !self.realloc_array_check(
            has_old,
            old_num,
            unknowns.len() as i32,
            SIZEOF_PNG_UNKNOWN_CHUNK,
        )? {
            return self.chunk_report("too many unknown chunks", PNG_CHUNK_WRITE_ERROR);
        }
        let _ = info.unknown_chunks.try_reserve_exact(unknowns.len());

        info.free_me |= PNG_FREE_UNKN;

        // unknown_chunks_num is incremented each time round the loop.
        for u in unknowns {
            let mut np = UnknownChunk::default();
            np.name[..4].copy_from_slice(&u.name[..4]);
            np.name[4] = 0;
            np.location = self.check_location(u.location as i32)?;

            if u.data.is_empty() {
                np.data = Vec::new();
            } else {
                if self.malloc_base(u.data.len()).is_none() {
                    self.chunk_report("unknown chunk: out of memory", PNG_CHUNK_WRITE_ERROR)?;
                    // But just skip storing the unknown chunk
                    continue;
                }
                np.data = u.data.clone();
            }

            info.unknown_chunks.push(np);
        }
        Ok(())
    }

    // C: pngset.c:png_set_unknown_chunk_location
    pub fn set_unknown_chunk_location(
        &mut self,
        info: &mut Info,
        chunk: i32,
        location: i32,
    ) -> Result<()> {
        if chunk >= 0 && (chunk as usize) < info.unknown_chunks.len() {
            let mut location = location;
            if location & (PNG_HAVE_IHDR | PNG_HAVE_PLTE | PNG_AFTER_IDAT) as i32 == 0 {
                self.app_error("invalid unknown chunk location")?;
                // Fake out the pre 1.6.0 behavior:
                if (location as u32 & PNG_HAVE_IDAT) != 0 {
                    // undocumented!
                    location = PNG_AFTER_IDAT as i32;
                } else {
                    location = PNG_HAVE_IHDR as i32; // also undocumented
                }
            }

            let loc = self.check_location(location)?;
            info.unknown_chunks[chunk as usize].location = loc;
        }
        Ok(())
    }

    // C: pngset.c:png_permit_mng_features
    pub fn permit_mng_features(&mut self, mng_features: u32) -> u32 {
        self.mng_features_permitted = mng_features & PNG_ALL_MNG_FEATURES;

        self.mng_features_permitted
    }

    /// `png_set_keep_unknown_chunks`: `chunk_list` is `num_chunks_in` entries of 5 bytes (4 name bytes + NUL).
    // C: pngset.c:png_set_keep_unknown_chunks
    pub fn set_keep_unknown_chunks(
        &mut self,
        keep: i32,
        chunk_list: Option<&[u8]>,
        num_chunks_in: i32,
    ) -> Result<()> {
        if keep < 0 || keep >= PNG_HANDLE_CHUNK_LAST {
            return self.app_error("png_set_keep_unknown_chunks: invalid keep");
        }

        if num_chunks_in <= 0 {
            self.unknown_default = keep;

            // '0' means just set the flags, so stop here
            if num_chunks_in == 0 {
                return Ok(());
            }
        }

        let mut num_chunks: u32;
        let list: Vec<[u8; 5]>;
        if num_chunks_in < 0 {
            // Ignore all unknown chunks and all chunks recognized by libpng except for IHDR, PLTE, tRNS, IDAT, and
            // IEND
            const CHUNKS_TO_IGNORE: [&[u8; 4]; 21] = [
                b"bKGD", b"cHRM", b"cICP", b"cLLI", b"eXIf", b"gAMA", b"hIST", b"iCCP", b"iTXt",
                b"mDCV", b"oFFs", b"pCAL", b"pHYs", b"sBIT", b"sCAL", b"sPLT", b"sTER", b"sRGB",
                b"tEXt", b"tIME", b"zTXt",
            ];
            list = CHUNKS_TO_IGNORE
                .iter()
                .map(|n| [n[0], n[1], n[2], n[3], 0])
                .collect();
            num_chunks = list.len() as u32;
        } else {
            // num_chunks_in > 0
            let cl = match chunk_list {
                Some(cl) => cl,
                None => {
                    // Prior to 1.6.0 this was silently ignored, now it is an app_error which can be switched off.
                    return self.app_error("png_set_keep_unknown_chunks: no chunk list");
                }
            };
            num_chunks = num_chunks_in as u32;
            list = cl
                .as_chunks::<5>()
                .0
                .iter()
                .take(num_chunks_in as usize)
                .map(|c| [c[0], c[1], c[2], c[3], c[4]])
                .collect();
        }

        let mut old_num_chunks = self.chunk_list.len() as u32;

        // Since num_chunks is always restricted to UINT_MAX/5 this can't overflow.
        if num_chunks.wrapping_add(old_num_chunks) > u32::MAX / 5 {
            return self.app_error("png_set_keep_unknown_chunks: too many chunks");
        }

        // If these chunks are being reset to the default then no more memory is required because add_one_chunk
        // doesn't extend the list if the 'keep' parameter is the default.
        let mut new_list: Option<Vec<[u8; 5]>>;
        if keep != 0 {
            self.malloc(5 * (num_chunks as usize + old_num_chunks as usize))?;
            new_list = Some(self.chunk_list.clone());
        } else if old_num_chunks > 0 {
            new_list = Some(self.chunk_list.clone());
        } else {
            new_list = None;
        }

        // Add the new chunks together with each one's handling code. If the chunk already exists the code is
        // updated, otherwise the chunk is added to the end.
        if let Some(nl) = new_list.as_mut() {
            for add in list.iter() {
                old_num_chunks = add_one_chunk(nl, old_num_chunks, add, keep);
            }

            // Now remove any spurious 'default' entries.
            nl.truncate(old_num_chunks as usize);
            nl.retain(|e| e[4] != 0);
            num_chunks = nl.len() as u32;

            // This means the application has removed all the specialized handling.
            if num_chunks == 0 {
                new_list = None;
            }
        } else {
            num_chunks = 0;
        }

        let _ = num_chunks; // png_ptr->num_chunk_list == chunk_list.len()
        self.chunk_list = new_list.unwrap_or_default();
        Ok(())
    }

    // C: pngset.c:png_set_read_user_chunk_fn
    pub fn set_read_user_chunk_fn(
        &mut self,
        user_chunk_ptr: usize,
        read_user_chunk_fn: Option<UserChunkFn>,
    ) {
        self.read_user_chunk_fn = read_user_chunk_fn;
        self.user_chunk_ptr = user_chunk_ptr;
    }

    /// `png_set_rows`: ownership of the row buffers moves into `info` (so the C "same pointer" case cannot occur;
    /// previously set rows are always released through `png_free_data(PNG_FREE_ROWS)`).
    // C: pngset.c:png_set_rows
    pub fn set_rows(&mut self, info: &mut Info, row_pointers: Option<Vec<Vec<u8>>>) {
        if info.row_pointers.is_some() {
            self.br_free_data(info, PNG_FREE_ROWS, 0);
        }

        let has_rows = row_pointers.is_some();
        info.row_pointers = row_pointers;

        if has_rows {
            info.valid |= PNG_INFO_IDAT;
        }
    }

    // C: pngset.c:png_set_compression_buffer_size
    pub fn set_compression_buffer_size(&mut self, size: usize) -> Result<()> {
        if size == 0 || size > PNG_UINT_31_MAX as usize {
            return Err(self.error("invalid compression buffer size"));
        }

        if self.mode & PNG_IS_READ_STRUCT != 0 {
            self.idat_read_size = size; // checked above
            return Ok(());
        }

        let mut size = size;
        if self.zowner != 0 {
            self.warning("Compression buffer size cannot be changed because it is in use");

            return Ok(());
        }

        if size > ZLIB_IO_MAX {
            self.warning("Compression buffer size limited to system maximum");
            size = ZLIB_IO_MAX; // must fit
        }

        if size < 6 {
            // Deflate will potentially go into an infinite loop on a SYNC_FLUSH if this is permitted.
            self.warning("Compression buffer size cannot be reduced below 6");

            return Ok(());
        }

        if self.zbuffer_size != size {
            // png_free_buffer_list(&png_ptr->zbuffer_list): the buffers are owned by the write state and are
            // re-created on demand.
            self.zbuffer_size = size as u32 as usize;
        }
        Ok(())
    }

    // C: pngset.c:png_set_invalid
    pub fn set_invalid(&mut self, info: &mut Info, mask: i32) {
        info.valid &= !(mask as u32);
    }

    // C: pngset.c:png_set_user_limits
    pub fn set_user_limits(&mut self, user_width_max: u32, user_height_max: u32) {
        self.user_width_max = user_width_max;
        self.user_height_max = user_height_max;
    }

    // C: pngset.c:png_set_chunk_cache_max
    pub fn set_chunk_cache_max(&mut self, user_chunk_cache_max: u32) {
        self.user_chunk_cache_max = user_chunk_cache_max;
    }

    // C: pngset.c:png_set_chunk_malloc_max
    pub fn set_chunk_malloc_max(&mut self, user_chunk_malloc_max: usize) {
        // 0 means unlimited
        if user_chunk_malloc_max == 0 {
            self.user_chunk_malloc_max = usize::MAX;
        } else {
            self.user_chunk_malloc_max = user_chunk_malloc_max;
        }
    }

    // C: pngset.c:png_set_benign_errors
    pub fn set_benign_errors(&mut self, allowed: i32) {
        // If allowed is 1, png_benign_error() is treated as a warning; if 0 it is an error (the default).
        let mask =
            PNG_FLAG_BENIGN_ERRORS_WARN | PNG_FLAG_APP_WARNINGS_WARN | PNG_FLAG_APP_ERRORS_WARN;
        if allowed != 0 {
            self.flags |= mask;
        } else {
            self.flags &= !mask;
        }
    }

    // C: pngset.c:png_set_check_for_invalid_index
    pub fn set_check_for_invalid_index(&mut self, allowed: i32) {
        if allowed > 0 {
            self.num_palette_max = 0;
        } else {
            self.num_palette_max = -1;
        }
    }

    /// `png_check_keyword`: validates/corrects a tEXt/zTXt/iCCP/sPLT/pCAL keyword into `new_key` (NUL terminated)
    /// and returns its length; 0 means there was no keyword or a valid one could not be generated.
    // C: pngset.c:png_check_keyword
    pub fn check_keyword(&mut self, key: Option<&[u8]>, new_key: &mut [u8; 80]) -> u32 {
        let orig_key = match key {
            None => {
                new_key[0] = 0;
                return 0;
            }
            Some(k) => cstr(k),
        };
        let mut pos = 0usize;
        let mut out = 0usize;
        let mut key_len: u32 = 0;
        let mut bad_character: i32 = 0;
        let mut space = 1;

        while pos < orig_key.len() && key_len < 79 {
            let ch = orig_key[pos];
            pos += 1;

            if (ch > 32 && ch <= 126) || ch >= 161 {
                new_key[out] = ch;
                out += 1;
                key_len += 1;
                space = 0;
            } else if space == 0 {
                // A space or an invalid character when one wasn't seen immediately before; output just a space.
                new_key[out] = 32;
                out += 1;
                key_len += 1;
                space = 1;

                // If the character was not a space then it is invalid.
                if ch != 32 {
                    bad_character = ch as i32;
                }
            } else if bad_character == 0 {
                bad_character = ch as i32; // just skip it, record the first error
            }
        }

        if key_len > 0 && space != 0 {
            // trailing space
            key_len -= 1;
            out -= 1;
            if bad_character == 0 {
                bad_character = 32;
            }
        }

        // Terminate the keyword
        new_key[out] = 0;

        if key_len == 0 {
            return 0;
        }

        // Try to only output one warning per keyword:
        if pos < orig_key.len() {
            // keyword too long
            self.warning("keyword truncated");
        } else if bad_character != 0 {
            let mut p = WarningParams::new();

            p.set(1, orig_key);
            p.set_signed(2, PNG_NUMBER_FORMAT_02X, bad_character);

            self.formatted_warning(Some(&p), b"keyword \"@1\": bad character '0x@2'");
        }

        key_len
    }
}

/// `png_ITU_fixed_16`: a safe `u16` scaled according to the ITU H273 rules for 16-bit display chromaticities.
// C: pngset.c:png_ITU_fixed_16
fn itu_fixed_16(error: &mut bool, v: i32) -> u16 {
    let v = v / 2; // rounds to 0 in C: avoids insignificant arithmetic errors
    if !(0..=65535).contains(&v) {
        *error = true;
        return 0;
    }

    v as u16
}

/// `add_one_chunk`: update the 'keep' state of a chunk if it is already in the list, otherwise add it to the list.
// C: pngset.c:add_one_chunk
fn add_one_chunk(list: &mut Vec<[u8; 5]>, count: u32, add: &[u8; 5], keep: i32) -> u32 {
    let mut count = count;
    for entry in list.iter_mut().take(count as usize) {
        if entry[..4] == add[..4] {
            entry[4] = keep as u8;

            return count;
        }
    }

    if keep != PNG_HANDLE_CHUNK_AS_DEFAULT {
        count += 1;
        list.truncate(count as usize - 1);
        list.push([add[0], add[1], add[2], add[3], keep as u8]);
    }

    count
}
