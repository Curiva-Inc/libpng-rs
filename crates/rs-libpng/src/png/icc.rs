//! png.c: ICC profile checks, chromaticity <-> XYZ conversion, rgb-to-gray coefficients.
use crate::consts::*;
use crate::error::*;
use crate::png::gamma::{muldiv, reciprocal};
use crate::types::*;

/// `png_fp_add`: safely add two fixed point values setting an error flag and returning 0.5 on overflow.
// C: png.c:png_fp_add
fn fp_add(addend0: i32, addend1: i32, error: &mut i32) -> i32 {
    if addend0 > 0 {
        if 0x7fffffff - addend0 >= addend1 {
            return addend0 + addend1;
        }
    } else if addend0 < 0 {
        if -0x7fffffff - addend0 <= addend1 {
            return addend0 + addend1;
        }
    } else {
        return addend1;
    }
    *error = 1;
    PNG_FP_1 / 2
}

/// `png_fp_sub`: as above but calculate `addend0 - addend1`.
// C: png.c:png_fp_sub
fn fp_sub(addend0: i32, addend1: i32, error: &mut i32) -> i32 {
    if addend1 > 0 {
        if -0x7fffffff + addend1 <= addend0 {
            return addend0 - addend1;
        }
    } else if addend1 < 0 {
        if 0x7fffffff + addend1 >= addend0 {
            return addend0 - addend1;
        }
    } else {
        return addend0;
    }
    *error = 1;
    PNG_FP_1 / 2
}

/// `png_safe_add`: safely add three integers. Returns 0 on success, 1 on overflow (result not set on overflow).
// C: png.c:png_safe_add
fn safe_add(addend0_and_result: &mut i32, addend1: i32, addend2: i32) -> i32 {
    let mut error = 0;
    let inner = fp_add(addend1, addend2, &mut error);
    let result = fp_add(*addend0_and_result, inner, &mut error);
    if error == 0 {
        *addend0_and_result = result;
    }
    error
}

/// `png_muldiv` into an out parameter; the enclosing function returns 1 when it fails.
macro_rules! md {
    ($dest:expr, $a:expr, $times:expr, $div:expr) => {
        match muldiv($a, $times, $div) {
            Some(v) => $dest = v,
            None => return 1,
        }
    };
}

/// Chromaticities (cHRM / mDCV) to XYZ... the other way round: returns 0 on success, 1 means error.
// C: png.c:png_xy_from_XYZ
pub fn xy_from_xyz(xy: &mut Xy, xyz: &Xyz) -> i32 {
    // 'd' in each of the blocks below is just X+Y+Z for each component, x, y and z are X,Y,Z/(X+Y+Z).
    let mut d: i32 = xyz.red_x;
    if safe_add(&mut d, xyz.red_y, xyz.red_z) != 0 {
        return 1;
    }
    let dred = d;
    md!(xy.redx, xyz.red_x, PNG_FP_1, dred);
    md!(xy.redy, xyz.red_y, PNG_FP_1, dred);

    d = xyz.green_x;
    if safe_add(&mut d, xyz.green_y, xyz.green_z) != 0 {
        return 1;
    }
    let dgreen = d;
    md!(xy.greenx, xyz.green_x, PNG_FP_1, dgreen);
    md!(xy.greeny, xyz.green_y, PNG_FP_1, dgreen);

    d = xyz.blue_x;
    if safe_add(&mut d, xyz.blue_y, xyz.blue_z) != 0 {
        return 1;
    }
    let dblue = d;
    md!(xy.bluex, xyz.blue_x, PNG_FP_1, dblue);
    md!(xy.bluey, xyz.blue_y, PNG_FP_1, dblue);

    // The reference white is simply the sum of the end-point (X,Y,Z) vectors so the following calculates (X+Y+Z)
    // of the reference white (media white, encoding white) itself:
    d = dblue;
    if safe_add(&mut d, dred, dgreen) != 0 {
        return 1;
    }
    let dwhite = d;

    // Find the white X,Y values from the sum of the red, green and blue X,Y values.
    d = xyz.red_x;
    if safe_add(&mut d, xyz.green_x, xyz.blue_x) != 0 {
        return 1;
    }
    let white_x = d;

    d = xyz.red_y;
    if safe_add(&mut d, xyz.green_y, xyz.blue_y) != 0 {
        return 1;
    }
    let white_y = d;

    md!(xy.whitex, white_x, PNG_FP_1, dwhite);
    md!(xy.whitey, white_y, PNG_FP_1, dwhite);

    0
}

