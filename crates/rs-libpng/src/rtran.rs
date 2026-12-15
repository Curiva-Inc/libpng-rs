//! pngrtran.c: read transforms. Owner: worker "rtran".
//!
//! All `PNG_READ_*_SUPPORTED` options are on (superset port). The `PNG_ARM_NEON_INTRINSICS_AVAILABLE` palette
//! expansion hooks of `png_do_expand_palette` / `png_do_read_transformations` are marked `HOOK(simd)`; the scalar C
//! path is what runs.
use crate::consts::*;
use crate::types::*;

/// `PNG_BACKGROUND_GAMMA_FILE` (png.h; missing from the generated consts.rs).
pub const PNG_BACKGROUND_GAMMA_FILE: i32 = 2;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct RtranState {}

// ---------------------------------------------------------------------------------------------------------------
// Dependencies on png.c (owner: worker "png"): the gamma helpers. Kept in one place so only this block changes if the
// names differ.
// ---------------------------------------------------------------------------------------------------------------
mod dep {
    use crate::types::*;

    /// `png_muldiv`: `Some(a * times / divisor)` or `None` when it overflows (C returns 0).
    pub fn muldiv(a: i32, times: i32, divisor: i32) -> Option<i32> {
        crate::png::muldiv(a, times, divisor)
    }
    /// `png_reciprocal`
    pub fn reciprocal(a: i32) -> i32 {
        crate::png::reciprocal(a)
    }
    /// `png_reciprocal2`
    pub fn reciprocal2(a: i32, b: i32) -> i32 {
        crate::png::reciprocal2(a, b)
    }
    /// `png_gamma_significant`
    pub fn gamma_significant(gamma: i32) -> bool {
        crate::png::gamma_significant(gamma)
    }
    /// `png_gamma_8bit_correct`
    pub fn gamma_8bit_correct(value: u32, gamma: i32) -> u8 {
        crate::png::gamma_8bit_correct(value, gamma)
    }
    /// `png_gamma_correct`
    pub fn gamma_correct(png: &Png, value: u32, gamma: i32) -> u16 {
        png.gamma_correct(value, gamma)
    }
    /// `png_build_gamma_table`
    pub fn build_gamma_table(png: &mut Png, bit_depth: i32) -> Result<()> {
        png.build_gamma_table(bit_depth)
    }
    /// `png_set_rgb_coefficients`
    pub fn set_rgb_coefficients(png: &mut Png) -> Result<()> {
        png.set_rgb_coefficients()
    }
}

/// `png_composite(composite, fg, alpha, bg)` (the `PNG_READ_COMPOSITE_NODIV` shift-and-add variant).
#[inline]
pub fn png_composite(fg: u32, alpha: u32, bg: u32) -> u8 {
    let fg = fg as u16;
    let alpha = alpha as u16;
    let bg = bg as u16;
    let temp: u16 = fg
        .wrapping_mul(alpha)
        .wrapping_add(bg.wrapping_mul(255u16.wrapping_sub(alpha)))
        .wrapping_add(128);
    (((temp as u32 + (temp >> 8) as u32) >> 8) & 0xff) as u8
}

/// `png_composite_16`
#[inline]
pub fn png_composite_16(fg: u32, alpha: u32, bg: u32) -> u16 {
    let temp: u32 = fg
        .wrapping_mul(alpha)
        .wrapping_add(bg.wrapping_mul(65535u32.wrapping_sub(alpha)))
        .wrapping_add(32768);
    (0xffff & (temp.wrapping_add(temp >> 16) >> 16)) as u16
}

/// `PNG_DIV257(v16)`
#[inline]
fn png_div257(v16: u32) -> u32 {
    (v16.wrapping_mul(255).wrapping_add(32895)) >> 16
}

/// `PNG_COLOR_DIST(c1, c2)`
#[inline]
fn png_color_dist(c1: &Color, c2: &Color) -> i32 {
    (c1.red as i32 - c2.red as i32).abs()
        + (c1.green as i32 - c2.green as i32).abs()
        + (c1.blue as i32 - c2.blue as i32).abs()
}

/// `translate_gamma_flags`
// C: pngrtran.c:translate_gamma_flags
fn translate_gamma_flags(output_gamma: i32, is_screen: bool) -> i32 {
    let mut output_gamma = output_gamma;
    // Check for flag values.
    if output_gamma == PNG_DEFAULT_sRGB || output_gamma == PNG_FP_1 / PNG_DEFAULT_sRGB {
        if is_screen {
            output_gamma = PNG_GAMMA_sRGB;
        } else {
            output_gamma = PNG_GAMMA_sRGB_INVERSE;
        }
    } else if output_gamma == PNG_GAMMA_MAC_18 || output_gamma == PNG_FP_1 / PNG_GAMMA_MAC_18 {
        if is_screen {
            output_gamma = PNG_GAMMA_MAC_OLD;
        } else {
            output_gamma = PNG_GAMMA_MAC_INVERSE;
        }
    }
    output_gamma
}

/// `png_gamma_threshold`: do transformations only on images where the [file] gamma and screen_gamma are not close
/// reciprocals.
// C: pngrtran.c:png_gamma_threshold
fn gamma_threshold(screen_gamma: i32, file_gamma: i32) -> bool {
    // If png_muldiv overflows it is because of wacky gamma values so turn on processing anyway.
    match dep::muldiv(screen_gamma, file_gamma, PNG_FP_1) {
        None => true,
        Some(gtest) => dep::gamma_significant(gtest),
    }
}

impl Png {
    /// `png_fixed()` (png.c): double to `png_fixed_point`, `png_fixed_error` when out of range.
    // C: png.c:png_fixed
    fn rt_fixed(&mut self, fp: f64, text: &str) -> Result<i32> {
        let r = (100000.0 * fp + 0.5).floor();
        if r > 2147483647. || r < -2147483648. {
            return Err(self.fixed_error(text));
        }
        Ok(r as i32)
    }

    /// `png_malloc` failing for `size` bytes: "Out of memory" error (`alloc_limit` models the failing allocator).
    fn rt_malloc_check(&mut self, size: usize) -> Result<()> {
        if size > self.alloc_limit {
            return Err(self.error("Out of memory"));
        }
        Ok(())
    }

    /// `png_malloc_warn` failing for `size` bytes: warning "Out of memory", returns false.
    fn rt_malloc_warn_ok(&mut self, size: usize) -> bool {
        if size > self.alloc_limit {
            self.warning("Out of memory");
            return false;
        }
        true
    }

    /// Set the action on getting a CRC error for an ancillary or critical chunk.
    // C: pngrtran.c:png_set_crc_action
    pub fn set_crc_action(&mut self, crit_action: i32, ancil_action: i32) {
        // Tell libpng how we react to CRC errors in critical chunks
        match crit_action {
            PNG_CRC_NO_CHANGE => {} // Leave setting as is
            PNG_CRC_WARN_USE => {
                // Warn/use data
                self.flags &= !PNG_FLAG_CRC_CRITICAL_MASK;
                self.flags |= PNG_FLAG_CRC_CRITICAL_USE;
            }
            PNG_CRC_QUIET_USE => {
                // Quiet/use data
                self.flags &= !PNG_FLAG_CRC_CRITICAL_MASK;
                self.flags |= PNG_FLAG_CRC_CRITICAL_USE | PNG_FLAG_CRC_CRITICAL_IGNORE;
            }
            PNG_CRC_WARN_DISCARD => {
                // Not a valid action for critical data
                self.warning("Can't discard critical data on CRC error");
                // FALLTHROUGH (PNG_CRC_ERROR_QUIT / PNG_CRC_DEFAULT / default)
                self.flags &= !PNG_FLAG_CRC_CRITICAL_MASK;
            }
            _ => {
                // PNG_CRC_ERROR_QUIT, PNG_CRC_DEFAULT, default
                self.flags &= !PNG_FLAG_CRC_CRITICAL_MASK;
            }
        }

        // Tell libpng how we react to CRC errors in ancillary chunks
        match ancil_action {
            PNG_CRC_NO_CHANGE => {}
            PNG_CRC_WARN_USE => {
                self.flags &= !PNG_FLAG_CRC_ANCILLARY_MASK;
                self.flags |= PNG_FLAG_CRC_ANCILLARY_USE;
            }
            PNG_CRC_QUIET_USE => {
                self.flags &= !PNG_FLAG_CRC_ANCILLARY_MASK;
                self.flags |= PNG_FLAG_CRC_ANCILLARY_USE | PNG_FLAG_CRC_ANCILLARY_NOWARN;
            }
            PNG_CRC_ERROR_QUIT => {
                self.flags &= !PNG_FLAG_CRC_ANCILLARY_MASK;
                self.flags |= PNG_FLAG_CRC_ANCILLARY_NOWARN;
            }
            _ => {
                // PNG_CRC_WARN_DISCARD, PNG_CRC_DEFAULT, default
                self.flags &= !PNG_FLAG_CRC_ANCILLARY_MASK;
            }
        }
    }

    /// Is it OK to set a transformation now?  Only if png_start_read_image or png_read_update_info have not been
    /// called. Returns `Ok(true)` for "ok".
    // C: pngrtran.c:png_rtran_ok
    pub fn rtran_ok(&mut self, need_ihdr: bool) -> Result<bool> {
        if (self.flags & PNG_FLAG_ROW_INIT) != 0 {
            self.app_error("invalid after png_start_read_image or png_read_update_info")?;
        } else if need_ihdr && (self.mode & PNG_HAVE_IHDR) == 0 {
            self.app_error("invalid before the PNG header has been read")?;
        } else {
            // Turn on failure to initialize correctly for all transforms.
            self.flags |= PNG_FLAG_DETECT_UNINITIALIZED;
            return Ok(true); // Ok
        }
        Ok(false)
    }

    /// Handle alpha and tRNS via a background color.
    // C: pngrtran.c:png_set_background_fixed
    pub fn set_background_fixed(
        &mut self,
        background_color: Option<&Color16>,
        background_gamma_code: i32,
        need_expand: i32,
        background_gamma: i32,
    ) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        let background_color = match background_color {
            Some(b) => b,
            None => return Ok(()),
        };

        if background_gamma_code == PNG_BACKGROUND_GAMMA_UNKNOWN {
            self.warning("Application must supply a known background gamma");
            return Ok(());
        }

        self.transformations |= PNG_COMPOSE | PNG_STRIP_ALPHA;
        self.transformations &= !PNG_ENCODE_ALPHA;
        self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;