/// Chromaticities to CIEXYZ: returns 0 on success, 1 means error.
// C: png.c:png_XYZ_from_xy
pub fn xyz_from_xy(xyz: &mut Xyz, xy: &Xy) -> i32 {
    // Check xy and, implicitly, z. The limits accommodate ACES AP1 (redz -600) and ProPhotoRGB but not AP0.
    let fp_limit: i32 = PNG_FP_1 + (PNG_FP_1 / 10);
    if xy.redx < 0 || xy.redx > fp_limit {
        return 1;
    }
    if xy.redy < 0 || xy.redy > fp_limit - xy.redx {
        return 1;
    }
    if xy.greenx < 0 || xy.greenx > fp_limit {
        return 1;
    }
    if xy.greeny < 0 || xy.greeny > fp_limit - xy.greenx {
        return 1;
    }
    if xy.bluex < 0 || xy.bluex > fp_limit {
        return 1;
    }
    if xy.bluey < 0 || xy.bluey > fp_limit - xy.bluex {
        return 1;
    }
    if xy.whitex < 0 || xy.whitex > fp_limit {
        return 1;
    }
    if xy.whitey < 5 || xy.whitey > fp_limit - xy.whitex {
        return 1;
    }

    let red_inverse: i32;
    let green_inverse: i32;
    let blue_scale: i32;
    {
        let mut error = 0;
        let left: i32;
        let right: i32;
        let denominator: i32;
        let mut l: i32;
        let mut r: i32;

        // By the argument in the C source overflow should be impossible here, however the code simply returns a
        // failure code. The xy subtracts in the arguments to png_muldiv are *not* checked for overflow because the
        // checks at the start guarantee they are in the range 0..110000.
        md!(l, xy.greenx - xy.bluex, xy.redy - xy.bluey, 8);
        md!(r, xy.greeny - xy.bluey, xy.redx - xy.bluex, 8);
        left = l;
        right = r;
        denominator = fp_sub(left, right, &mut error);
        if error != 0 {
            return 1;
        }

        // Now find the red numerator.
        md!(l, xy.greenx - xy.bluex, xy.whitey - xy.bluey, 8);
        md!(r, xy.greeny - xy.bluey, xy.whitex - xy.bluex, 8);

        // Overflow is possible here and it indicates an extreme set of PNG cHRM chunk values. This calculation
        // actually returns the reciprocal of the scale value because this allows us to delay the multiplication of
        // white-y into the denominator, which tends to produce a small number.
        let sub = fp_sub(l, r, &mut error);
        let ri: i32;
        md!(ri, xy.whitey, denominator, sub);
        if error != 0 || ri <= xy.whitey
        /* r+g+b scales = white scale */
        {
            return 1;
        }
        red_inverse = ri;

        // Similarly for green_inverse:
        md!(l, xy.redy - xy.bluey, xy.whitex - xy.bluex, 8);
        md!(r, xy.redx - xy.bluex, xy.whitey - xy.bluey, 8);
        let sub = fp_sub(l, r, &mut error);
        let gi: i32;
        md!(gi, xy.whitey, denominator, sub);
        if error != 0 || gi <= xy.whitey {
            return 1;
        }
        green_inverse = gi;

        // And the blue scale, the checks above guarantee this can't overflow but it can still produce 0 for
        // extreme cHRM values.
        let t = fp_sub(reciprocal(xy.whitey), reciprocal(red_inverse), &mut error);
        blue_scale = fp_sub(t, reciprocal(green_inverse), &mut error);
        if error != 0 || blue_scale <= 0 {
            return 1;
        }
    }

    // And fill in the png_XYZ. Again the subtracts are safe because of the checks on the xy values at the start
    // (the subtracts just calculate the corresponding z values.)
    md!(xyz.red_x, xy.redx, PNG_FP_1, red_inverse);
    md!(xyz.red_y, xy.redy, PNG_FP_1, red_inverse);
    md!(
        xyz.red_z,
        PNG_FP_1 - xy.redx - xy.redy,
        PNG_FP_1,
        red_inverse
    );

    md!(xyz.green_x, xy.greenx, PNG_FP_1, green_inverse);
    md!(xyz.green_y, xy.greeny, PNG_FP_1, green_inverse);
    md!(
        xyz.green_z,
        PNG_FP_1 - xy.greenx - xy.greeny,
        PNG_FP_1,
        green_inverse
    );

    md!(xyz.blue_x, xy.bluex, blue_scale, PNG_FP_1);
    md!(xyz.blue_y, xy.bluey, blue_scale, PNG_FP_1);
    md!(
        xyz.blue_z,
        PNG_FP_1 - xy.bluex - xy.bluey,
        blue_scale,
        PNG_FP_1
    );

    0 // success
}

// ---------------------------------------------------------------------------------------------------------------
// ICC profile checks (PNG_READ_iCCP_SUPPORTED)
// ---------------------------------------------------------------------------------------------------------------

/// `png_icc_tag_char`
// C: png.c:png_icc_tag_char
fn icc_tag_char(byte: u32) -> u8 {
    let byte = byte & 0xff;
    if (32..=126).contains(&byte) {
        byte as u8
    } else {
        b'?'
    }
}

/// `png_icc_tag_name`: `'XXXX'` (6 bytes)
// C: png.c:png_icc_tag_name
fn icc_tag_name(tag: u32) -> [u8; 6] {
    [
        b'\'',
        icc_tag_char(tag >> 24),
        icc_tag_char(tag >> 16),
        icc_tag_char(tag >> 8),
        icc_tag_char(tag),
        b'\'',
    ]
}

// C: png.c:is_ICC_signature_char
fn is_icc_signature_char(it: u64) -> bool {
    it == 32 || (48..=57).contains(&it) || (65..=90).contains(&it) || (97..=122).contains(&it)
}

// C: png.c:is_ICC_signature
fn is_icc_signature(it: u64) -> bool {
    is_icc_signature_char(it >> 24) /* checks all the top bits */
        && is_icc_signature_char((it >> 16) & 0xff)
        && is_icc_signature_char((it >> 8) & 0xff)
        && is_icc_signature_char(it & 0xff)
}

/// Encoded value of D50 as an ICC XYZNumber.
// C: png.c:D50_nCIEXYZ
const D50_NCIEXYZ: [u8; 12] = [
    0x00, 0x00, 0xf6, 0xd6, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0xd3, 0x2d,
];

/// `png_get_uint_32` at `off` (missing bytes read as 0: the C callers guarantee the bytes exist).
fn u32_at(p: &[u8], off: usize) -> u32 {
    let b = |i: usize| p.get(off + i).copied().unwrap_or(0) as u32;
    (b(0) << 24) | (b(1) << 16) | (b(2) << 8) | b(3)
}