        self.background = *background_color;
        self.background_gamma = background_gamma;
        self.background_gamma_type = background_gamma_code as u8;
        if need_expand != 0 {
            self.transformations |= PNG_BACKGROUND_EXPAND;
        } else {
            self.transformations &= !PNG_BACKGROUND_EXPAND;
        }
        Ok(())
    }

    // C: pngrtran.c:png_set_background
    pub fn set_background(
        &mut self,
        background_color: Option<&Color16>,
        background_gamma_code: i32,
        need_expand: i32,
        background_gamma: f64,
    ) -> Result<()> {
        let g = self.rt_fixed(background_gamma, "png_set_background")?;
        self.set_background_fixed(background_color, background_gamma_code, need_expand, g)
    }

    /// Scale 16-bit depth files to 8-bit depth.  If both of these are set then the one that pngrtran does first
    /// (scale) happens.
    // C: pngrtran.c:png_set_scale_16
    pub fn set_scale_16(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_SCALE_16_TO_8;
        Ok(())
    }

    /// Chop 16-bit depth files to 8-bit depth.
    // C: pngrtran.c:png_set_strip_16
    pub fn set_strip_16(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_16_TO_8;
        Ok(())
    }

    // C: pngrtran.c:png_set_strip_alpha
    pub fn set_strip_alpha(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_STRIP_ALPHA;
        Ok(())
    }

    /// `convert_gamma_value`
    // C: pngrtran.c:convert_gamma_value
    fn convert_gamma_value(&mut self, output_gamma: f64) -> Result<i32> {
        let mut output_gamma = output_gamma;
        // Silently ignores fixed point (times 100,000) gamma values passed to the floating point API.
        if output_gamma > 0. && output_gamma < 128. {
            output_gamma *= PNG_FP_1 as f64;
        }

        // This preserves -1 and -2 exactly:
        output_gamma = (output_gamma + 0.5).floor();

        if output_gamma > PNG_FP_MAX as f64 || output_gamma < PNG_FP_MIN as f64 {
            return Err(self.fixed_error("gamma value"));
        }

        Ok(output_gamma as i32)
    }

    /// Validate a gamma value to ensure it is in a reasonable range. Returns true (after issuing the application
    /// warning or error) when the value is unsupported.
    // C: pngrtran.c:unsupported_gamma
    fn unsupported_gamma(&mut self, gamma: i32, warn: bool) -> Result<bool> {
        if gamma < PNG_LIB_GAMMA_MIN as i32 || gamma > PNG_LIB_GAMMA_MAX as i32 {
            let msg = "gamma out of supported range";
            if warn {
                self.app_warning(msg)?;
            } else {
                self.app_error(msg)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    // C: pngrtran.c:png_set_alpha_mode_fixed
    pub fn set_alpha_mode_fixed(&mut self, mode: i32, output_gamma: i32) -> Result<()> {
        let mut compose = false;

        if !self.rtran_ok(false)? {
            return Ok(());
        }

        let mut output_gamma = translate_gamma_flags(output_gamma, true);
        if self.unsupported_gamma(output_gamma, false)? {
            return Ok(());
        }

        // The default file gamma is the inverse of the output gamma; the output gamma may be changed below so get
        // the file value first.
        let mut file_gamma = self.default_gamma;
        if file_gamma == 0 {
            file_gamma = dep::reciprocal(output_gamma);
            self.default_gamma = file_gamma;
        }

        match mode {
            PNG_ALPHA_PNG => {
                // default: png standard. No compose, but it may be set by png_set_background!
                self.transformations &= !PNG_ENCODE_ALPHA;
                self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;
            }
            PNG_ALPHA_ASSOCIATED => {
                // color channels premultiplied
                compose = true;
                self.transformations &= !PNG_ENCODE_ALPHA;
                self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;
                // The output is linear:
                output_gamma = PNG_FP_1;
            }
            PNG_ALPHA_OPTIMIZED => {
                // associated, non-opaque pixels linear
                compose = true;
                self.transformations &= !PNG_ENCODE_ALPHA;
                self.flags |= PNG_FLAG_OPTIMIZE_ALPHA;
                // output_gamma records the encoding of opaque pixels!
            }
            PNG_ALPHA_BROKEN => {
                // associated, non-linear, alpha encoded
                compose = true;
                self.transformations |= PNG_ENCODE_ALPHA;
                self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;
            }
            _ => {
                return Err(self.error("invalid alpha mode"));
            }
        }

        // Set the screen gamma values:
        self.screen_gamma = output_gamma;

        // Finally, if pre-multiplying, set the background fields to achieve the desired result.
        if compose {
            // And obtain alpha pre-multiplication by composing on black:
            self.background = Color16::default();
            self.background_gamma = file_gamma; // just in case
            self.background_gamma_type = PNG_BACKGROUND_GAMMA_FILE as u8;
            self.transformations &= !PNG_BACKGROUND_EXPAND;

            if (self.transformations & PNG_COMPOSE) != 0 {
                return Err(self.error("conflicting calls to set alpha mode and background"));
            }

            self.transformations |= PNG_COMPOSE;
        }
        Ok(())
    }

    // C: pngrtran.c:png_set_alpha_mode
    pub fn set_alpha_mode(&mut self, mode: i32, output_gamma: f64) -> Result<()> {
        let g = self.convert_gamma_value(output_gamma)?;
        self.set_alpha_mode_fixed(mode, g)
    }

    /// Dither file to 8-bit.  Supply a palette (which may be modified), the current number of elements in the
    /// palette, the maximum number of elements allowed, and a histogram if possible. `full_quantize` indicates whether
    /// a quantizing cube is needed for RGB images, or whether the colors of a paletted image are simply reduced.
    // C: pngrtran.c:png_set_quantize
    pub fn set_quantize(
        &mut self,
        palette: &mut [Color],
        num_palette: i32,
        maximum_colors: i32,
        histogram: Option<&[u16]>,
        full_quantize: i32,
    ) -> Result<()> {
        let mut num_palette = num_palette;

        if !self.rtran_ok(false)? {
            return Ok(());
        }

        // (C returns early when `palette == NULL`; a slice is never NULL.)

        self.transformations |= PNG_QUANTIZE;

        if full_quantize == 0 {
            // Initialize the array to index colors. quantize_index can fit 256 elements (PNG_MAX_PALETTE_LENGTH).
            self.quantize_index = Vec::new();
            self.rt_malloc_check(PNG_MAX_PALETTE_LENGTH as usize)?;
            self.quantize_index = (0..PNG_MAX_PALETTE_LENGTH).map(|i| i as u8).collect();
        }

        if num_palette > maximum_colors {
            if let Some(histogram) = histogram {
                // This is easy enough, just throw out the least used colors.
                let hist = |idx: u8| -> u16 { histogram.get(idx as usize).copied().unwrap_or(0) };

                // Initialize the local array to sort colors.
                self.rt_malloc_check(num_palette.max(0) as usize)?;
                let mut quantize_sort: Vec<u8> = (0..num_palette.max(0)).map(|i| i as u8).collect();

                // Find the least used palette entries by starting a bubble sort, and running it until we have
                // sorted out enough colors.
                let mut i = num_palette - 1;
                while i >= maximum_colors {
                    let mut done = true; // To stop early if the list is pre-sorted
                    let mut j = 0i32;
                    while j < i {
                        let (a, b) = (quantize_sort[j as usize], quantize_sort[(j + 1) as usize]);
                        if hist(a) < hist(b) {
                            quantize_sort[j as usize] = b;
                            quantize_sort[(j + 1) as usize] = a;
                            done = false;
                        }
                        j += 1;
                    }

                    if done {
                        break;
                    }
                    i -= 1;
                }

                let qs = |idx: i32| -> i32 {
                    if idx >= 0 && (idx as usize) < quantize_sort.len() {
                        quantize_sort[idx as usize] as i32
                    } else {
                        0
                    }
                };

                // Swap the palette around, and set up a table, if necessary
                if full_quantize != 0 {
                    let mut j = num_palette;

                    // Put all the useful colors within the max, but don't move the others.
                    for i in 0..maximum_colors {
                        if qs(i) >= maximum_colors {
                            loop {
                                j -= 1;
                                if qs(j) < maximum_colors {
                                    break;
                                }
                            }
                            palette[i as usize] = palette[j as usize];
                        }
                    }
                } else {
                    let mut j = num_palette;

                    // Move all the used colors inside the max limit, and develop a translation table.
                    for i in 0..maximum_colors {
                        // Only move the colors we need to
                        if qs(i) >= maximum_colors {
                            loop {
                                j -= 1;
                                if qs(j) < maximum_colors {
                                    break;
                                }
                            }

                            palette.swap(j as usize, i as usize);
                            // Indicate where the color went
                            self.quantize_index[j as usize] = i as u8;
                            self.quantize_index[i as usize] = j as u8;
                        }
                    }

                    // Find closest color for those colors we are not using
                    for i in 0..num_palette {
                        if self.quantize_index[i as usize] as i32 >= maximum_colors {
                            // Find the closest color to one we threw out
                            let d_index = self.quantize_index[i as usize] as usize;
                            let mut min_d = png_color_dist(&palette[d_index], &palette[0]);
                            let mut min_k = 0i32;
                            for k in 1..maximum_colors {
                                let d = png_color_dist(&palette[d_index], &palette[k as usize]);

                                if d < min_d {
                                    min_d = d;
                                    min_k = k;
                                }
                            }
                            // Point to closest color
                            self.quantize_index[i as usize] = min_k as u8;
                        }
                    }
                }
            } else {
                // This is much harder to do simply (and quickly). We just find the closest two colors, and throw
                // out one of them (chosen somewhat randomly).
                let np = num_palette.max(0) as usize;

                // Initialize palette index arrays
                self.rt_malloc_check(np)?;
                self.index_to_palette = Vec::new();
                self.rt_malloc_check(np)?;
                self.palette_to_index = Vec::new();

                // Initialize the sort array
                let mut index_to_palette: Vec<u8> = (0..np).map(|i| i as u8).collect();
                let mut palette_to_index: Vec<u8> = (0..np).map(|i| i as u8).collect();

                // 769 buckets (the maximum distance is 3 * 255 = 765); each is a singly linked list in C with the
                // newest entry first, here a Vec walked back to front.
                self.rt_malloc_check(769 * std::mem::size_of::<usize>())?;
                let mut hash: Vec<Vec<(u8, u8)>> = vec![Vec::new(); 769];

                let mut num_new_palette = num_palette;

                // Initial wild guess at how far apart the farthest pixel pair we will be eliminating will be.
                let mut max_d: i32 = 96;
                // `t` of the C code: non-NULL once an entry was allocated.
                let mut t = false;

                while num_new_palette > maximum_colors {
                    let mut i = 0i32;
                    while i < num_new_palette - 1 {
                        let mut j = i + 1;
                        while j < num_new_palette {
                            let d = png_color_dist(&palette[i as usize], &palette[j as usize]);

                            if d <= max_d {
                                // png_malloc_warn(sizeof(png_dsort))
                                if !self.rt_malloc_warn_ok(16) {
                                    t = false;
                                    break;
                                }
                                t = true;

                                hash[d as usize].push((
                                    palette_to_index[i as usize],
                                    palette_to_index[j as usize],
                                ));
                            }
                            j += 1;
                        }
                        if !t {
                            break;
                        }
                        i += 1;
                    }

                    if t {
                        let mut i = 0i32;
                        // (C reads past its 769 buckets when max_d >= 769; clamp instead of panicking.)
                        while i <= max_d && i < 769 {
                            if !hash[i as usize].is_empty() {
                                let entries = hash[i as usize].clone();
                                for &(left, right) in entries.iter().rev() {
                                    if (index_to_palette[left as usize] as i32) < num_new_palette
                                        && (index_to_palette[right as usize] as i32)
                                            < num_new_palette
                                    {
                                        let (j, next_j) = if (num_new_palette & 0x01) != 0 {
                                            (left as usize, right as usize)
                                        } else {
                                            (right as usize, left as usize)
                                        };

                                        num_new_palette -= 1;
                                        palette[index_to_palette[j] as usize] =
                                            palette[num_new_palette as usize];
                                        if full_quantize == 0 {
                                            for k in 0..num_palette as usize {
                                                if self.quantize_index[k] == index_to_palette[j] {
                                                    self.quantize_index[k] =
                                                        index_to_palette[next_j];
                                                }

                                                if self.quantize_index[k] as i32 == num_new_palette
                                                {
                                                    self.quantize_index[k] = index_to_palette[j];
                                                }
                                            }
                                        }

                                        index_to_palette
                                            [palette_to_index[num_new_palette as usize] as usize] =
                                            index_to_palette[j];

                                        palette_to_index[index_to_palette[j] as usize] =
                                            palette_to_index[num_new_palette as usize];

                                        index_to_palette[j] = num_new_palette as u8;

                                        palette_to_index[num_new_palette as usize] = j as u8;
                                    }
                                    if num_new_palette <= maximum_colors {
                                        break;
                                    }
                                }
                                if num_new_palette <= maximum_colors {
                                    break;
                                }
                            }
                            i += 1;
                        }
                    }

                    for bucket in hash.iter_mut() {
                        if !bucket.is_empty() {
                            // `t = p->next` ends as NULL after walking a whole list.
                            t = false;
                        }
                        bucket.clear();
                    }
                    max_d += 96;
                }
                // png_free(hash, palette_to_index, index_to_palette); the pointers are NULL again.
                self.palette_to_index = Vec::new();
                self.index_to_palette = Vec::new();
            }
            num_palette = maximum_colors;
        }
        if self.palette.is_empty() {
            // Allocate an owned copy rather than aliasing the caller's pointer.
            self.rt_malloc_check(PNG_MAX_PALETTE_LENGTH as usize * 3)?;
            let mut p = vec![Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
            let n = (num_palette.max(0) as usize).min(p.len());
            p[..n].copy_from_slice(&palette[..n]);
            self.palette = p;
        }
        self.num_palette = num_palette as u16;

        if full_quantize != 0 {
            let total_bits =
                PNG_QUANTIZE_RED_BITS + PNG_QUANTIZE_GREEN_BITS + PNG_QUANTIZE_BLUE_BITS;
            let num_red: i32 = 1 << PNG_QUANTIZE_RED_BITS;
            let num_green: i32 = 1 << PNG_QUANTIZE_GREEN_BITS;
            let num_blue: i32 = 1 << PNG_QUANTIZE_BLUE_BITS;
            let num_entries: usize = 1usize << total_bits;

            self.rt_malloc_check(num_entries)?;
            self.palette_lookup = vec![0u8; num_entries];

            self.rt_malloc_check(num_entries)?;
            let mut distance = vec![0xffu8; num_entries];

            for i in 0..num_palette {
                let r = (palette[i as usize].red >> (8 - PNG_QUANTIZE_RED_BITS)) as i32;
                let g = (palette[i as usize].green >> (8 - PNG_QUANTIZE_GREEN_BITS)) as i32;
                let b = (palette[i as usize].blue >> (8 - PNG_QUANTIZE_BLUE_BITS)) as i32;

                for ir in 0..num_red {
                    let dr = if ir > r { ir - r } else { r - ir };
                    let index_r = ir << (PNG_QUANTIZE_BLUE_BITS + PNG_QUANTIZE_GREEN_BITS);

                    for ig in 0..num_green {
                        let dg = if ig > g { ig - g } else { g - ig };
                        let dt = dr + dg;
                        let dm = if dr > dg { dr } else { dg };
                        let index_g = index_r | (ig << PNG_QUANTIZE_BLUE_BITS);

                        for ib in 0..num_blue {
                            let d_index = (index_g | ib) as usize;
                            let db = if ib > b { ib - b } else { b - ib };
                            let dmax = if dm > db { dm } else { db };
                            let d = dmax + dt + db;

                            if d < distance[d_index] as i32 {
                                distance[d_index] = d as u8;
                                self.palette_lookup[d_index] = i as u8;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    // C: pngrtran.c:png_set_gamma_fixed
    pub fn set_gamma_fixed(&mut self, scrn_gamma: i32, file_gamma: i32) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }

        // New in libpng-1.5.4 - reserve particular negative values as flags.
        let scrn_gamma = translate_gamma_flags(scrn_gamma, true);
        let file_gamma = translate_gamma_flags(file_gamma, false);

        if file_gamma <= 0 {
            self.app_error("invalid file gamma in png_set_gamma")?;
        }
        if scrn_gamma <= 0 {
            self.app_error("invalid screen gamma in png_set_gamma")?;
        }

        if self.unsupported_gamma(file_gamma, true)? || self.unsupported_gamma(scrn_gamma, true)? {
            return Ok(());
        }

        // 1.6.47: png_struct::file_gamma and png_struct::screen_gamma are now only written by this API.
        self.file_gamma = file_gamma;
        self.screen_gamma = scrn_gamma;
        Ok(())
    }

    // C: pngrtran.c:png_set_gamma
    pub fn set_gamma(&mut self, scrn_gamma: f64, file_gamma: f64) -> Result<()> {
        let s = self.convert_gamma_value(scrn_gamma)?;
        let f = self.convert_gamma_value(file_gamma)?;
        self.set_gamma_fixed(s, f)
    }

    /// Expand paletted images to RGB, expand grayscale images of less than 8-bit depth to 8-bit depth, and expand tRNS
    /// chunks to alpha channels.
    // C: pngrtran.c:png_set_expand
    pub fn set_expand(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_EXPAND | PNG_EXPAND_tRNS;
        Ok(())
    }

    /// Expand paletted images to RGB.
    // C: pngrtran.c:png_set_palette_to_rgb
    pub fn set_palette_to_rgb(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_EXPAND | PNG_EXPAND_tRNS;
        Ok(())
    }

    /// Expand grayscale images of less than 8-bit depth to 8 bits.
    // C: pngrtran.c:png_set_expand_gray_1_2_4_to_8
    pub fn set_expand_gray_1_2_4_to_8(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_EXPAND;
        Ok(())
    }

    /// Expand tRNS chunks to alpha channels.
    // C: pngrtran.c:png_set_tRNS_to_alpha
    pub fn set_tRNS_to_alpha(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_EXPAND | PNG_EXPAND_tRNS;
        Ok(())
    }

    /// Expand to 16-bit channels, expand the tRNS chunk too.
    // C: pngrtran.c:png_set_expand_16
    pub fn set_expand_16(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }
        self.transformations |= PNG_EXPAND_16 | PNG_EXPAND | PNG_EXPAND_tRNS;
        Ok(())
    }

    // C: pngrtran.c:png_set_gray_to_rgb
    pub fn set_gray_to_rgb(&mut self) -> Result<()> {
        if !self.rtran_ok(false)? {
            return Ok(());
        }

        // Because rgb must be 8 bits or more:
        self.set_expand_gray_1_2_4_to_8()?;
        self.transformations |= PNG_GRAY_TO_RGB;
        Ok(())
    }

    // C: pngrtran.c:png_set_rgb_to_gray_fixed
    pub fn set_rgb_to_gray_fixed(&mut self, error_action: i32, red: i32, green: i32) -> Result<()> {
        // Need the IHDR here because of the check on color_type below.
        if !self.rtran_ok(true)? {
            return Ok(());
        }

        match error_action {
            PNG_ERROR_ACTION_NONE => self.transformations |= PNG_RGB_TO_GRAY,
            PNG_ERROR_ACTION_WARN => self.transformations |= PNG_RGB_TO_GRAY_WARN,
            PNG_ERROR_ACTION_ERROR => self.transformations |= PNG_RGB_TO_GRAY_ERR,
            _ => return Err(self.error("invalid error action to rgb_to_gray")),
        }

        if self.color_type == PNG_COLOR_TYPE_PALETTE {
            // PNG_READ_EXPAND_SUPPORTED
            self.transformations |= PNG_EXPAND;
        }
        {
            if red >= 0 && green >= 0 && red.wrapping_add(green) <= PNG_FP_1 {
                // NOTE: this calculation does not round, but this behavior is retained for consistency; the
                // inaccuracy is very small. The coefficients are always overwritten.
                let red_int = ((red as u32).wrapping_mul(32768) / 100000) as u16;
                let green_int = ((green as u32).wrapping_mul(32768) / 100000) as u16;

                self.rgb_to_gray_red_coeff = red_int;
                self.rgb_to_gray_green_coeff = green_int;
                self.rgb_to_gray_coefficients_set = 1;
            } else if red >= 0 && green >= 0 {
                self.app_warning("ignoring out of range rgb_to_gray coefficients")?;
            }
        }
        Ok(())
    }

    /// Convert a RGB image to a grayscale of the same width.
    // C: pngrtran.c:png_set_rgb_to_gray
    pub fn set_rgb_to_gray(&mut self, error_action: i32, red: f64, green: f64) -> Result<()> {
        let r = self.rt_fixed(red, "rgb to gray red coefficient")?;
        let g = self.rt_fixed(green, "rgb to gray green coefficient")?;
        self.set_rgb_to_gray_fixed(error_action, r, g)
    }

    // C: pngrtran.c:png_set_read_user_transform_fn
    pub fn set_read_user_transform_fn(&mut self, read_user_transform_fn: Option<UserTransformFn>) {
        self.transformations |= PNG_USER_TRANSFORM as u32;
        self.read_user_transform_fn = read_user_transform_fn;
    }

    /// The file gamma by the PNGv3 precedence rules (see the C comment).
    // C: pngrtran.c:png_resolve_file_gamma
    pub fn resolve_file_gamma(&self) -> i32 {
        let mut file_gamma = self.file_gamma;
        if file_gamma != 0 {
            return file_gamma;
        }

        file_gamma = self.chunk_gamma;
        if file_gamma != 0 {
            return file_gamma;
        }

        file_gamma = self.default_gamma;
        if file_gamma != 0 {
            return file_gamma;
        }

        // If png_reciprocal overflows, it returns 0, indicating to the caller that there is no usable file gamma.
        if self.screen_gamma != 0 {
            file_gamma = dep::reciprocal(self.screen_gamma);
        }

        file_gamma
    }

    // C: pngrtran.c:png_init_gamma_values
    fn init_gamma_values(&mut self) -> bool {
        // Indicates if overall gamma correction is required.
        let mut gamma_correction = false;

        // Resolve the file_gamma: if screen_gamma is set file_gamma will always be set here.
        let mut file_gamma = self.resolve_file_gamma();
        let mut screen_gamma = self.screen_gamma;

        if file_gamma > 0 {
            // file has been set
            if screen_gamma > 0 {
                // screen set too
                gamma_correction = gamma_threshold(file_gamma, screen_gamma);
            } else {
                // Assume the output matches the input; a long time default behavior of libpng.
                screen_gamma = dep::reciprocal(file_gamma);
            }
        } else {
            // both unset, prevent corrections:
            file_gamma = PNG_FP_1;
            screen_gamma = PNG_FP_1;
        }

        self.file_gamma = file_gamma;
        self.screen_gamma = screen_gamma;
        gamma_correction
    }

    /// Called to handle the (input) palette case.
    // C: pngrtran.c:png_init_palette_transformations
    fn init_palette_transformations(&mut self) {
        let mut input_has_alpha = false;
        let mut input_has_transparency = false;

        if self.num_trans > 0 {
            // Ignore if all the entries are opaque (unlikely!)
            for i in 0..self.num_trans as usize {
                let a = self.trans_alpha.get(i).copied().unwrap_or(0);
                if a == 255 {
                    continue;
                } else if a == 0 {
                    input_has_transparency = true;
                } else {
                    input_has_transparency = true;
                    input_has_alpha = true;
                    break;
                }
            }
        }

        // If no alpha we can optimize.
        if !input_has_alpha {
            // Any alpha means background and associative alpha processing is required, however if the alpha is 0
            // or 1 throughout OPTIMIZE_ALPHA and ENCODE_ALPHA are irrelevant.
            self.transformations &= !PNG_ENCODE_ALPHA;
            self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;

            if !input_has_transparency {
                self.transformations &= !(PNG_COMPOSE | PNG_BACKGROUND_EXPAND);
            }
        }

        // png_set_background handling - deals with the complexity of whether the background color is in the file
        // format or the screen format in the case where an 'expand' will happen.
        if (self.transformations & PNG_BACKGROUND_EXPAND) != 0
            && (self.transformations & PNG_EXPAND) != 0
        {
            let c = self
                .palette
                .get(self.background.index as usize)
                .copied()
                .unwrap_or_default();
            self.background.red = c.red as u16;
            self.background.green = c.green as u16;
            self.background.blue = c.blue as u16;

            if (self.transformations & PNG_INVERT_ALPHA) != 0
                && (self.transformations & PNG_EXPAND_tRNS) == 0
            {
                // Invert the alpha channel (in tRNS) unless the pixels are going to be expanded, in which case
                // leave it for later
                let istop = self.num_trans as usize;
                for i in 0..istop {
                    if let Some(a) = self.trans_alpha.get_mut(i) {
                        *a = 255u8.wrapping_sub(*a);
                    }
                }
            }
        }
    }

    // C: pngrtran.c:png_init_rgb_transformations
    fn init_rgb_transformations(&mut self) {
        // Check the color type to determine whether there is any alpha or transparency in the image and simply cancel
        // the background and alpha mode stuff if there isn't.
        let input_has_alpha = (self.color_type & PNG_COLOR_MASK_ALPHA) != 0;
        let input_has_transparency = self.num_trans > 0;

        // If no alpha we can optimize.
        if !input_has_alpha {
            self.transformations &= !PNG_ENCODE_ALPHA;
            self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;

            if !input_has_transparency {
                self.transformations &= !(PNG_COMPOSE | PNG_BACKGROUND_EXPAND);
            }
        }

        if (self.transformations & PNG_BACKGROUND_EXPAND) != 0
            && (self.transformations & PNG_EXPAND) != 0
            && (self.color_type & PNG_COLOR_MASK_COLOR) == 0
        {
            // i.e., GRAY or GRAY_ALPHA. Expand background and tRNS chunks
            let mut gray = self.background.gray as i32;
            let mut trans_gray = self.trans_color.gray as i32;

            match self.bit_depth {
                1 => {
                    gray *= 0xff;
                    trans_gray *= 0xff;
                }
                2 => {
                    gray *= 0x55;
                    trans_gray *= 0x55;
                }
                4 => {
                    gray *= 0x11;
                    trans_gray *= 0x11;
                }
                _ => {} // 8: already 8 bits; 16: already a full 16 bits
            }

            let g = gray as u16;
            self.background.red = g;
            self.background.green = g;
            self.background.blue = g;

            if (self.transformations & PNG_EXPAND_tRNS) == 0 {
                let t = trans_gray as u16;
                self.trans_color.red = t;
                self.trans_color.green = t;
                self.trans_color.blue = t;
            }
        }
    }

    /// Initialize everything needed for the read.  This includes modifying the palette.
    // C: pngrtran.c:png_init_read_transformations
    pub fn init_read_transformations(&mut self) -> Result<()> {
        // Turn the gamma transformation on or off as appropriate. PNG_GAMMA just refers to the file->screen
        // correction.
        if self.init_gamma_values() {
            self.transformations |= PNG_GAMMA;
        } else {
            self.transformations &= !PNG_GAMMA;
        }

        // Certain transformations have the effect of preventing other transformations that happen afterward in
        // png_do_read_transformations; resolve the interdependencies here.
        if (self.transformations & PNG_STRIP_ALPHA) != 0
            && (self.transformations & PNG_COMPOSE) == 0
        {
            // Stripping the alpha channel happens immediately after the 'expand' transformations, before all other
            // transformation, so it cancels out the alpha handling. It has the side effect negating the effect of
            // PNG_EXPAND_tRNS too:
            self.transformations &= !(PNG_BACKGROUND_EXPAND | PNG_ENCODE_ALPHA | PNG_EXPAND_tRNS);
            self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;

            // Kill the tRNS chunk itself too.
            self.num_trans = 0;
        }

        // If the screen gamma is about 1.0 then the OPTIMIZE_ALPHA and ENCODE_ALPHA settings will have no effect.
        if !dep::gamma_significant(self.screen_gamma) {
            self.transformations &= !PNG_ENCODE_ALPHA;
            self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;
        }

        // Make sure the coefficients for the rgb to gray conversion are set appropriately.
        if (self.transformations & PNG_RGB_TO_GRAY) != 0 {
            dep::set_rgb_coefficients(self)?;
        }

        // Detect gray background and attempt to enable optimization for gray --> RGB case.
        if (self.transformations & PNG_BACKGROUND_EXPAND) != 0 {
            // PNG_BACKGROUND_EXPAND: the background is in the file color space, so if the file was grayscale the
            // background value is gray.
            if (self.color_type & PNG_COLOR_MASK_COLOR) == 0 {
                self.mode |= PNG_BACKGROUND_IS_GRAY;
            }
        } else if (self.transformations & PNG_COMPOSE) != 0 {
            // PNG_COMPOSE: png_set_background was called with need_expand false, so the color is in the color space
            // of the output or png_set_alpha_mode was called and the color is black.
            if (self.transformations & PNG_GRAY_TO_RGB) != 0
                && self.background.red == self.background.green
                && self.background.red == self.background.blue
            {
                self.mode |= PNG_BACKGROUND_IS_GRAY;
                self.background.gray = self.background.red;
            }
        }

        // For indexed PNG data (PNG_COLOR_TYPE_PALETTE) many of the transformations can be performed directly on the
        // palette.
        if self.color_type == PNG_COLOR_TYPE_PALETTE {
            self.init_palette_transformations();
        } else {
            self.init_rgb_transformations();
        }

        if (self.transformations & PNG_EXPAND_16) != 0
            && (self.transformations & PNG_COMPOSE) != 0
            && (self.transformations & PNG_BACKGROUND_EXPAND) == 0
            && self.bit_depth != 16
        {
            // Because the expand_16 operation is after the compose handling the background color must be 8, not 16,
            // bits deep, but the application will supply a 16-bit value so reduce it here.
            self.background.red = png_div257(self.background.red as u32) as u16;
            self.background.green = png_div257(self.background.green as u32) as u16;
            self.background.blue = png_div257(self.background.blue as u32) as u16;
            self.background.gray = png_div257(self.background.gray as u32) as u16;
        }

        if (self.transformations & (PNG_16_TO_8 | PNG_SCALE_16_TO_8)) != 0
            && (self.transformations & PNG_COMPOSE) != 0
            && (self.transformations & PNG_BACKGROUND_EXPAND) == 0
            && self.bit_depth == 16
        {
            // On the other hand, if a 16-bit file is to be reduced to 8-bits per component this will also happen
            // after PNG_COMPOSE and so the background color must be pre-expanded here.
            self.background.red = self.background.red.wrapping_mul(257);
            self.background.green = self.background.green.wrapping_mul(257);
            self.background.blue = self.background.blue.wrapping_mul(257);
            self.background.gray = self.background.gray.wrapping_mul(257);
        }

        // PNG_READ_GAMMA_SUPPORTED + PNG_READ_BACKGROUND_SUPPORTED (includes ALPHA_MODE)
        self.background_1 = self.background;

        let gamma_tables_needed = (self.transformations & PNG_GAMMA) != 0
            || ((self.transformations & PNG_RGB_TO_GRAY) != 0
                && (dep::gamma_significant(self.file_gamma)
                    || dep::gamma_significant(self.screen_gamma)))
            || ((self.transformations & PNG_COMPOSE) != 0
                && (dep::gamma_significant(self.file_gamma)
                    || dep::gamma_significant(self.screen_gamma)
                    || (self.background_gamma_type == PNG_BACKGROUND_GAMMA_UNIQUE as u8
                        && dep::gamma_significant(self.background_gamma))))
            || ((self.transformations & PNG_ENCODE_ALPHA) != 0
                && dep::gamma_significant(self.screen_gamma));

        let mut handled_gamma_branch = false;
        if gamma_tables_needed {
            handled_gamma_branch = true;
            dep::build_gamma_table(self, self.bit_depth as i32)?;

            if (self.transformations & PNG_COMPOSE) != 0 {
                // Issue a warning about this combination: because RGB_TO_GRAY is optimized to do the gamma
                // transform if present yet do_background has to do the same thing if both options are set a
                // double-gamma-correction happens.
                if (self.transformations & PNG_RGB_TO_GRAY) != 0 {
                    self.warning("libpng does not support gamma+background+rgb_to_gray");
                }

                if self.color_type == PNG_COLOR_TYPE_PALETTE {
                    // We don't get to here unless there is a tRNS chunk with non-opaque entries.
                    let mut back = Color::default();
                    let mut back_1 = Color::default();
                    let num_palette = self.num_palette as usize;
                    let tbl = |t: &Option<Vec<u8>>, i: u16| -> u8 {
                        t.as_ref()
                            .and_then(|v| v.get(i as usize))
                            .copied()
                            .unwrap_or(0)
                    };
                    if self.background_gamma_type == PNG_BACKGROUND_GAMMA_FILE as u8 {
                        back.red = tbl(&self.gamma_table, self.background.red);
                        back.green = tbl(&self.gamma_table, self.background.green);
                        back.blue = tbl(&self.gamma_table, self.background.blue);

                        back_1.red = tbl(&self.gamma_to_1, self.background.red);
                        back_1.green = tbl(&self.gamma_to_1, self.background.green);
                        back_1.blue = tbl(&self.gamma_to_1, self.background.blue);
                    } else {
                        let g: i32;
                        let gs: i32;

                        match self.background_gamma_type as i32 {
                            PNG_BACKGROUND_GAMMA_SCREEN => {
                                g = self.screen_gamma;
                                gs = PNG_FP_1;
                            }
                            PNG_BACKGROUND_GAMMA_FILE => {
                                g = dep::reciprocal(self.file_gamma);
                                gs = dep::reciprocal2(self.file_gamma, self.screen_gamma);
                            }
                            PNG_BACKGROUND_GAMMA_UNIQUE => {
                                g = dep::reciprocal(self.background_gamma);
                                gs = dep::reciprocal2(self.background_gamma, self.screen_gamma);
                            }
                            _ => {
                                g = PNG_FP_1; // back_1
                                gs = PNG_FP_1; // back
                            }
                        }

                        if dep::gamma_significant(gs) {
                            back.red = dep::gamma_8bit_correct(self.background.red as u32, gs);
                            back.green = dep::gamma_8bit_correct(self.background.green as u32, gs);
                            back.blue = dep::gamma_8bit_correct(self.background.blue as u32, gs);
                        } else {
                            back.red = self.background.red as u8;
                            back.green = self.background.green as u8;
                            back.blue = self.background.blue as u8;
                        }

                        if dep::gamma_significant(g) {
                            back_1.red = dep::gamma_8bit_correct(self.background.red as u32, g);
                            back_1.green = dep::gamma_8bit_correct(self.background.green as u32, g);
                            back_1.blue = dep::gamma_8bit_correct(self.background.blue as u32, g);
                        } else {
                            back_1.red = self.background.red as u8;
                            back_1.green = self.background.green as u8;
                            back_1.blue = self.background.blue as u8;
                        }
                    }

                    let mut palette = std::mem::take(&mut self.palette);
                    {
                        let gamma_table = self.gamma_table.as_deref().unwrap_or(&[]);
                        let gamma_to_1 = self.gamma_to_1.as_deref().unwrap_or(&[]);
                        let gamma_from_1 = self.gamma_from_1.as_deref().unwrap_or(&[]);
                        let at = |t: &[u8], i: usize| -> u8 { t.get(i).copied().unwrap_or(0) };
                        let optimize = (self.flags & PNG_FLAG_OPTIMIZE_ALPHA) != 0;
                        for i in 0..num_palette {
                            let p = match palette.get_mut(i) {
                                Some(p) => p,
                                None => break,
                            };
                            let ta = if i < self.num_trans as usize {
                                self.trans_alpha.get(i).copied().unwrap_or(0)
                            } else {
                                0xff
                            };
                            if i < self.num_trans as usize && ta != 0xff {
                                if ta == 0 {
                                    *p = back;
                                } else if optimize {
                                    // Premultiply only: component = round((component * alpha) / 255)
                                    let mut component: u32;

                                    component = at(gamma_to_1, p.red as usize) as u32;
                                    component = (component * ta as u32 + 128) / 255;
                                    p.red = at(gamma_from_1, component as usize);

                                    component = at(gamma_to_1, p.green as usize) as u32;
                                    component = (component * ta as u32 + 128) / 255;
                                    p.green = at(gamma_from_1, component as usize);

                                    component = at(gamma_to_1, p.blue as usize) as u32;
                                    component = (component * ta as u32 + 128) / 255;
                                    p.blue = at(gamma_from_1, component as usize);
                                } else {
                                    // Composite with background color: component = alpha * component + (1 - alpha) *
                                    // background
                                    let mut v = at(gamma_to_1, p.red as usize);
                                    let mut w =
                                        png_composite(v as u32, ta as u32, back_1.red as u32);
                                    p.red = at(gamma_from_1, w as usize);

                                    v = at(gamma_to_1, p.green as usize);
                                    w = png_composite(v as u32, ta as u32, back_1.green as u32);
                                    p.green = at(gamma_from_1, w as usize);

                                    v = at(gamma_to_1, p.blue as usize);
                                    w = png_composite(v as u32, ta as u32, back_1.blue as u32);
                                    p.blue = at(gamma_from_1, w as usize);
                                }
                            } else {
                                p.red = at(gamma_table, p.red as usize);
                                p.green = at(gamma_table, p.green as usize);
                                p.blue = at(gamma_table, p.blue as usize);
                            }
                        }
                    }
                    self.palette = palette;

                    // Prevent the transformations being done again.
                    self.transformations &= !(PNG_COMPOSE | PNG_GAMMA);
                    self.flags &= !PNG_FLAG_OPTIMIZE_ALPHA;
                } else {
                    // color_type != PNG_COLOR_TYPE_PALETTE
                    let g: i32; // Correction to linear
                    let gs: i32; // Correction to screen

                    match self.background_gamma_type as i32 {
                        PNG_BACKGROUND_GAMMA_SCREEN => {
                            g = self.screen_gamma;
                            gs = PNG_FP_1;
                        }
                        PNG_BACKGROUND_GAMMA_FILE => {
                            g = dep::reciprocal(self.file_gamma);
                            gs = dep::reciprocal2(self.file_gamma, self.screen_gamma);
                        }
                        PNG_BACKGROUND_GAMMA_UNIQUE => {
                            g = dep::reciprocal(self.background_gamma);
                            gs = dep::reciprocal2(self.background_gamma, self.screen_gamma);
                        }
                        _ => {
                            return Err(self.error("invalid background gamma type"));
                        }
                    }

                    let g_sig = dep::gamma_significant(g);
                    let gs_sig = dep::gamma_significant(gs);

                    if g_sig {
                        self.background_1.gray =
                            dep::gamma_correct(self, self.background.gray as u32, g);
                    }

                    if gs_sig {
                        self.background.gray =
                            dep::gamma_correct(self, self.background.gray as u32, gs);
                    }

                    if self.background.red != self.background.green
                        || self.background.red != self.background.blue
                        || self.background.red != self.background.gray
                    {
                        // RGB or RGBA with color background
                        if g_sig {
                            self.background_1.red =
                                dep::gamma_correct(self, self.background.red as u32, g);
                            self.background_1.green =
                                dep::gamma_correct(self, self.background.green as u32, g);
                            self.background_1.blue =
                                dep::gamma_correct(self, self.background.blue as u32, g);
                        }

                        if gs_sig {
                            self.background.red =
                                dep::gamma_correct(self, self.background.red as u32, gs);
                            self.background.green =
                                dep::gamma_correct(self, self.background.green as u32, gs);
                            self.background.blue =
                                dep::gamma_correct(self, self.background.blue as u32, gs);
                        }
                    } else {
                        // GRAY, GRAY ALPHA, RGB, or RGBA with gray background
                        self.background_1.red = self.background_1.gray;
                        self.background_1.green = self.background_1.gray;
                        self.background_1.blue = self.background_1.gray;

                        self.background.red = self.background.gray;
                        self.background.green = self.background.gray;
                        self.background.blue = self.background.gray;
                    }

                    // The background is now in screen gamma:
                    self.background_gamma_type = PNG_BACKGROUND_GAMMA_SCREEN as u8;
                }
            } else if self.color_type == PNG_COLOR_TYPE_PALETTE
                // RGB_TO_GRAY needs to have non-gamma-corrected values!
                && ((self.transformations & PNG_EXPAND) == 0 || (self.transformations & PNG_RGB_TO_GRAY) == 0)
            {
                // Transformation does not include PNG_BACKGROUND
                let num_palette = self.num_palette as usize;
                let gamma_table = self.gamma_table.take();
                {
                    let gt = gamma_table.as_deref().unwrap_or(&[]);
                    let at = |i: u8| -> u8 { gt.get(i as usize).copied().unwrap_or(0) };
                    // NOTE: there are other transformations that should probably be in here too.
                    for i in 0..num_palette {
                        if let Some(p) = self.palette.get_mut(i) {
                            p.red = at(p.red);
                            p.green = at(p.green);
                            p.blue = at(p.blue);
                        }
                    }
                }
                self.gamma_table = gamma_table;

                // Done the gamma correction.
                self.transformations &= !PNG_GAMMA;
            }
        }

        // No GAMMA transformation (the C `else` branch of the table-building `if`, hanging into the background
        // block below).
        if !handled_gamma_branch
            && (self.transformations & PNG_COMPOSE) != 0
            && self.color_type == PNG_COLOR_TYPE_PALETTE
        {
            let istop = self.num_trans as usize;
            let back = Color {
                red: self.background.red as u8,
                green: self.background.green as u8,
                blue: self.background.blue as u8,
            };

            for i in 0..istop {
                let ta = self.trans_alpha.get(i).copied().unwrap_or(0);
                if let Some(p) = self.palette.get_mut(i) {
                    if ta == 0 {
                        *p = back;
                    } else if ta != 0xff {
                        // The png_composite() macro is defined in png.h
                        p.red = png_composite(p.red as u32, ta as u32, back.red as u32);
                        p.green = png_composite(p.green as u32, ta as u32, back.green as u32);
                        p.blue = png_composite(p.blue as u32, ta as u32, back.blue as u32);
                    }
                }
            }

            self.transformations &= !PNG_COMPOSE;
        }

        if (self.transformations & PNG_SHIFT) != 0
            && (self.transformations & PNG_EXPAND) == 0
            && self.color_type == PNG_COLOR_TYPE_PALETTE
        {
            let istop = self.num_palette as usize;
            let mut shift = 8 - self.sig_bit.red as i32;

            self.transformations &= !PNG_SHIFT;

            // significant bits can be in the range 1 to 7 for a meaningful result, if the number of significant bits
            // is 0 then no shift is done (this is an error condition which is silently ignored.)
            if shift > 0 && shift < 8 {
                for i in 0..istop {
                    if let Some(p) = self.palette.get_mut(i) {
                        let component = (p.red as i32) >> shift;
                        p.red = component as u8;
                    }
                }
            }

            shift = 8 - self.sig_bit.green as i32;
            if shift > 0 && shift < 8 {
                for i in 0..istop {
                    if let Some(p) = self.palette.get_mut(i) {
                        let component = (p.green as i32) >> shift;
                        p.green = component as u8;
                    }
                }
            }

            shift = 8 - self.sig_bit.blue as i32;
            if shift > 0 && shift < 8 {
                for i in 0..istop {
                    if let Some(p) = self.palette.get_mut(i) {
                        let component = (p.blue as i32) >> shift;
                        p.blue = component as u8;
                    }
                }
            }
        }
        Ok(())
    }

    /// Modify the info structure to reflect the transformations.
    // C: pngrtran.c:png_read_transform_info
    pub fn read_transform_info(&mut self, info: &mut Info) -> Result<()> {
        if info.color_type == PNG_COLOR_TYPE_PALETTE
            && !info.palette.is_empty()
            && !self.palette.is_empty()
        {
            // Sync info_ptr->palette with png_ptr->palette, which may have been modified by
            // png_init_read_transformations (e.g. for gamma correction or background compositing).
            let n = (PNG_MAX_PALETTE_LENGTH as usize)
                .min(info.palette.len())
                .min(self.palette.len());
            info.palette[..n].copy_from_slice(&self.palette[..n]);
        }

        if (self.transformations & PNG_EXPAND) != 0 {
            if info.color_type == PNG_COLOR_TYPE_PALETTE {
                // This check must match what actually happens in png_do_expand_palette.
                if self.num_trans > 0 {
                    info.color_type = PNG_COLOR_TYPE_RGB_ALPHA;
                } else {
                    info.color_type = PNG_COLOR_TYPE_RGB;
                }

                info.bit_depth = 8;
                info.num_trans = 0;

                if self.palette.is_empty() {
                    return Err(self.error("Palette is NULL in indexed image"));
                }
            } else {
                if self.num_trans != 0 && (self.transformations & PNG_EXPAND_tRNS) != 0 {
                    info.color_type |= PNG_COLOR_MASK_ALPHA;
                }
                if info.bit_depth < 8 {
                    info.bit_depth = 8;
                }

                info.num_trans = 0;
            }
        }

        // The following is almost certainly wrong unless the background value is in the screen space!
        if (self.transformations & PNG_COMPOSE) != 0 {
            info.background = self.background;
        }

        // The following used to be conditional on PNG_GAMMA (prior to 1.5.4); it only changes the result of
        // png_get_gAMA.
        info.gamma = self.file_gamma;

        if info.bit_depth == 16 {
            // PNG_READ_16BIT_SUPPORTED
            if (self.transformations & PNG_SCALE_16_TO_8) != 0 {
                info.bit_depth = 8;
            }

            if (self.transformations & PNG_16_TO_8) != 0 {
                info.bit_depth = 8;
            }
        }

        if (self.transformations & PNG_GRAY_TO_RGB) != 0 {
            info.color_type |= PNG_COLOR_MASK_COLOR;
        }

        if (self.transformations & PNG_RGB_TO_GRAY) != 0 {
            info.color_type &= !PNG_COLOR_MASK_COLOR;
        }

        if (self.transformations & PNG_QUANTIZE) != 0
            && (info.color_type == PNG_COLOR_TYPE_RGB
                || info.color_type == PNG_COLOR_TYPE_RGB_ALPHA)
            && !self.palette_lookup.is_empty()
            && info.bit_depth == 8
        {
            info.color_type = PNG_COLOR_TYPE_PALETTE;
        }

        if (self.transformations & PNG_EXPAND_16) != 0
            && info.bit_depth == 8
            && info.color_type != PNG_COLOR_TYPE_PALETTE
        {
            info.bit_depth = 16;
        }

        if (self.transformations & PNG_PACK) != 0 && info.bit_depth < 8 {
            info.bit_depth = 8;
        }

        if info.color_type == PNG_COLOR_TYPE_PALETTE {
            info.channels = 1;
        } else if (info.color_type & PNG_COLOR_MASK_COLOR) != 0 {
            info.channels = 3;
        } else {
            info.channels = 1;
        }

        if (self.transformations & PNG_STRIP_ALPHA) != 0 {
            info.color_type &= !PNG_COLOR_MASK_ALPHA;
            info.num_trans = 0;
        }

        if (info.color_type & PNG_COLOR_MASK_ALPHA) != 0 {
            info.channels = info.channels.wrapping_add(1);
        }

        // STRIP_ALPHA and FILLER allowed: MASK_ALPHA bit stripped above
        if (self.transformations & PNG_FILLER) != 0
            && (info.color_type == PNG_COLOR_TYPE_RGB || info.color_type == PNG_COLOR_TYPE_GRAY)
        {
            info.channels = info.channels.wrapping_add(1);
            // If adding a true alpha channel not just filler
            if (self.transformations & PNG_ADD_ALPHA) != 0 {
                info.color_type |= PNG_COLOR_MASK_ALPHA;
            }
        }

        if (self.transformations & PNG_USER_TRANSFORM as u32) != 0 {
            if self.user_transform_depth != 0 {
                info.bit_depth = self.user_transform_depth;
            }

            if self.user_transform_channels != 0 {
                info.channels = self.user_transform_channels;
            }
        }

        info.pixel_depth = info.channels.wrapping_mul(info.bit_depth);

        info.rowbytes = png_rowbytes(info.pixel_depth as usize, info.width as usize);

        // Cache the above value in png_struct so that we can later check in png_rowbytes that the user buffer won't
        // get overwritten.
        self.info_rowbytes = info.rowbytes;
        Ok(())
    }

    /// Transform the row.  The order of transformations is significant, and is very touchy.
    // C: pngrtran.c:png_do_read_transformations
    pub fn do_read_transformations(&mut self, row_info: &mut RowInfo) -> Result<()> {
        if self.big_row_buf.len() <= ROW_OFF {
            // png_ptr->row_buf == NULL
            return Err(self.error("NULL row buffer"));
        }
        // Take the row out of the Png (restored on every path) so the transforms can use `&Png` / `&mut Png`.
        let mut buf = std::mem::take(&mut self.big_row_buf);
        let r = self.do_read_transformations_buf(row_info, &mut buf);
        self.big_row_buf = buf;
        r
    }

    /// `buf` is `png_ptr->big_row_buf`; `row_buf` is `buf[ROW_OFF..]` and the pixels start at `buf[ROW_OFF + 1]`.
    fn do_read_transformations_buf(
        &mut self,
        row_info: &mut RowInfo,
        buf: &mut [u8],
    ) -> Result<()> {
        const P: usize = ROW_OFF + 1;

        // PNG_FLAG_DETECT_UNINITIALIZED was added in 1.5.4.
        if (self.flags & PNG_FLAG_DETECT_UNINITIALIZED) != 0
            && (self.flags & PNG_FLAG_ROW_INIT) == 0
        {
            // Application has failed to call either png_read_start_image() or png_read_update_info() after
            // setting transforms that expand pixels.
            return Err(self.error("Uninitialized row"));
        }

        if (self.transformations & PNG_EXPAND) != 0 {
            if row_info.color_type == PNG_COLOR_TYPE_PALETTE {
                // HOOK(simd): PNG_ARM_NEON_INTRINSICS_AVAILABLE: if num_trans > 0 && bit_depth == 8 and
                // riffled_palette is empty, allocate 256*4 bytes and call png_riffle_palette_neon(png_ptr).
                do_expand_palette(
                    self,
                    row_info,
                    &mut buf[P..],
                    &self.palette,
                    &self.trans_alpha,
                    self.num_trans as i32,
                );
            } else if self.num_trans != 0 && (self.transformations & PNG_EXPAND_tRNS) != 0 {
                do_expand(row_info, &mut buf[P..], Some(&self.trans_color));
            } else {
                do_expand(row_info, &mut buf[P..], None);
            }
        }

        if (self.transformations & PNG_STRIP_ALPHA) != 0
            && (self.transformations & PNG_COMPOSE) == 0
            && (row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA
                || row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA)
        {
            crate::trans::do_strip_channel(
                row_info,
                &mut buf[P..],
                0, /* at_start == false, because SWAP_ALPHA happens later */
            );
        }

        if (self.transformations & PNG_RGB_TO_GRAY) != 0 {
            let rgb_error = do_rgb_to_gray(self, row_info, &mut buf[P..]);

            if rgb_error != 0 {
                self.rgb_to_gray_status = 1;
                if (self.transformations & PNG_RGB_TO_GRAY) == PNG_RGB_TO_GRAY_WARN {
                    self.warning("png_do_rgb_to_gray found nongray pixel");
                }

                if (self.transformations & PNG_RGB_TO_GRAY) == PNG_RGB_TO_GRAY_ERR {
                    return Err(self.error("png_do_rgb_to_gray found nongray pixel"));
                }
            }
        }

        // If gray -> RGB, do so now only if background is non-gray; else do later for performance reasons
        if (self.transformations & PNG_GRAY_TO_RGB) != 0
            && (self.mode & PNG_BACKGROUND_IS_GRAY) == 0
        {
            do_gray_to_rgb(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_COMPOSE) != 0 {
            do_compose(row_info, &mut buf[P..], self);
        }

        if (self.transformations & PNG_GAMMA) != 0
            // Because RGB_TO_GRAY does the gamma transform.
            && (self.transformations & PNG_RGB_TO_GRAY) == 0
            // Because PNG_COMPOSE does the gamma transform if there is something to do (if there is an alpha channel
            // or transparency.)
            && !((self.transformations & PNG_COMPOSE) != 0
                && (self.num_trans != 0 || (self.color_type & PNG_COLOR_MASK_ALPHA) != 0))
            // Because png_init_read_transformations transforms the palette, unless RGB_TO_GRAY will do the transform.
            && self.color_type != PNG_COLOR_TYPE_PALETTE
        {
            do_gamma(row_info, &mut buf[P..], self);
        }

        if (self.transformations & PNG_STRIP_ALPHA) != 0
            && (self.transformations & PNG_COMPOSE) != 0
            && (row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA
                || row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA)
        {
            crate::trans::do_strip_channel(
                row_info,
                &mut buf[P..],
                0, /* at_start == false, because SWAP_ALPHA happens later */
            );
        }

        if (self.transformations & PNG_ENCODE_ALPHA) != 0
            && (row_info.color_type & PNG_COLOR_MASK_ALPHA) != 0
        {
            do_encode_alpha(row_info, &mut buf[P..], self);
        }

        if (self.transformations & PNG_SCALE_16_TO_8) != 0 {
            do_scale_16_to_8(row_info, &mut buf[P..]);
        }

        // There is no harm in doing both of these because only one has any effect, by putting the 'scale' option
        // first if the app asks for scale this is what happens.
        if (self.transformations & PNG_16_TO_8) != 0 {
            do_chop(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_QUANTIZE) != 0 {
            do_quantize(
                row_info,
                &mut buf[P..],
                &self.palette_lookup,
                &self.quantize_index,
            );
        }

        // Do the expansion now, after all the arithmetic has been done.
        if (self.transformations & PNG_EXPAND_16) != 0 {
            do_expand_16(row_info, &mut buf[P..]);
        }

        // NOTE: moved here in 1.5.4 (from much later in this list.)
        if (self.transformations & PNG_GRAY_TO_RGB) != 0
            && (self.mode & PNG_BACKGROUND_IS_GRAY) != 0
        {
            do_gray_to_rgb(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_INVERT_MONO) != 0 {
            crate::trans::do_invert(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_INVERT_ALPHA) != 0 {
            do_read_invert_alpha(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_SHIFT) != 0 {
            do_unshift(row_info, &mut buf[P..], &self.shift);
        }

        if (self.transformations & PNG_PACK) != 0 {
            do_unpack(row_info, &mut buf[P..]);
        }

        // Added at libpng-1.5.10
        if row_info.color_type == PNG_COLOR_TYPE_PALETTE && self.num_palette_max >= 0 {
            let mut max = self.num_palette_max;
            crate::trans::check_palette_indexes(
                self.num_palette,
                &mut max,
                row_info,
                &buf[ROW_OFF..],
            );
            self.num_palette_max = max;
        }

        if (self.transformations & PNG_BGR) != 0 {
            crate::trans::do_bgr(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_PACKSWAP) != 0 {
            crate::trans::do_packswap(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_FILLER) != 0 {
            do_read_filler(row_info, &mut buf[P..], self.filler as u32, self.flags);
        }

        if (self.transformations & PNG_SWAP_ALPHA) != 0 {
            do_read_swap_alpha(row_info, &mut buf[P..]);
        }

        // PNG_READ_16BIT_SUPPORTED && PNG_READ_SWAP_SUPPORTED
        if (self.transformations & PNG_SWAP_BYTES) != 0 {
            crate::trans::do_swap(row_info, &mut buf[P..]);
        }

        if (self.transformations & PNG_USER_TRANSFORM as u32) != 0 {
            if let Some(mut f) = self.read_user_transform_fn.take() {
                // User read transform function: (png_ptr, row_info, start of pixel data for row)
                let r = f(self, row_info, &mut buf[P..]);
                // Restore unless the callback installed a replacement.
                if self.read_user_transform_fn.is_none() {
                    self.read_user_transform_fn = Some(f);
                }
                r?;
            }
            if self.user_transform_depth != 0 {
                row_info.bit_depth = self.user_transform_depth;
            }

            if self.user_transform_channels != 0 {
                row_info.channels = self.user_transform_channels;
            }
            row_info.pixel_depth = row_info.bit_depth.wrapping_mul(row_info.channels);

            row_info.rowbytes =
                png_rowbytes(row_info.pixel_depth as usize, row_info.width as usize);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Row transforms
// ---------------------------------------------------------------------------------------------------------------

/// `*(--dp) = *(--sp)` on `row`.
macro_rules! mv {
    ($row:ident, $dp:ident, $sp:ident) => {{
        $dp -= 1;
        $sp -= 1;
        $row[$dp] = $row[$sp];
    }};
}
/// `*(--dp) = value`.
macro_rules! put {
    ($row:ident, $dp:ident, $v:expr) => {{
        let v = $v;
        $dp -= 1;
        $row[$dp] = v;
    }};
}
/// `*(dp--) = value` with wrapping decrement (the final decrement may leave the row).
macro_rules! wr {
    ($row:ident, $dp:ident, $v:expr) => {{
        let v = $v;
        $row[$dp] = v;
        $dp = $dp.wrapping_sub(1);
    }};
}

#[inline]
fn g8(t: &[u8], i: usize) -> u8 {
    t.get(i).copied().unwrap_or(0)
}

/// `table[lo >> shift][hi]` of a 16-bit gamma table.
#[inline]
fn t16(t: &[Vec<u16>], shift: i32, lo: u8, hi: u8) -> u16 {
    let idx = (lo as u32).checked_shr(shift as u32).unwrap_or(0) as usize;
    t.get(idx)
        .and_then(|r| r.get(hi as usize))
        .copied()
        .unwrap_or(0)
}

#[inline]
fn rd16(row: &[u8], i: usize) -> u16 {
    (((row[i] as u32) << 8) + row[i + 1] as u32) as u16
}

#[inline]
fn wr16(row: &mut [u8], i: usize, v: u16) {
    row[i] = ((v >> 8) & 0xff) as u8;
    row[i + 1] = (v & 0xff) as u8;
}

/// Unpack pixels of 1, 2, or 4 bits per pixel into 1 byte per pixel, without changing the actual values.
// C: pngrtran.c:png_do_unpack
pub fn do_unpack(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.bit_depth < 8 {
        let row_width = row_info.width;

        match row_info.bit_depth {
            1 => {
                let mut sp = (row_width.wrapping_sub(1) >> 3) as usize;
                let mut dp = (row_width as usize).wrapping_sub(1);
                let mut shift: u32 = 7u32.wrapping_sub(row_width.wrapping_add(7) & 0x07);
                for _ in 0..row_width {
                    row[dp] = (row[sp] >> shift) & 0x01;

                    if shift == 7 {
                        shift = 0;
                        sp = sp.wrapping_sub(1);
                    } else {
                        shift += 1;
                    }

                    dp = dp.wrapping_sub(1);
                }
            }
            2 => {
                let mut sp = (row_width.wrapping_sub(1) >> 2) as usize;
                let mut dp = (row_width as usize).wrapping_sub(1);
                let mut shift: u32 = (3u32.wrapping_sub(row_width.wrapping_add(3) & 0x03)) << 1;
                for _ in 0..row_width {
                    row[dp] = (row[sp] >> shift) & 0x03;

                    if shift == 6 {
                        shift = 0;
                        sp = sp.wrapping_sub(1);
                    } else {
                        shift += 2;
                    }

                    dp = dp.wrapping_sub(1);
                }
            }
            4 => {
                let mut sp = (row_width.wrapping_sub(1) >> 1) as usize;
                let mut dp = (row_width as usize).wrapping_sub(1);
                let mut shift: u32 = (1u32.wrapping_sub(row_width.wrapping_add(1) & 0x01)) << 2;
                for _ in 0..row_width {
                    row[dp] = (row[sp] >> shift) & 0x0f;

                    if shift == 4 {
                        shift = 0;
                        sp = sp.wrapping_sub(1);
                    } else {
                        shift = 4;
                    }

                    dp = dp.wrapping_sub(1);
                }
            }
            _ => {}
        }
        row_info.bit_depth = 8;
        row_info.pixel_depth = 8u8.wrapping_mul(row_info.channels);
        row_info.rowbytes = (row_width as usize).wrapping_mul(row_info.channels as usize);
    }
}

/// Reverse the effects of png_do_shift: shifts the pixels back to their significant bits values.
// C: pngrtran.c:png_do_unshift
pub fn do_unshift(row_info: &mut RowInfo, row: &mut [u8], sig_bits: &Color8) {
    // The palette case has already been handled in the _init routine.
    let color_type = row_info.color_type;

    if color_type != PNG_COLOR_TYPE_PALETTE {
        let mut shift = [0i32; 4];
        let mut channels = 0usize;
        let bit_depth = row_info.bit_depth as i32;

        if (color_type & PNG_COLOR_MASK_COLOR) != 0 {
            shift[channels] = bit_depth - sig_bits.red as i32;
            channels += 1;
            shift[channels] = bit_depth - sig_bits.green as i32;
            channels += 1;
            shift[channels] = bit_depth - sig_bits.blue as i32;
            channels += 1;
        } else {
            shift[channels] = bit_depth - sig_bits.gray as i32;
            channels += 1;
        }

        if (color_type & PNG_COLOR_MASK_ALPHA) != 0 {
            shift[channels] = bit_depth - sig_bits.alpha as i32;
            channels += 1;
        }

        {
            let mut have_shift = false;

            for c in 0..channels {
                // A shift of more than the bit depth is an error condition but it gets ignored here.
                if shift[c] <= 0 || shift[c] >= bit_depth {
                    shift[c] = 0;
                } else {
                    have_shift = true;
                }
            }

            if !have_shift {
                return;
            }
        }

        match bit_depth {
            2 => {
                // Must be 2bpp gray
                for bp in row[..row_info.rowbytes].iter_mut() {
                    let b = (*bp >> 1) & 0x55;
                    *bp = b;
                }
            }
            4 => {
                // Must be 4bpp gray
                let gray_shift = shift[0];
                let mut mask: i32 = 0xf >> gray_shift;

                mask |= mask << 4;

                for bp in row[..row_info.rowbytes].iter_mut() {
                    let b = ((*bp as i32) >> gray_shift) & mask;
                    *bp = b as u8;
                }
            }
            8 => {
                // Single byte components, G, GA, RGB, RGBA
                let mut channel = 0usize;
                for bp in row[..row_info.rowbytes].iter_mut() {
                    let b = (*bp as i32) >> shift[channel];
                    channel += 1;
                    if channel >= channels {
                        channel = 0;
                    }
                    *bp = b as u8;
                }
            }
            16 => {
                // Double byte components, G, GA, RGB, RGBA
                let mut bp = 0usize;
                let bp_end = row_info.rowbytes;
                let mut channel = 0usize;

                while bp < bp_end {
                    let mut value: i32 = ((row[bp] as i32) << 8) + row[bp + 1] as i32;

                    value >>= shift[channel];
                    channel += 1;
                    if channel >= channels {
                        channel = 0;
                    }
                    row[bp] = (value >> 8) as u8;
                    bp += 1;
                    row[bp] = value as u8;
                    bp += 1;
                }
            }
            _ => {
                // Must be 1bpp gray: should not be here!
            }
        }
    }
}

/// Scale rows of bit depth 16 down to 8 accurately.
// C: pngrtran.c:png_do_scale_16_to_8
pub fn do_scale_16_to_8(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.bit_depth == 16 {
        let mut sp = 0usize; // source
        let mut dp = 0usize; // destination
        let ep = row_info.rowbytes; // end+1

        while sp < ep {
            // (V * 255 + 32895) >> 16 computed by correcting the high byte; must be signed!
            let mut tmp: i32 = row[sp] as i32;
            sp += 1;
            tmp += ((row[sp] as i32 - tmp + 128) * 65535) >> 24;
            sp += 1;
            row[dp] = tmp as u8;
            dp += 1;
        }

        row_info.bit_depth = 8;
        row_info.pixel_depth = 8u8.wrapping_mul(row_info.channels);
        row_info.rowbytes = (row_info.width as usize).wrapping_mul(row_info.channels as usize);
    }
}

/// Simply discard the low byte.
// C: pngrtran.c:png_do_chop
pub fn do_chop(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.bit_depth == 16 {
        let mut sp = 0usize; // source
        let mut dp = 0usize; // destination
        let ep = row_info.rowbytes; // end+1

        while sp < ep {
            row[dp] = row[sp];
            dp += 1;
            sp += 2; // skip low byte
        }

        row_info.bit_depth = 8;
        row_info.pixel_depth = 8u8.wrapping_mul(row_info.channels);
        row_info.rowbytes = (row_info.width as usize).wrapping_mul(row_info.channels as usize);
    }
}

// C: pngrtran.c:png_do_read_swap_alpha
pub fn do_read_swap_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    let row_width = row_info.width;

    if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
        // This converts from RGBA to ARGB
        if row_info.bit_depth == 8 {
            let mut sp = row_info.rowbytes;
            let mut dp = sp;

            for _ in 0..row_width {
                sp -= 1;
                let save = row[sp];
                mv!(row, dp, sp);
                mv!(row, dp, sp);
                mv!(row, dp, sp);
                put!(row, dp, save);
            }
        }
        // This converts from RRGGBBAA to AARRGGBB
        else {
            let mut sp = row_info.rowbytes;
            let mut dp = sp;

            for _ in 0..row_width {
                sp -= 1;
                let save0 = row[sp];
                sp -= 1;
                let save1 = row[sp];
                for _ in 0..6 {
                    mv!(row, dp, sp);
                }
                put!(row, dp, save0);
                put!(row, dp, save1);
            }
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
        // This converts from GA to AG
        if row_info.bit_depth == 8 {
            let mut sp = row_info.rowbytes;
            let mut dp = sp;

            for _ in 0..row_width {
                sp -= 1;
                let save = row[sp];
                mv!(row, dp, sp);
                put!(row, dp, save);
            }
        }
        // This converts from GGAA to AAGG
        else {
            let mut sp = row_info.rowbytes;
            let mut dp = sp;

            for _ in 0..row_width {
                sp -= 1;
                let save0 = row[sp];
                sp -= 1;
                let save1 = row[sp];
                mv!(row, dp, sp);
                mv!(row, dp, sp);
                put!(row, dp, save0);
                put!(row, dp, save1);
            }
        }
    }
}

// C: pngrtran.c:png_do_read_invert_alpha
pub fn do_read_invert_alpha(row_info: &mut RowInfo, row: &mut [u8]) {
    let row_width = row_info.width;
    if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA {
        if row_info.bit_depth == 8 {
            // This inverts the alpha channel in RGBA
            let mut sp = row_info.rowbytes;

            for _ in 0..row_width {
                sp -= 1;
                row[sp] = 255u8.wrapping_sub(row[sp]);

                // (the C copies the three color bytes onto themselves; it simply skips them)
                sp -= 3;
            }
        }
        // This inverts the alpha channel in RRGGBBAA
        else {
            let mut sp = row_info.rowbytes;

            for _ in 0..row_width {
                sp -= 1;
                row[sp] = 255u8.wrapping_sub(row[sp]);
                sp -= 1;
                row[sp] = 255u8.wrapping_sub(row[sp]);

                sp -= 6;
            }
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
        if row_info.bit_depth == 8 {
            // This inverts the alpha channel in GA
            let mut sp = row_info.rowbytes;
            let mut dp = sp;

            for _ in 0..row_width {
                // *(--dp) = 255 - *(--sp)
                sp -= 1;
                dp -= 1;
                row[dp] = 255u8.wrapping_sub(row[sp]);
                mv!(row, dp, sp);
            }
        } else {
            // This inverts the alpha channel in GGAA
            let mut sp = row_info.rowbytes;

            for _ in 0..row_width {
                sp -= 1;
                row[sp] = 255u8.wrapping_sub(row[sp]);
                sp -= 1;
                row[sp] = 255u8.wrapping_sub(row[sp]);

                sp -= 2;
            }
        }
    }
}

/// Add filler channel if we have RGB color.
// C: pngrtran.c:png_do_read_filler
pub fn do_read_filler(row_info: &mut RowInfo, row: &mut [u8], filler: u32, flags: u32) {
    let row_width = row_info.width;
    let rw = row_width as usize;

    let hi_filler = (filler >> 8) as u8;
    let lo_filler = filler as u8;

    if row_info.color_type == PNG_COLOR_TYPE_GRAY {
        if row_info.bit_depth == 8 {
            if (flags & PNG_FLAG_FILLER_AFTER) != 0 {
                // This changes the data from G to GX
                let mut sp = rw;
                let mut dp = sp + rw;
                for _ in 1..row_width {
                    put!(row, dp, lo_filler);
                    mv!(row, dp, sp);
                }
                if dp > 0 {
                    put!(row, dp, lo_filler);
                }
                row_info.channels = 2;
                row_info.pixel_depth = 16;
                row_info.rowbytes = rw * 2;
            } else {
                // This changes the data from G to XG
                let mut sp = rw;
                let mut dp = sp + rw;
                for _ in 0..row_width {
                    mv!(row, dp, sp);
                    put!(row, dp, lo_filler);
                }
                row_info.channels = 2;
                row_info.pixel_depth = 16;
                row_info.rowbytes = rw * 2;
            }
        } else if row_info.bit_depth == 16 {
            if (flags & PNG_FLAG_FILLER_AFTER) != 0 {
                // This changes the data from GG to GGXX
                let mut sp = rw * 2;
                let mut dp = sp + rw * 2;
                for _ in 1..row_width {
                    put!(row, dp, lo_filler);
                    put!(row, dp, hi_filler);
                    mv!(row, dp, sp);
                    mv!(row, dp, sp);
                }
                if dp > 1 {
                    put!(row, dp, lo_filler);
                    put!(row, dp, hi_filler);
                }
                row_info.channels = 2;
                row_info.pixel_depth = 32;
                row_info.rowbytes = rw * 4;
            } else {
                // This changes the data from GG to XXGG
                let mut sp = rw * 2;
                let mut dp = sp + rw * 2;
                for _ in 0..row_width {
                    mv!(row, dp, sp);
                    mv!(row, dp, sp);
                    put!(row, dp, lo_filler);
                    put!(row, dp, hi_filler);
                }
                row_info.channels = 2;
                row_info.pixel_depth = 32;
                row_info.rowbytes = rw * 4;
            }
        }
    }
    // COLOR_TYPE == GRAY
    else if row_info.color_type == PNG_COLOR_TYPE_RGB {
        if row_info.bit_depth == 8 {
            if (flags & PNG_FLAG_FILLER_AFTER) != 0 {
                // This changes the data from RGB to RGBX
                let mut sp = rw * 3;
                let mut dp = sp + rw;
                for _ in 1..row_width {
                    put!(row, dp, lo_filler);
                    mv!(row, dp, sp);
                    mv!(row, dp, sp);
                    mv!(row, dp, sp);
                }
                if dp > 0 {
                    put!(row, dp, lo_filler);
                }
                row_info.channels = 4;
                row_info.pixel_depth = 32;
                row_info.rowbytes = rw * 4;
            } else {
                // This changes the data from RGB to XRGB
                let mut sp = rw * 3;
                let mut dp = sp + rw;
                for _ in 0..row_width {
                    mv!(row, dp, sp);
                    mv!(row, dp, sp);
                    mv!(row, dp, sp);
                    put!(row, dp, lo_filler);
                }
                row_info.channels = 4;
                row_info.pixel_depth = 32;
                row_info.rowbytes = rw * 4;
            }
        } else if row_info.bit_depth == 16 {
            if (flags & PNG_FLAG_FILLER_AFTER) != 0 {
                // This changes the data from RRGGBB to RRGGBBXX
                let mut sp = rw * 6;
                let mut dp = sp + rw * 2;
                for _ in 1..row_width {
                    put!(row, dp, lo_filler);
                    put!(row, dp, hi_filler);
                    for _ in 0..6 {
                        mv!(row, dp, sp);
                    }
                }
                if dp > 1 {
                    put!(row, dp, lo_filler);
                    put!(row, dp, hi_filler);
                }
                row_info.channels = 4;
                row_info.pixel_depth = 64;
                row_info.rowbytes = rw * 8;
            } else {
                // This changes the data from RRGGBB to XXRRGGBB
                let mut sp = rw * 6;
                let mut dp = sp + rw * 2;
                for _ in 0..row_width {
                    for _ in 0..6 {
                        mv!(row, dp, sp);
                    }
                    put!(row, dp, lo_filler);
                    put!(row, dp, hi_filler);
                }

                row_info.channels = 4;
                row_info.pixel_depth = 64;
                row_info.rowbytes = rw * 8;
            }
        }
    } // COLOR_TYPE == RGB
}

/// Expand grayscale files to RGB, with or without alpha.
// C: pngrtran.c:png_do_gray_to_rgb
pub fn do_gray_to_rgb(row_info: &mut RowInfo, row: &mut [u8]) {
    let row_width = row_info.width;
    let rw = row_width as usize;

    if row_info.bit_depth >= 8 && (row_info.color_type & PNG_COLOR_MASK_COLOR) == 0 {
        if row_info.color_type == PNG_COLOR_TYPE_GRAY {
            if row_info.bit_depth == 8 {
                // This changes G to RGB
                let mut sp = rw.wrapping_sub(1);
                let mut dp = sp.wrapping_add(rw * 2);
                for _ in 0..row_width {
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                }
            } else {
                // This changes GG to RRGGBB
                let mut sp = (rw * 2).wrapping_sub(1);
                let mut dp = sp.wrapping_add(rw * 4);
                for _ in 0..row_width {
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp - 1]);
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp - 1]);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                }
            }
        } else if row_info.color_type == PNG_COLOR_TYPE_GRAY_ALPHA {
            if row_info.bit_depth == 8 {
                // This changes GA to RGBA
                let mut sp = (rw * 2).wrapping_sub(1);
                let mut dp = sp.wrapping_add(rw * 2);
                for _ in 0..row_width {
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                }
            } else {
                // This changes GGAA to RRGGBBAA
                let mut sp = (rw * 4).wrapping_sub(1);
                let mut dp = sp.wrapping_add(rw * 4);
                for _ in 0..row_width {
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp - 1]);
                    wr!(row, dp, row[sp]);
                    wr!(row, dp, row[sp - 1]);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                }
            }
        }
        row_info.channels = row_info.channels.wrapping_add(2);
        row_info.color_type |= PNG_COLOR_MASK_COLOR;
        row_info.pixel_depth = row_info.channels.wrapping_mul(row_info.bit_depth);
        row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, rw);
    }
}

/// Reduce RGB files to grayscale, with or without alpha. Returns `rgb_error` (non-zero when a non-gray pixel was
/// found).
// C: pngrtran.c:png_do_rgb_to_gray
pub fn do_rgb_to_gray(png: &Png, row_info: &mut RowInfo, row: &mut [u8]) -> i32 {
    let mut rgb_error = 0i32;

    if (row_info.color_type & PNG_COLOR_MASK_PALETTE) == 0
        && (row_info.color_type & PNG_COLOR_MASK_COLOR) != 0
    {
        let rc = png.rgb_to_gray_red_coeff as u32;
        let gc = png.rgb_to_gray_green_coeff as u32;
        let bc = 32768u32.wrapping_sub(rc).wrapping_sub(gc);
        let row_width = row_info.width;
        let have_alpha = (row_info.color_type & PNG_COLOR_MASK_ALPHA) != 0;

        if row_info.bit_depth == 8 {
            // Notice that gamma to/from 1 are not necessarily inverses (if there is an overall gamma correction).
            if let (Some(gamma_from_1), Some(gamma_to_1)) =
                (png.gamma_from_1.as_deref(), png.gamma_to_1.as_deref())
            {
                let mut sp = 0usize;
                let mut dp = 0usize;

                for _ in 0..row_width {
                    let mut red = row[sp];
                    sp += 1;
                    let mut green = row[sp];
                    sp += 1;
                    let mut blue = row[sp];
                    sp += 1;

                    if red != green || red != blue {
                        red = g8(gamma_to_1, red as usize);
                        green = g8(gamma_to_1, green as usize);
                        blue = g8(gamma_to_1, blue as usize);

                        rgb_error |= 1;
                        let idx = (rc
                            .wrapping_mul(red as u32)
                            .wrapping_add(gc.wrapping_mul(green as u32))
                            .wrapping_add(bc.wrapping_mul(blue as u32))
                            .wrapping_add(16384))
                            >> 15;
                        row[dp] = g8(gamma_from_1, idx as usize);
                        dp += 1;
                    } else {
                        // If there is no overall correction the table will not be set.
                        if let Some(gamma_table) = png.gamma_table.as_deref() {
                            red = g8(gamma_table, red as usize);
                        }

                        row[dp] = red;
                        dp += 1;
                    }

                    if have_alpha {
                        row[dp] = row[sp];
                        dp += 1;
                        sp += 1;
                    }
                }
            } else {
                let mut sp = 0usize;
                let mut dp = 0usize;

                for _ in 0..row_width {
                    let red = row[sp];
                    sp += 1;
                    let green = row[sp];
                    sp += 1;
                    let blue = row[sp];
                    sp += 1;

                    if red != green || red != blue {
                        rgb_error |= 1;
                        // NOTE: this is the historical approach which simply truncates the results.
                        row[dp] = (rc
                            .wrapping_mul(red as u32)
                            .wrapping_add(gc.wrapping_mul(green as u32))
                            .wrapping_add(bc.wrapping_mul(blue as u32))
                            >> 15) as u8;
                        dp += 1;
                    } else {
                        row[dp] = red;
                        dp += 1;
                    }

                    if have_alpha {
                        row[dp] = row[sp];
                        dp += 1;
                        sp += 1;
                    }
                }
            }
        } else {
            // RGB bit_depth == 16
            if let (Some(gamma_16_to_1), Some(gamma_16_from_1)) =
                (png.gamma_16_to_1.as_deref(), png.gamma_16_from_1.as_deref())
            {
                let gamma_shift = png.gamma_shift;
                let mut sp = 0usize;
                let mut dp = 0usize;

                for _ in 0..row_width {
                    let hi = row[sp];
                    let lo = row[sp + 1];
                    sp += 2;
                    let red = ((hi as u16) << 8) | lo as u16;
                    let hi = row[sp];
                    let lo = row[sp + 1];
                    sp += 2;
                    let green = ((hi as u16) << 8) | lo as u16;
                    let hi = row[sp];
                    let lo = row[sp + 1];
                    sp += 2;
                    let blue = ((hi as u16) << 8) | lo as u16;

                    let w: u16;
                    if red == green && red == blue {
                        if let Some(gamma_16_table) = png.gamma_16_table.as_deref() {
                            w = t16(
                                gamma_16_table,
                                gamma_shift,
                                (red & 0xff) as u8,
                                (red >> 8) as u8,
                            );
                        } else {
                            w = red;
                        }
                    } else {
                        let red_1 = t16(
                            gamma_16_to_1,
                            gamma_shift,
                            (red & 0xff) as u8,
                            (red >> 8) as u8,
                        );
                        let green_1 = t16(
                            gamma_16_to_1,
                            gamma_shift,
                            (green & 0xff) as u8,
                            (green >> 8) as u8,
                        );
                        let blue_1 = t16(
                            gamma_16_to_1,
                            gamma_shift,
                            (blue & 0xff) as u8,
                            (blue >> 8) as u8,
                        );
                        let gray16 = ((rc
                            .wrapping_mul(red_1 as u32)
                            .wrapping_add(gc.wrapping_mul(green_1 as u32))
                            .wrapping_add(bc.wrapping_mul(blue_1 as u32))
                            .wrapping_add(16384))
                            >> 15) as u16;
                        w = t16(
                            gamma_16_from_1,
                            gamma_shift,
                            (gray16 & 0xff) as u8,
                            (gray16 >> 8) as u8,
                        );
                        rgb_error |= 1;
                    }

                    row[dp] = ((w >> 8) & 0xff) as u8;
                    dp += 1;
                    row[dp] = (w & 0xff) as u8;
                    dp += 1;

                    if have_alpha {
                        row[dp] = row[sp];
                        dp += 1;
                        sp += 1;
                        row[dp] = row[sp];
                        dp += 1;
                        sp += 1;
                    }
                }
            } else {
                let mut sp = 0usize;
                let mut dp = 0usize;

                for _ in 0..row_width {
                    let hi = row[sp];
                    let lo = row[sp + 1];
                    sp += 2;
                    let red = ((hi as u16) << 8) | lo as u16;
                    let hi = row[sp];
                    let lo = row[sp + 1];
                    sp += 2;
                    let green = ((hi as u16) << 8) | lo as u16;
                    let hi = row[sp];
                    let lo = row[sp + 1];
                    sp += 2;
                    let blue = ((hi as u16) << 8) | lo as u16;

                    if red != green || red != blue {
                        rgb_error |= 1;
                    }

                    // From 1.5.5 in the 16-bit case do the accurate conversion even in the 'fast' case - this is
                    // because this is where the code ends up when handling linear 16-bit data.
                    let gray16 = ((rc
                        .wrapping_mul(red as u32)
                        .wrapping_add(gc.wrapping_mul(green as u32))
                        .wrapping_add(bc.wrapping_mul(blue as u32))
                        .wrapping_add(16384))
                        >> 15) as u16;
                    row[dp] = ((gray16 >> 8) & 0xff) as u8;
                    dp += 1;
                    row[dp] = (gray16 & 0xff) as u8;
                    dp += 1;

                    if have_alpha {
                        row[dp] = row[sp];
                        dp += 1;
                        sp += 1;
                        row[dp] = row[sp];
                        dp += 1;
                        sp += 1;
                    }
                }
            }
        }

        row_info.channels = row_info.channels.wrapping_sub(2);
        row_info.color_type &= !PNG_COLOR_MASK_COLOR;
        row_info.pixel_depth = row_info.channels.wrapping_mul(row_info.bit_depth);
        row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_width as usize);
    }
    rgb_error
}

/// Replace any alpha or transparency with the supplied background color. "background" is already in the screen gamma,
/// while "background_1" is at a gamma of 1.0.  Paletted files have already been taken care of.
// C: pngrtran.c:png_do_compose
pub fn do_compose(row_info: &mut RowInfo, row: &mut [u8], png: &Png) {
    let gamma_table = png.gamma_table.as_deref();
    let gamma_from_1 = png.gamma_from_1.as_deref();
    let gamma_to_1 = png.gamma_to_1.as_deref();
    let gamma_16 = png.gamma_16_table.as_deref();
    let gamma_16_from_1 = png.gamma_16_from_1.as_deref();
    let gamma_16_to_1 = png.gamma_16_to_1.as_deref();
    let gamma_shift = png.gamma_shift;
    let optimize = (png.flags & PNG_FLAG_OPTIMIZE_ALPHA) != 0;
    let bg = &png.background;
    let bg1 = &png.background_1;
    let tc = &png.trans_color;

    let row_width = row_info.width;

    match row_info.color_type {
        PNG_COLOR_TYPE_GRAY => {
            match row_info.bit_depth {
                1 => {
                    let mut sp = 0usize;
                    let mut shift: i32 = 7;
                    for _ in 0..row_width {
                        if ((row[sp] >> shift) & 0x01) as u16 == tc.gray {
                            let mut tmp: u32 = row[sp] as u32 & (0x7f7fu32 >> (7 - shift));
                            tmp |= (bg.gray as u32) << shift;
                            row[sp] = (tmp & 0xff) as u8;
                        }

                        if shift == 0 {
                            shift = 7;
                            sp += 1;
                        } else {
                            shift -= 1;
                        }
                    }
                }
                2 => {
                    if let Some(gamma_table) = gamma_table {
                        let mut sp = 0usize;
                        let mut shift: i32 = 6;
                        for _ in 0..row_width {
                            if ((row[sp] >> shift) & 0x03) as u16 == tc.gray {
                                let mut tmp: u32 = row[sp] as u32 & (0x3f3fu32 >> (6 - shift));
                                tmp |= (bg.gray as u32) << shift;
                                row[sp] = (tmp & 0xff) as u8;
                            } else {
                                let p: u32 = ((row[sp] >> shift) & 0x03) as u32;
                                let g: u32 =
                                    (g8(gamma_table, (p | (p << 2) | (p << 4) | (p << 6)) as usize)
                                        as u32
                                        >> 6)
                                        & 0x03;
                                let mut tmp: u32 = row[sp] as u32 & (0x3f3fu32 >> (6 - shift));
                                tmp |= g << shift;
                                row[sp] = (tmp & 0xff) as u8;
                            }

                            if shift == 0 {
                                shift = 6;
                                sp += 1;
                            } else {
                                shift -= 2;
                            }
                        }
                    } else {
                        let mut sp = 0usize;
                        let mut shift: i32 = 6;
                        for _ in 0..row_width {
                            if ((row[sp] >> shift) & 0x03) as u16 == tc.gray {
                                let mut tmp: u32 = row[sp] as u32 & (0x3f3fu32 >> (6 - shift));
                                tmp |= (bg.gray as u32) << shift;
                                row[sp] = (tmp & 0xff) as u8;
                            }

                            if shift == 0 {
                                shift = 6;
                                sp += 1;
                            } else {
                                shift -= 2;
                            }
                        }
                    }
                }
                4 => {
                    if let Some(gamma_table) = gamma_table {
                        let mut sp = 0usize;
                        let mut shift: i32 = 4;
                        for _ in 0..row_width {
                            if ((row[sp] >> shift) & 0x0f) as u16 == tc.gray {
                                let mut tmp: u32 = row[sp] as u32 & (0x0f0fu32 >> (4 - shift));
                                tmp |= (bg.gray as u32) << shift;
                                row[sp] = (tmp & 0xff) as u8;
                            } else {
                                let p: u32 = ((row[sp] >> shift) & 0x0f) as u32;
                                let g: u32 =
                                    (g8(gamma_table, (p | (p << 4)) as usize) as u32 >> 4) & 0x0f;
                                let mut tmp: u32 = row[sp] as u32 & (0x0f0fu32 >> (4 - shift));
                                tmp |= g << shift;
                                row[sp] = (tmp & 0xff) as u8;
                            }

                            if shift == 0 {
                                shift = 4;
                                sp += 1;
                            } else {
                                shift -= 4;
                            }
                        }
                    } else {
                        let mut sp = 0usize;
                        let mut shift: i32 = 4;
                        for _ in 0..row_width {
                            if ((row[sp] >> shift) & 0x0f) as u16 == tc.gray {
                                let mut tmp: u32 = row[sp] as u32 & (0x0f0fu32 >> (4 - shift));
                                tmp |= (bg.gray as u32) << shift;
                                row[sp] = (tmp & 0xff) as u8;
                            }

                            if shift == 0 {
                                shift = 4;
                                sp += 1;
                            } else {
                                shift -= 4;
                            }
                        }
                    }
                }
                8 => {
                    let mut sp = 0usize;
                    if let Some(gamma_table) = gamma_table {
                        for _ in 0..row_width {
                            if row[sp] as u16 == tc.gray {
                                row[sp] = bg.gray as u8;
                            } else {
                                row[sp] = g8(gamma_table, row[sp] as usize);
                            }
                            sp += 1;
                        }
                    } else {
                        for _ in 0..row_width {
                            if row[sp] as u16 == tc.gray {
                                row[sp] = bg.gray as u8;
                            }
                            sp += 1;
                        }
                    }
                }
                16 => {
                    let mut sp = 0usize;
                    if let Some(gamma_16) = gamma_16 {
                        for _ in 0..row_width {
                            let mut v = rd16(row, sp);

                            if v == tc.gray {
                                // Background is already in screen gamma
                                wr16(row, sp, bg.gray);
                            } else {
                                v = t16(gamma_16, gamma_shift, row[sp + 1], row[sp]);
                                wr16(row, sp, v);
                            }
                            sp += 2;
                        }
                    } else {
                        for _ in 0..row_width {
                            let v = rd16(row, sp);

                            if v == tc.gray {
                                wr16(row, sp, bg.gray);
                            }
                            sp += 2;
                        }
                    }
                }
                _ => {}
            }
        }

        PNG_COLOR_TYPE_RGB => {
            if row_info.bit_depth == 8 {
                let mut sp = 0usize;
                if let Some(gamma_table) = gamma_table {
                    for _ in 0..row_width {
                        if row[sp] as u16 == tc.red
                            && row[sp + 1] as u16 == tc.green
                            && row[sp + 2] as u16 == tc.blue
                        {
                            row[sp] = bg.red as u8;
                            row[sp + 1] = bg.green as u8;
                            row[sp + 2] = bg.blue as u8;
                        } else {
                            row[sp] = g8(gamma_table, row[sp] as usize);
                            row[sp + 1] = g8(gamma_table, row[sp + 1] as usize);
                            row[sp + 2] = g8(gamma_table, row[sp + 2] as usize);
                        }
                        sp += 3;
                    }
                } else {
                    for _ in 0..row_width {
                        if row[sp] as u16 == tc.red
                            && row[sp + 1] as u16 == tc.green
                            && row[sp + 2] as u16 == tc.blue
                        {
                            row[sp] = bg.red as u8;
                            row[sp + 1] = bg.green as u8;
                            row[sp + 2] = bg.blue as u8;
                        }
                        sp += 3;
                    }
                }
            } else {
                // if (row_info->bit_depth == 16)
                let mut sp = 0usize;
                if let Some(gamma_16) = gamma_16 {
                    for _ in 0..row_width {
                        let r = rd16(row, sp);
                        let g = rd16(row, sp + 2);
                        let b = rd16(row, sp + 4);

                        if r == tc.red && g == tc.green && b == tc.blue {
                            // Background is already in screen gamma
                            wr16(row, sp, bg.red);
                            wr16(row, sp + 2, bg.green);
                            wr16(row, sp + 4, bg.blue);
                        } else {
                            let mut v = t16(gamma_16, gamma_shift, row[sp + 1], row[sp]);
                            wr16(row, sp, v);

                            v = t16(gamma_16, gamma_shift, row[sp + 3], row[sp + 2]);
                            wr16(row, sp + 2, v);

                            v = t16(gamma_16, gamma_shift, row[sp + 5], row[sp + 4]);
                            wr16(row, sp + 4, v);
                        }
                        sp += 6;
                    }
                } else {
                    for _ in 0..row_width {
                        let r = rd16(row, sp);
                        let g = rd16(row, sp + 2);
                        let b = rd16(row, sp + 4);

                        if r == tc.red && g == tc.green && b == tc.blue {
                            wr16(row, sp, bg.red);
                            wr16(row, sp + 2, bg.green);
                            wr16(row, sp + 4, bg.blue);
                        }
                        sp += 6;
                    }
                }
            }
        }

        PNG_COLOR_TYPE_GRAY_ALPHA => {
            if row_info.bit_depth == 8 {
                let mut sp = 0usize;
                if let (Some(gamma_to_1), Some(gamma_from_1), Some(gamma_table)) =
                    (gamma_to_1, gamma_from_1, gamma_table)
                {
                    for _ in 0..row_width {
                        let a = row[sp + 1] as u16;

                        if a == 0xff {
                            row[sp] = g8(gamma_table, row[sp] as usize);
                        } else if a == 0 {
                            // Background is already in screen gamma
                            row[sp] = bg.gray as u8;
                        } else {
                            let v = g8(gamma_to_1, row[sp] as usize);
                            let mut w = png_composite(v as u32, a as u32, bg1.gray as u32);
                            if !optimize {
                                w = g8(gamma_from_1, w as usize);
                            }
                            row[sp] = w;
                        }
                        sp += 2;
                    }
                } else {
                    for _ in 0..row_width {
                        let a = row[sp + 1];

                        if a == 0 {
                            row[sp] = bg.gray as u8;
                        } else if a < 0xff {
                            row[sp] = png_composite(row[sp] as u32, a as u32, bg.gray as u32);
                        }
                        sp += 2;
                    }
                }
            } else {
                // if (png_ptr->bit_depth == 16)
                let mut sp = 0usize;
                if let (Some(gamma_16), Some(gamma_16_from_1), Some(gamma_16_to_1)) =
                    (gamma_16, gamma_16_from_1, gamma_16_to_1)
                {
                    for _ in 0..row_width {
                        let a = rd16(row, sp + 2);

                        if a == 0xffff {
                            let v = t16(gamma_16, gamma_shift, row[sp + 1], row[sp]);
                            wr16(row, sp, v);
                        } else if a == 0 {
                            // Background is already in screen gamma
                            wr16(row, sp, bg.gray);
                        } else {
                            let g = t16(gamma_16_to_1, gamma_shift, row[sp + 1], row[sp]);
                            let v = png_composite_16(g as u32, a as u32, bg1.gray as u32);
                            let w = if optimize {
                                v
                            } else {
                                t16(
                                    gamma_16_from_1,
                                    gamma_shift,
                                    (v & 0xff) as u8,
                                    (v >> 8) as u8,
                                )
                            };
                            wr16(row, sp, w);
                        }
                        sp += 4;
                    }
                } else {
                    for _ in 0..row_width {
                        let a = rd16(row, sp + 2);

                        if a == 0 {
                            wr16(row, sp, bg.gray);
                        } else if a < 0xffff {
                            let g = rd16(row, sp);
                            let v = png_composite_16(g as u32, a as u32, bg.gray as u32);
                            wr16(row, sp, v);
                        }
                        sp += 4;
                    }
                }
            }
        }

        PNG_COLOR_TYPE_RGB_ALPHA => {
            if row_info.bit_depth == 8 {
                let mut sp = 0usize;
                if let (Some(gamma_to_1), Some(gamma_from_1), Some(gamma_table)) =
                    (gamma_to_1, gamma_from_1, gamma_table)
                {
                    for _ in 0..row_width {
                        let a = row[sp + 3];

                        if a == 0xff {
                            row[sp] = g8(gamma_table, row[sp] as usize);
                            row[sp + 1] = g8(gamma_table, row[sp + 1] as usize);
                            row[sp + 2] = g8(gamma_table, row[sp + 2] as usize);
                        } else if a == 0 {
                            // Background is already in screen gamma
                            row[sp] = bg.red as u8;
                            row[sp + 1] = bg.green as u8;
                            row[sp + 2] = bg.blue as u8;
                        } else {
                            let mut v = g8(gamma_to_1, row[sp] as usize);
                            let mut w = png_composite(v as u32, a as u32, bg1.red as u32);
                            if !optimize {
                                w = g8(gamma_from_1, w as usize);
                            }
                            row[sp] = w;

                            v = g8(gamma_to_1, row[sp + 1] as usize);
                            w = png_composite(v as u32, a as u32, bg1.green as u32);
                            if !optimize {
                                w = g8(gamma_from_1, w as usize);
                            }
                            row[sp + 1] = w;

                            v = g8(gamma_to_1, row[sp + 2] as usize);
                            w = png_composite(v as u32, a as u32, bg1.blue as u32);
                            if !optimize {
                                w = g8(gamma_from_1, w as usize);
                            }
                            row[sp + 2] = w;
                        }
                        sp += 4;
                    }
                } else {
                    for _ in 0..row_width {
                        let a = row[sp + 3];

                        if a == 0 {
                            row[sp] = bg.red as u8;
                            row[sp + 1] = bg.green as u8;
                            row[sp + 2] = bg.blue as u8;
                        } else if a < 0xff {
                            row[sp] = png_composite(row[sp] as u32, a as u32, bg.red as u32);
                            row[sp + 1] =
                                png_composite(row[sp + 1] as u32, a as u32, bg.green as u32);
                            row[sp + 2] =
                                png_composite(row[sp + 2] as u32, a as u32, bg.blue as u32);
                        }
                        sp += 4;
                    }
                }
            } else {
                // if (row_info->bit_depth == 16)
                let mut sp = 0usize;
                if let (Some(gamma_16), Some(gamma_16_from_1), Some(gamma_16_to_1)) =
                    (gamma_16, gamma_16_from_1, gamma_16_to_1)
                {
                    for _ in 0..row_width {
                        let a = rd16(row, sp + 6);

                        if a == 0xffff {
                            let mut v = t16(gamma_16, gamma_shift, row[sp + 1], row[sp]);
                            wr16(row, sp, v);

                            v = t16(gamma_16, gamma_shift, row[sp + 3], row[sp + 2]);
                            wr16(row, sp + 2, v);

                            v = t16(gamma_16, gamma_shift, row[sp + 5], row[sp + 4]);
                            wr16(row, sp + 4, v);
                        } else if a == 0 {
                            // Background is already in screen gamma
                            wr16(row, sp, bg.red);
                            wr16(row, sp + 2, bg.green);
                            wr16(row, sp + 4, bg.blue);
                        } else {
                            let mut v = t16(gamma_16_to_1, gamma_shift, row[sp + 1], row[sp]);
                            let mut w = png_composite_16(v as u32, a as u32, bg1.red as u32);
                            if !optimize {
                                w = t16(
                                    gamma_16_from_1,
                                    gamma_shift,
                                    (w & 0xff) as u8,
                                    (w >> 8) as u8,
                                );
                            }
                            wr16(row, sp, w);

                            v = t16(gamma_16_to_1, gamma_shift, row[sp + 3], row[sp + 2]);
                            w = png_composite_16(v as u32, a as u32, bg1.green as u32);
                            if !optimize {
                                w = t16(
                                    gamma_16_from_1,
                                    gamma_shift,
                                    (w & 0xff) as u8,
                                    (w >> 8) as u8,
                                );
                            }
                            wr16(row, sp + 2, w);

                            v = t16(gamma_16_to_1, gamma_shift, row[sp + 5], row[sp + 4]);
                            w = png_composite_16(v as u32, a as u32, bg1.blue as u32);
                            if !optimize {
                                w = t16(
                                    gamma_16_from_1,
                                    gamma_shift,
                                    (w & 0xff) as u8,
                                    (w >> 8) as u8,
                                );
                            }
                            wr16(row, sp + 4, w);
                        }
                        sp += 8;
                    }
                } else {
                    for _ in 0..row_width {
                        let a = rd16(row, sp + 6);

                        if a == 0 {
                            wr16(row, sp, bg.red);
                            wr16(row, sp + 2, bg.green);
                            wr16(row, sp + 4, bg.blue);
                        } else if a < 0xffff {
                            let r = rd16(row, sp);
                            let g = rd16(row, sp + 2);
                            let b = rd16(row, sp + 4);

                            let mut v = png_composite_16(r as u32, a as u32, bg.red as u32);
                            wr16(row, sp, v);

                            v = png_composite_16(g as u32, a as u32, bg.green as u32);
                            wr16(row, sp + 2, v);

                            v = png_composite_16(b as u32, a as u32, bg.blue as u32);
                            wr16(row, sp + 4, v);
                        }
                        sp += 8;
                    }
                }
            }
        }

        _ => {}
    }
}

/// Gamma correct the image, avoiding the alpha channel.  Make sure you do this after you deal with the transparency
/// issue on grayscale or RGB images.
// C: pngrtran.c:png_do_gamma
// line-by-line port of the C row transform: sp/dp mirror the C pointer walks (dp advances conditionally).
#[allow(clippy::explicit_counter_loop)]
pub fn do_gamma(row_info: &mut RowInfo, row: &mut [u8], png: &Png) {
    let gamma_table = png.gamma_table.as_deref();
    let gamma_16_table = png.gamma_16_table.as_deref();
    let gamma_shift = png.gamma_shift;

    let row_width = row_info.width;

    if (row_info.bit_depth <= 8 && gamma_table.is_some())
        || (row_info.bit_depth == 16 && gamma_16_table.is_some())
    {
        let gt = gamma_table.unwrap_or(&[]);
        let gt16 = gamma_16_table.unwrap_or(&[]);
        match row_info.color_type {
            PNG_COLOR_TYPE_RGB => {
                if row_info.bit_depth == 8 {
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;
                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;
                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;
                    }
                } else {
                    // if (row_info->bit_depth == 16)
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        for _ in 0..3 {
                            let v = t16(gt16, gamma_shift, row[sp + 1], row[sp]);
                            wr16(row, sp, v);
                            sp += 2;
                        }
                    }
                }
            }

            PNG_COLOR_TYPE_RGB_ALPHA => {
                if row_info.bit_depth == 8 {
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;

                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;

                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;

                        sp += 1;
                    }
                } else {
                    // if (row_info->bit_depth == 16)
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        let mut v = t16(gt16, gamma_shift, row[sp + 1], row[sp]);
                        wr16(row, sp, v);
                        sp += 2;

                        v = t16(gt16, gamma_shift, row[sp + 1], row[sp]);
                        wr16(row, sp, v);
                        sp += 2;

                        v = t16(gt16, gamma_shift, row[sp + 1], row[sp]);
                        wr16(row, sp, v);
                        sp += 4;
                    }
                }
            }

            PNG_COLOR_TYPE_GRAY_ALPHA => {
                if row_info.bit_depth == 8 {
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 2;
                    }
                } else {
                    // if (row_info->bit_depth == 16)
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        let v = t16(gt16, gamma_shift, row[sp + 1], row[sp]);
                        wr16(row, sp, v);
                        sp += 4;
                    }
                }
            }

            PNG_COLOR_TYPE_GRAY => {
                if row_info.bit_depth == 2 {
                    let mut sp = 0usize;
                    let mut i = 0u32;
                    while i < row_width {
                        let a = (row[sp] & 0xc0) as usize;
                        let b = (row[sp] & 0x30) as usize;
                        let c = (row[sp] & 0x0c) as usize;
                        let d = (row[sp] & 0x03) as usize;

                        row[sp] = (((g8(gt, a | (a >> 2) | (a >> 4) | (a >> 6)) as i32) & 0xc0)
                            | (((g8(gt, (b << 2) | b | (b >> 2) | (b >> 4)) as i32) >> 2) & 0x30)
                            | (((g8(gt, (c << 4) | (c << 2) | c | (c >> 2)) as i32) >> 4) & 0x0c)
                            | ((g8(gt, (d << 6) | (d << 4) | (d << 2) | d) as i32) >> 6))
                            as u8;
                        sp += 1;
                        i = i.wrapping_add(4);
                    }
                }

                if row_info.bit_depth == 4 {
                    let mut sp = 0usize;
                    let mut i = 0u32;
                    while i < row_width {
                        let msb = (row[sp] & 0xf0) as usize;
                        let lsb = (row[sp] & 0x0f) as usize;

                        row[sp] = (((g8(gt, msb | (msb >> 4)) as i32) & 0xf0)
                            | ((g8(gt, (lsb << 4) | lsb) as i32) >> 4))
                            as u8;
                        sp += 1;
                        i = i.wrapping_add(2);
                    }
                } else if row_info.bit_depth == 8 {
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        row[sp] = g8(gt, row[sp] as usize);
                        sp += 1;
                    }
                } else if row_info.bit_depth == 16 {
                    let mut sp = 0usize;
                    for _ in 0..row_width {
                        let v = t16(gt16, gamma_shift, row[sp + 1], row[sp]);
                        wr16(row, sp, v);
                        sp += 2;
                    }
                }
            }

            _ => {}
        }
    }
}

/// Encode the alpha channel to the output gamma (the input channel is always linear.)  Called only with color types
/// that have an alpha channel.  Needs the from_1 tables.
// C: pngrtran.c:png_do_encode_alpha
pub fn do_encode_alpha(row_info: &mut RowInfo, row: &mut [u8], png: &mut Png) {
    let mut row_width = row_info.width;

    if (row_info.color_type & PNG_COLOR_MASK_ALPHA) != 0 {
        if row_info.bit_depth == 8 {
            if let Some(table) = png.gamma_from_1.as_deref() {
                let step: usize = if (row_info.color_type & PNG_COLOR_MASK_COLOR) != 0 {
                    4
                } else {
                    2
                };

                // The alpha channel is the last component:
                let mut r = step - 1;

                while row_width > 0 {
                    row[r] = g8(table, row[r] as usize);
                    row_width -= 1;
                    r += step;
                }

                return;
            }
        } else if row_info.bit_depth == 16 {
            let gamma_shift = png.gamma_shift;

            if let Some(table) = png.gamma_16_from_1.as_deref() {
                let step: usize = if (row_info.color_type & PNG_COLOR_MASK_COLOR) != 0 {
                    8
                } else {
                    4
                };

                // The alpha channel is the last component:
                let mut r = step - 2;

                while row_width > 0 {
                    let v = t16(table, gamma_shift, row[r + 1], row[r]);
                    wr16(row, r, v);
                    row_width -= 1;
                    r += step;
                }

                return;
            }
        }
    }

    // Only get to here if called with a weird row_info; no harm has been done, so just issue a warning.
    png.warning("png_do_encode_alpha: unexpected call");
}

/// Expands a palette row to an RGB or RGBA row depending upon whether you supply trans and num_trans.
// C: pngrtran.c:png_do_expand_palette
pub fn do_expand_palette(
    png: &Png,
    row_info: &mut RowInfo,
    row: &mut [u8],
    palette: &[Color],
    trans_alpha: &[u8],
    num_trans: i32,
) {
    let _ = png; // HOOK(simd): only used by the PNG_ARM_NEON_INTRINSICS_AVAILABLE palette expansion
    let row_width = row_info.width;
    let rw = row_width as usize;
    let pal = |i: u8| -> Color { palette.get(i as usize).copied().unwrap_or_default() };

    if row_info.color_type == PNG_COLOR_TYPE_PALETTE {
        if row_info.bit_depth < 8 {
            match row_info.bit_depth {
                1 => {
                    let mut sp = (row_width.wrapping_sub(1) >> 3) as usize;
                    let mut dp = rw.wrapping_sub(1);
                    let mut shift: i32 = 7 - (row_width.wrapping_add(7) & 0x07) as i32;
                    for _ in 0..row_width {
                        if ((row[sp] >> shift) & 0x01) != 0 {
                            row[dp] = 1;
                        } else {
                            row[dp] = 0;
                        }

                        if shift == 7 {
                            shift = 0;
                            sp = sp.wrapping_sub(1);
                        } else {
                            shift += 1;
                        }

                        dp = dp.wrapping_sub(1);
                    }
                }
                2 => {
                    let mut sp = (row_width.wrapping_sub(1) >> 2) as usize;
                    let mut dp = rw.wrapping_sub(1);
                    let mut shift: i32 =
                        ((3u32.wrapping_sub(row_width.wrapping_add(3) & 0x03)) << 1) as i32;
                    for _ in 0..row_width {
                        let value = (row[sp] >> shift) & 0x03;
                        row[dp] = value;
                        if shift == 6 {
                            shift = 0;
                            sp = sp.wrapping_sub(1);
                        } else {
                            shift += 2;
                        }

                        dp = dp.wrapping_sub(1);
                    }
                }
                4 => {
                    let mut sp = (row_width.wrapping_sub(1) >> 1) as usize;
                    let mut dp = rw.wrapping_sub(1);
                    let mut shift: i32 = ((row_width & 0x01) << 2) as i32;
                    for _ in 0..row_width {
                        let value = (row[sp] >> shift) & 0x0f;
                        row[dp] = value;
                        if shift == 4 {
                            shift = 0;
                            sp = sp.wrapping_sub(1);
                        } else {
                            shift += 4;
                        }

                        dp = dp.wrapping_sub(1);
                    }
                }
                _ => {}
            }
            row_info.bit_depth = 8;
            row_info.pixel_depth = 8;
            row_info.rowbytes = rw;
        }

        if row_info.bit_depth == 8 {
            if num_trans > 0 {
                let mut sp = rw.wrapping_sub(1);
                let mut dp = (rw << 2).wrapping_sub(1);

                // HOOK(simd): PNG_ARM_NEON_INTRINSICS_AVAILABLE with png.riffled_palette set:
                // `i = png_do_expand_palette_rgba8_neon(png_ptr, row_info, row, &sp, &dp)` handles the first i pixels.
                for _ in 0..row_width {
                    let idx = row[sp];
                    if (idx as i32) >= num_trans {
                        wr!(row, dp, 0xffu8);
                    } else {
                        wr!(row, dp, trans_alpha.get(idx as usize).copied().unwrap_or(0));
                    }
                    wr!(row, dp, pal(idx).blue);
                    wr!(row, dp, pal(idx).green);
                    wr!(row, dp, pal(idx).red);
                    sp = sp.wrapping_sub(1);
                }
                row_info.bit_depth = 8;
                row_info.pixel_depth = 32;
                row_info.rowbytes = rw * 4;
                row_info.color_type = 6;
                row_info.channels = 4;
            } else {
                let mut sp = rw.wrapping_sub(1);
                let mut dp = (rw * 3).wrapping_sub(1);

                // HOOK(simd): PNG_ARM_NEON_INTRINSICS_AVAILABLE: `i = png_do_expand_palette_rgb8_neon(...)`.
                for _ in 0..row_width {
                    let idx = row[sp];
                    wr!(row, dp, pal(idx).blue);
                    wr!(row, dp, pal(idx).green);
                    wr!(row, dp, pal(idx).red);
                    sp = sp.wrapping_sub(1);
                }

                row_info.bit_depth = 8;
                row_info.pixel_depth = 24;
                row_info.rowbytes = rw * 3;
                row_info.color_type = 2;
                row_info.channels = 3;
            }
        }
    }
}

/// If the bit depth < 8, it is expanded to 8.  Also, if the already expanded transparency value is supplied, an alpha
/// channel is built.
// C: pngrtran.c:png_do_expand
pub fn do_expand(row_info: &mut RowInfo, row: &mut [u8], trans_color: Option<&Color16>) {
    let row_width = row_info.width;
    let rw = row_width as usize;

    if row_info.color_type == PNG_COLOR_TYPE_GRAY {
        let mut gray: u32 = match trans_color {
            Some(t) => t.gray as u32,
            None => 0,
        };

        if row_info.bit_depth < 8 {
            match row_info.bit_depth {
                1 => {
                    gray = (gray & 0x01) * 0xff;
                    let mut sp = (row_width.wrapping_sub(1) >> 3) as usize;
                    let mut dp = rw.wrapping_sub(1);
                    let mut shift: i32 = 7 - (row_width.wrapping_add(7) & 0x07) as i32;
                    for _ in 0..row_width {
                        if ((row[sp] >> shift) & 0x01) != 0 {
                            row[dp] = 0xff;
                        } else {
                            row[dp] = 0;
                        }

                        if shift == 7 {
                            shift = 0;
                            sp = sp.wrapping_sub(1);
                        } else {
                            shift += 1;
                        }

                        dp = dp.wrapping_sub(1);
                    }
                }
                2 => {
                    gray = (gray & 0x03) * 0x55;
                    let mut sp = (row_width.wrapping_sub(1) >> 2) as usize;
                    let mut dp = rw.wrapping_sub(1);
                    let mut shift: i32 =
                        ((3u32.wrapping_sub(row_width.wrapping_add(3) & 0x03)) << 1) as i32;
                    for _ in 0..row_width {
                        let value = ((row[sp] >> shift) & 0x03) as i32;
                        row[dp] = (value | (value << 2) | (value << 4) | (value << 6)) as u8;
                        if shift == 6 {
                            shift = 0;
                            sp = sp.wrapping_sub(1);
                        } else {
                            shift += 2;
                        }

                        dp = dp.wrapping_sub(1);
                    }
                }
                4 => {
                    gray = (gray & 0x0f) * 0x11;
                    let mut sp = (row_width.wrapping_sub(1) >> 1) as usize;
                    let mut dp = rw.wrapping_sub(1);
                    let mut shift: i32 =
                        ((1u32.wrapping_sub(row_width.wrapping_add(1) & 0x01)) << 2) as i32;
                    for _ in 0..row_width {
                        let value = ((row[sp] >> shift) & 0x0f) as i32;
                        row[dp] = (value | (value << 4)) as u8;
                        if shift == 4 {
                            shift = 0;
                            sp = sp.wrapping_sub(1);
                        } else {
                            shift = 4;
                        }

                        dp = dp.wrapping_sub(1);
                    }
                }
                _ => {}
            }

            row_info.bit_depth = 8;
            row_info.pixel_depth = 8;
            row_info.rowbytes = rw;
        }

        if trans_color.is_some() {
            if row_info.bit_depth == 8 {
                gray &= 0xff;
                let mut sp = rw.wrapping_sub(1);
                let mut dp = (rw << 1).wrapping_sub(1);

                for _ in 0..row_width {
                    if (row[sp] as u32 & 0xff) == gray {
                        wr!(row, dp, 0u8);
                    } else {
                        wr!(row, dp, 0xffu8);
                    }

                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                }
            } else if row_info.bit_depth == 16 {
                let gray_high = (gray >> 8) & 0xff;
                let gray_low = gray & 0xff;
                let mut sp = row_info.rowbytes.wrapping_sub(1);
                let mut dp = (row_info.rowbytes << 1).wrapping_sub(1);
                for _ in 0..row_width {
                    if (row[sp - 1] as u32 & 0xff) == gray_high
                        && (row[sp] as u32 & 0xff) == gray_low
                    {
                        wr!(row, dp, 0u8);
                        wr!(row, dp, 0u8);
                    } else {
                        wr!(row, dp, 0xffu8);
                        wr!(row, dp, 0xffu8);
                    }

                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                    wr!(row, dp, row[sp]);
                    sp = sp.wrapping_sub(1);
                }
            }

            row_info.color_type = PNG_COLOR_TYPE_GRAY_ALPHA;
            row_info.channels = 2;
            row_info.pixel_depth = row_info.bit_depth << 1;
            row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, rw);
        }
    } else if row_info.color_type == PNG_COLOR_TYPE_RGB {
        if let Some(trans_color) = trans_color {
            if row_info.bit_depth == 8 {
                let red = (trans_color.red & 0xff) as u8;
                let green = (trans_color.green & 0xff) as u8;
                let blue = (trans_color.blue & 0xff) as u8;
                let mut sp = row_info.rowbytes.wrapping_sub(1);
                let mut dp = (rw << 2).wrapping_sub(1);
                for _ in 0..row_width {
                    if row[sp - 2] == red && row[sp - 1] == green && row[sp] == blue {
                        wr!(row, dp, 0u8);
                    } else {
                        wr!(row, dp, 0xffu8);
                    }

                    for _ in 0..3 {
                        wr!(row, dp, row[sp]);
                        sp = sp.wrapping_sub(1);
                    }
                }
            } else if row_info.bit_depth == 16 {
                let red_high = ((trans_color.red >> 8) & 0xff) as u8;
                let green_high = ((trans_color.green >> 8) & 0xff) as u8;
                let blue_high = ((trans_color.blue >> 8) & 0xff) as u8;
                let red_low = (trans_color.red & 0xff) as u8;
                let green_low = (trans_color.green & 0xff) as u8;
                let blue_low = (trans_color.blue & 0xff) as u8;
                let mut sp = row_info.rowbytes.wrapping_sub(1);
                let mut dp = (rw << 3).wrapping_sub(1);
                for _ in 0..row_width {
                    if row[sp - 5] == red_high
                        && row[sp - 4] == red_low
                        && row[sp - 3] == green_high
                        && row[sp - 2] == green_low
                        && row[sp - 1] == blue_high
                        && row[sp] == blue_low
                    {
                        wr!(row, dp, 0u8);
                        wr!(row, dp, 0u8);
                    } else {
                        wr!(row, dp, 0xffu8);
                        wr!(row, dp, 0xffu8);
                    }

                    for _ in 0..6 {
                        wr!(row, dp, row[sp]);
                        sp = sp.wrapping_sub(1);
                    }
                }
            }
            row_info.color_type = PNG_COLOR_TYPE_RGB_ALPHA;
            row_info.channels = 4;
            row_info.pixel_depth = row_info.bit_depth << 2;
            row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, rw);
        }
    }
}