impl Png {
    /// `png_icc_profile_error`: always raises a chunk benign error/warning and then returns `Ok(false)`.
    // C: png.c:png_icc_profile_error
    fn icc_profile_error(&mut self, name: &[u8], value: u64, reason: &[u8]) -> Result<bool> {
        let mut message: Vec<u8> = Vec::new(); // char message[196]
        let mut pos = safecat(&mut message, 196, 0, b"profile '"); // 9 chars
        pos = safecat(&mut message, pos + 79, pos, name); // Truncate to 79 chars
        pos = safecat(&mut message, 196, pos, b"': "); // +2 = 90
        if is_icc_signature(value) {
            // So 'value' is at most 4 bytes and the following cast is safe
            message.truncate(pos);
            message.extend_from_slice(&icc_tag_name(value as u32));
            pos += 6; // total +8; less than the else clause
            message.push(b':');
            message.push(b' ');
            pos += 2;
        } else {
            let number = format_number(PNG_NUMBER_FORMAT_X, value);
            pos = safecat(&mut message, 196, pos, &number);
            pos = safecat(&mut message, 196, pos, b"h: "); // +2 = 116
        }
        // The 'reason' is an arbitrary message, allow +79 maximum 195
        let _ = safecat(&mut message, 196, pos, reason);

        self.chunk_benign_error(message)?;
        Ok(false)
    }

    /// `icc_check_length` (static)
    // C: png.c:icc_check_length
    fn icc_check_length_min(&mut self, name: &[u8], profile_length: u32) -> Result<bool> {
        if profile_length < 132 {
            return self.icc_profile_error(name, profile_length as u64, b"too short");
        }
        Ok(true)
    }

    /// `Ok(false)` is the C 0 return (after a benign error/warning); `Ok(true)` the C 1.
    // C: png.c:png_icc_check_length
    pub fn icc_check_length(&mut self, name: &[u8], profile_length: u32) -> Result<bool> {
        if !self.icc_check_length_min(name, profile_length)? {
            return Ok(false);
        }

        // This needs to be here because the 'normal' check is in png_decompress_chunk, yet this happens after the
        // attempt to png_malloc_base the required data. We only need this on read; on write the caller supplies the
        // profile buffer so libpng doesn't allocate it.
        if profile_length as usize > self.user_chunk_malloc_max {
            // png_chunk_max(png_ptr)
            return self.icc_profile_error(name, profile_length as u64, b"profile too long");
        }
        Ok(true)
    }

    /// `profile` holds at least the first 132 bytes.
    // C: png.c:png_icc_check_header
    pub fn icc_check_header(
        &mut self,
        name: &[u8],
        profile_length: u32,
        profile: &[u8],
        color_type: i32,
    ) -> Result<bool> {
        // Length check; this cannot be ignored in this code because profile_length is used later to check the tag
        // table, so even if the profile seems over long profile_length from the caller must be correct.
        let mut temp = u32_at(profile, 0);
        if temp != profile_length {
            return self.icc_profile_error(name, temp as u64, b"length does not match profile");
        }

        temp = profile.get(8).copied().unwrap_or(0) as u32;
        if temp > 3 && (profile_length & 3) != 0 {
            return self.icc_profile_error(name, profile_length as u64, b"invalid length");
        }

        temp = u32_at(profile, 128); // tag count: 12 bytes/tag
        if temp > 357913930 /* (2^32-4-132)/12: maximum possible tag count */
            || profile_length < 132u32.wrapping_add(12u32.wrapping_mul(temp))
        /* truncated tag table */
        {
            return self.icc_profile_error(name, temp as u64, b"tag count too large");
        }

        // The 'intent' must be valid or we can't store it, ICC limits the intent to 16 bits.
        temp = u32_at(profile, 64);
        if temp >= 0xffff {
            // The ICC limit
            return self.icc_profile_error(name, temp as u64, b"invalid rendering intent");
        }

        // This is just a warning because the profile may be valid in future versions.
        if temp >= PNG_sRGB_INTENT_LAST as u32 {
            self.icc_profile_error(name, temp as u64, b"intent outside defined range")?;
        }

        // At this point the tag table can't be checked because it hasn't necessarily been loaded; however, various
        // header fields can be checked.
        temp = u32_at(profile, 36); // signature 'ascp'
        if temp != 0x61637370 {
            return self.icc_profile_error(name, temp as u64, b"invalid signature");
        }

        // Currently the PCS illuminant/adopted white point (the computational white point) are required to be D50,
        // however the profile contains a record of the illuminant so perhaps ICC expects to be able to change this
        // in the future. Consequently the following is just a warning.
        if profile.get(68..80) != Some(&D50_NCIEXYZ[..]) {
            self.icc_profile_error(
                name,
                0, /* no tag value */
                b"PCS illuminant is not D50",
            )?;
        }

        // The PNG spec requires an RGB colour space for colour images and a greyscale one for greyscale images.
        temp = u32_at(profile, 16); // data colour space field
        match temp {
            0x52474220 => {
                // 'RGB '
                if (color_type & PNG_COLOR_MASK_COLOR as i32) == 0 {
                    return self.icc_profile_error(
                        name,
                        temp as u64,
                        b"RGB color space not permitted on grayscale PNG",
                    );
                }
            }
            0x47524159 => {
                // 'GRAY'
                if (color_type & PNG_COLOR_MASK_COLOR as i32) != 0 {
                    return self.icc_profile_error(
                        name,
                        temp as u64,
                        b"Gray color space not permitted on RGB PNG",
                    );
                }
            }
            _ => {
                return self.icc_profile_error(
                    name,
                    temp as u64,
                    b"invalid ICC profile color space",
                );
            }
        }

        // It is up to the application to check that the profile class matches the application requirements.
        temp = u32_at(profile, 12); // profile/device class
        match temp {
            // 'scnr', 'mntr', 'prtr', 'spac': all supported
            0x73636e72 | 0x6d6e7472 | 0x70727472 | 0x73706163 => {}
            0x61627374 => {
                // 'abst': may not be embedded in an image
                return self.icc_profile_error(
                    name,
                    temp as u64,
                    b"invalid embedded Abstract ICC profile",
                );
            }
            0x6c696e6b => {
                // 'link': DeviceLink profiles cannot be interpreted in a non-device specific fashion
                return self.icc_profile_error(
                    name,
                    temp as u64,
                    b"unexpected DeviceLink ICC profile class",
                );
            }
            0x6e6d636c => {
                // 'nmcl': a NamedColor profile is also device specific
                self.icc_profile_error(
                    name,
                    temp as u64,
                    b"unexpected NamedColor ICC profile class",
                )?;
            }
            _ => {
                // To allow for future enhancements to the profile accept unrecognized profile classes with a
                // warning, these then hit the test below on the tag content.
                self.icc_profile_error(name, temp as u64, b"unrecognized ICC profile class")?;
            }
        }

        // For any profile other than a device link one the PCS must be encoded either in XYZ or Lab.
        temp = u32_at(profile, 20);
        match temp {
            0x58595a20 | 0x4c616220 => {} // 'XYZ ' / 'Lab '
            _ => {
                return self.icc_profile_error(name, temp as u64, b"unexpected ICC PCS encoding");
            }
        }

        Ok(true)
    }

    /// `profile` holds the header plus the whole tag table.
    // C: png.c:png_icc_check_tag_table
    pub fn icc_check_tag_table(
        &mut self,
        name: &[u8],
        profile_length: u32,
        profile: &[u8],
    ) -> Result<bool> {
        let tag_count = u32_at(profile, 128);
        let mut tag: usize = 132; // The first tag

        // First scan all the tags in the table and add bits to the icc_info value (temporarily in 'tags').
        let mut itag: u32 = 0;
        while itag < tag_count {
            let tag_id = u32_at(profile, tag);
            let tag_start = u32_at(profile, tag + 4); // must be aligned
            let tag_length = u32_at(profile, tag + 8); // not padded

            // This is a hard error; potentially it can cause read outside the profile.
            if tag_start > profile_length || tag_length > profile_length - tag_start {
                return self.icc_profile_error(
                    name,
                    tag_id as u64,
                    b"ICC profile tag outside profile",
                );
            }

            if (tag_start & 3) != 0 {
                // CNHP730S.icc shipped with Microsoft Windows 64 violates this; it is only a warning here because
                // libpng does not care about the alignment.
                self.icc_profile_error(
                    name,
                    tag_id as u64,
                    b"ICC profile tag start not a multiple of 4",
                )?;
            }
            itag += 1;
            tag += 12;
        }

        Ok(true) // success, maybe with warnings
    }