/// If the bit depth is 8 and the color type is not a palette type expand the whole row to 16 bits.
// C: pngrtran.c:png_do_expand_16
pub fn do_expand_16(row_info: &mut RowInfo, row: &mut [u8]) {
    if row_info.bit_depth == 8 && row_info.color_type != PNG_COLOR_TYPE_PALETTE {
        // Byte replication in place (copying backwards): input * 257.
        let mut sp = row_info.rowbytes; // source, last byte + 1
        let mut dp = sp + row_info.rowbytes; // destination, end + 1
        while dp > sp {
            sp -= 1;
            let v = row[sp];
            row[dp - 1] = v;
            row[dp - 2] = v;
            dp -= 2;
        }

        row_info.rowbytes *= 2;
        row_info.bit_depth = 16;
        row_info.pixel_depth = row_info.channels.wrapping_mul(16);
    }
}

/// `p = (r >> 3 & 0x1f) << 10 | (g >> 3 & 0x1f) << 5 | (b >> 3 & 0x1f)` with the PNG_QUANTIZE_*_BITS constants.
#[inline]
fn quantize_index_of(r: i32, g: i32, b: i32) -> usize {
    ((((r >> (8 - PNG_QUANTIZE_RED_BITS)) & ((1 << PNG_QUANTIZE_RED_BITS) - 1))
        << (PNG_QUANTIZE_GREEN_BITS + PNG_QUANTIZE_BLUE_BITS))
        | (((g >> (8 - PNG_QUANTIZE_GREEN_BITS)) & ((1 << PNG_QUANTIZE_GREEN_BITS) - 1))
            << PNG_QUANTIZE_BLUE_BITS)
        | ((b >> (8 - PNG_QUANTIZE_BLUE_BITS)) & ((1 << PNG_QUANTIZE_BLUE_BITS) - 1))) as usize
}