    /// `have_chromaticities` (static): the PNGv3 precedence rules to determine whether `png_struct::chromaticities`
    /// must be processed (only required for RGB to gray).
    // C: png.c:have_chromaticities
    fn have_chromaticities(&self) -> bool {
        // mDCV: this is the mastering colour space and it is independent of the encoding
        if self.file_has_chunk(PNG_INDEX_MDCV) {
            return true;
        }
        // sRGB: the defaults match sRGB
        if self.file_has_chunk(PNG_INDEX_SRGB) {
            return false;
        }
        // cHRM: calculate the coefficients
        if self.file_has_chunk(PNG_INDEX_CHRM) {
            return true;
        }
        false // sRGB defaults
    }

    /// Set the rgb_to_gray coefficients from the colorspace if available. Note that '_set' means that png_rgb_to_gray
    /// was called **and** it successfully set up the coefficients.
    // C: png.c:png_set_rgb_coefficients
    pub fn set_rgb_coefficients(&mut self) -> Result<()> {
        if self.rgb_to_gray_coefficients_set == 0 {
            let mut xyz = Xyz::default();

            if self.have_chromaticities() && xyz_from_xy(&mut xyz, &self.chromaticities) == 0 {
                // png_set_rgb_to_gray has not set the coefficients, get them from the Y * values of the colorspace
                // colorants.
                let mut r: i32 = xyz.red_y;
                let mut g: i32 = xyz.green_y;
                let mut b: i32 = xyz.blue_y;
                let total: i32 = r.wrapping_add(g).wrapping_add(b);

                // `png_muldiv(&x, x, 32768, total)` assigning on success
                macro_rules! scaled {
                    ($x:ident) => {
                        match muldiv($x, 32768, total) {
                            Some(v) => {
                                $x = v;
                                true
                            }
                            None => false,
                        }
                    };
                }

                if total > 0
                    && r >= 0
                    && scaled!(r)
                    && r >= 0
                    && r <= 32768
                    && g >= 0
                    && scaled!(g)
                    && g >= 0
                    && g <= 32768
                    && b >= 0
                    && scaled!(b)
                    && b >= 0
                    && b <= 32768
                    && r + g + b <= 32769
                {
                    // We allow 0 coefficients here. r+g+b may be 32769 if two or all of the coefficients were rounded
                    // up. Handle this by reducing the *largest* coefficient by 1; this matches the approach used
                    // for the default coefficients in pngrtran.c
                    let mut add: i32 = 0;

                    if r + g + b > 32768 {
                        add = -1;
                    } else if r + g + b < 32768 {
                        add = 1;
                    }

                    if add != 0 {
                        if g >= r && g >= b {
                            g += add;
                        } else if r >= g && r >= b {
                            r += add;
                        } else {
                            b += add;
                        }
                    }

                    // Check for an internal error.
                    if r + g + b != 32768 {
                        return Err(self.error("internal error handling cHRM coefficients"));
                    } else {
                        self.rgb_to_gray_red_coeff = r as u16;
                        self.rgb_to_gray_green_coeff = g as u16;
                    }
                }
            } else {
                // Use the historical REC 709 (etc) values:
                self.rgb_to_gray_red_coeff = 6968;
                self.rgb_to_gray_green_coeff = 23434;
                // self.rgb_to_gray_blue_coeff = 2366;
            }
        }
        Ok(())
    }
}