// C: pngrtran.c:png_do_quantize
// line-by-line port of the C row transform: sp/dp mirror the C pointer walks (dp advances conditionally).
#[allow(clippy::explicit_counter_loop)]
pub fn do_quantize(
    row_info: &mut RowInfo,
    row: &mut [u8],
    palette_lookup: &[u8],
    quantize_lookup: &[u8],
) {
    let row_width = row_info.width;

    if row_info.bit_depth == 8 {
        if row_info.color_type == PNG_COLOR_TYPE_RGB && !palette_lookup.is_empty() {
            let mut sp = 0usize;
            let mut dp = 0usize;
            for _ in 0..row_width {
                let r = row[sp] as i32;
                sp += 1;
                let g = row[sp] as i32;
                sp += 1;
                let b = row[sp] as i32;
                sp += 1;

                let p = quantize_index_of(r, g, b);

                row[dp] = g8(palette_lookup, p);
                dp += 1;
            }

            row_info.color_type = PNG_COLOR_TYPE_PALETTE;
            row_info.channels = 1;
            row_info.pixel_depth = row_info.bit_depth;
            row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_width as usize);
        } else if row_info.color_type == PNG_COLOR_TYPE_RGB_ALPHA && !palette_lookup.is_empty() {
            let mut sp = 0usize;
            let mut dp = 0usize;
            for _ in 0..row_width {
                let r = row[sp] as i32;
                sp += 1;
                let g = row[sp] as i32;
                sp += 1;
                let b = row[sp] as i32;
                sp += 1;
                sp += 1;

                let p = quantize_index_of(r, g, b);

                row[dp] = g8(palette_lookup, p);
                dp += 1;
            }

            row_info.color_type = PNG_COLOR_TYPE_PALETTE;
            row_info.channels = 1;
            row_info.pixel_depth = row_info.bit_depth;
            row_info.rowbytes = png_rowbytes(row_info.pixel_depth as usize, row_width as usize);
        } else if row_info.color_type == PNG_COLOR_TYPE_PALETTE && !quantize_lookup.is_empty() {
            let mut sp = 0usize;

            for _ in 0..row_width {
                row[sp] = g8(quantize_lookup, row[sp] as usize);
                sp += 1;
            }
        }
    }
}
