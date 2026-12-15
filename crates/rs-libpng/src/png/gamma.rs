//! png.c: fixed-point maths and gamma correction / tables.
//!
//! The default configuration has `PNG_FLOATING_ARITHMETIC_SUPPORTED`: `muldiv`, `reciprocal`, `reciprocal2` and the
//! gamma correction functions then use `f64`. With the cargo feature `fixed-arithmetic` the integer branches of the C
//! (selected there by leaving `PNG_FLOATING_ARITHMETIC_SUPPORTED` undefined) are used instead. Both implementations
//! are always compiled and reachable as `*_float` / `*_fixed`, so tests can exercise either one.
use crate::consts::*;
use crate::types::*;

/// True when the integer (non-floating-point) branches of png.c are selected.
pub const FIXED_ARITHMETIC: bool = cfg!(feature = "fixed-arithmetic");

// ---------------------------------------------------------------------------------------------------------------
// muldiv, reciprocal
// ---------------------------------------------------------------------------------------------------------------

/// `png_muldiv` with `PNG_FLOATING_ARITHMETIC_SUPPORTED`.
// C: png.c:png_muldiv
pub fn muldiv_float(a: i32, times: i32, divisor: i32) -> Option<i32> {
    // Return a * times / divisor, rounded.
    if divisor != 0 {
        if a == 0 || times == 0 {
            return Some(0);
        }
        let mut r = a as f64;
        r *= times as f64;
        r /= divisor as f64;
        r = (r + 0.5).floor();

        // A png_fixed_point is a 32-bit integer.
        if r <= 2147483647.0 && r >= -2147483648.0 {
            return Some(r as i32);
        }
    }
    None
}

/// `png_muldiv` without floating point arithmetic: exact 64-bit product in two 32-bit halves.
// C: png.c:png_muldiv
pub fn muldiv_fixed(a: i32, times: i32, divisor: i32) -> Option<i32> {
    if divisor != 0 {
        if a == 0 || times == 0 {
            return Some(0);
        }
        let mut negative = false;
        let aa: u32;
        let tt: u32;
        let dd: u32;

        if a < 0 {
            negative = true;
            aa = a.wrapping_neg() as u32;
        } else {
            aa = a as u32;
        }
        if times < 0 {
            negative = !negative;
            tt = times.wrapping_neg() as u32;
        } else {
            tt = times as u32;
        }
        if divisor < 0 {
            negative = !negative;
            dd = divisor.wrapping_neg() as u32;
        } else {
            dd = divisor as u32;
        }

        // Following can't overflow because the arguments only have 31 bits each, however the result may be 32 bits.
        let mut s16: u32 = (aa >> 16)
            .wrapping_mul(tt & 0xffff)
            .wrapping_add((aa & 0xffff).wrapping_mul(tt >> 16));
        // Can't overflow because the a*times bit is only 30 bits at most.
        let mut s32: u32 = (aa >> 16).wrapping_mul(tt >> 16).wrapping_add(s16 >> 16);
        let mut s00: u32 = (aa & 0xffff).wrapping_mul(tt & 0xffff);

        s16 = (s16 & 0xffff) << 16;
        s00 = s00.wrapping_add(s16);

        if s00 < s16 {
            s32 = s32.wrapping_add(1); // carry
        }

        if s32 < dd {
            // else overflow
            // s32.s00 is now the 64-bit product, do a standard division, we know that s32 < D, so the maximum
            // required shift is 31.
            let mut bitshift: i32 = 32;
            let mut result: i32 = 0; // NOTE: signed

            loop {
                bitshift -= 1;
                if bitshift < 0 {
                    break;
                }
                let d32: u32;
                let d00: u32;
                if bitshift > 0 {
                    d32 = dd >> (32 - bitshift);
                    d00 = dd << bitshift;
                } else {
                    d32 = 0;
                    d00 = dd;
                }

                if s32 > d32 {
                    if s00 < d00 {
                        s32 = s32.wrapping_sub(1); // carry
                    }
                    s32 = s32.wrapping_sub(d32);
                    s00 = s00.wrapping_sub(d00);
                    result = result.wrapping_add(1i32.wrapping_shl(bitshift as u32));
                } else if s32 == d32 && s00 >= d00 {
                    s32 = 0;
                    s00 = s00.wrapping_sub(d00);
                    result = result.wrapping_add(1i32.wrapping_shl(bitshift as u32));
                }
            }

            // Handle the rounding.
            if s00 >= (dd >> 1) {
                result = result.wrapping_add(1);
            }

            if negative {
                result = result.wrapping_neg();
            }

            // Check for overflow.
            if (negative && result <= 0) || (!negative && result >= 0) {
                return Some(result);
            }
        }
    }
    None
}

/// `png_muldiv`: `Some(a * times / divisor rounded to nearest)`, `None` on a zero divisor or overflow.
// C: png.c:png_muldiv
pub fn muldiv(a: i32, times: i32, divisor: i32) -> Option<i32> {
    if FIXED_ARITHMETIC {
        muldiv_fixed(a, times, divisor)
    } else {
        muldiv_float(a, times, divisor)
    }
}

/// `png_reciprocal` with floating point arithmetic: 0 on div-by-zero or overflow.
// C: png.c:png_reciprocal
pub fn reciprocal_float(a: i32) -> i32 {
    let r = (1E10 / a as f64 + 0.5).floor();
    if r <= 2147483647.0 && r >= -2147483648.0 {
        return r as i32;
    }
    0 // error/overflow
}

/// `png_reciprocal` without floating point arithmetic.
// C: png.c:png_reciprocal
pub fn reciprocal_fixed(a: i32) -> i32 {
    if let Some(res) = muldiv_fixed(100000, 100000, a) {
        return res;
    }
    0 // error/overflow
}

/// `png_reciprocal`: `1/a` in fixed point, 0 on div-by-zero or overflow.
// C: png.c:png_reciprocal
pub fn reciprocal(a: i32) -> i32 {
    if FIXED_ARITHMETIC {
        reciprocal_fixed(a)
    } else {
        reciprocal_float(a)
    }
}

/// This is the shared test on whether a gamma value is 'significant' - whether it is worth doing gamma correction.
// C: png.c:png_gamma_significant
pub fn gamma_significant(gamma_val: i32) -> bool {
    gamma_val < PNG_FP_1 - PNG_GAMMA_THRESHOLD_FIXED
        || gamma_val > PNG_FP_1 + PNG_GAMMA_THRESHOLD_FIXED
}

/// `png_product2` (only compiled without floating point arithmetic in C): `a * b` preserving accuracy.
// C: png.c:png_product2
pub fn product2(a: i32, b: i32) -> i32 {
    if let Some(res) = muldiv(a, b, 100000) {
        return res;
    }
    0 // overflow
}

/// `png_reciprocal2` with floating point arithmetic: `1/a * 1/b`.
// C: png.c:png_reciprocal2
pub fn reciprocal2_float(a: i32, b: i32) -> i32 {
    if a != 0 && b != 0 {
        let mut r = 1E15 / a as f64;
        r /= b as f64;
        r = (r + 0.5).floor();

        if r <= 2147483647.0 && r >= -2147483648.0 {
            return r as i32;
        }
    }
    0 // overflow
}

/// `png_reciprocal2` without floating point arithmetic.
// C: png.c:png_reciprocal2
pub fn reciprocal2_fixed(a: i32, b: i32) -> i32 {
    // This may overflow because the range of png_fixed_point isn't symmetric, but this API is only used for the
    // product of file and screen gamma so it doesn't matter that the smallest number it can produce is 1/21474,
    // not 1/100000
    let res = match muldiv_fixed(a, b, 100000) {
        Some(r) => r,
        None => 0,
    };
    if res != 0 {
        return reciprocal_fixed(res);
    }
    0 // overflow
}

/// `png_reciprocal2`: the required result is `1/a * 1/b`; this preserves accuracy.
// C: png.c:png_reciprocal2
pub fn reciprocal2(a: i32, b: i32) -> i32 {
    if FIXED_ARITHMETIC {
        reciprocal2_fixed(a, b)
    } else {
        reciprocal2_float(a, b)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fixed point log / exp (the C only compiles these without PNG_FLOATING_ARITHMETIC_SUPPORTED)
// ---------------------------------------------------------------------------------------------------------------

/// 8-bit log table: `-log(value/255)/log(2)` for 'value' in 128..255 as 32-bit fractions.
// C: png.c:png_8bit_l2
static PNG_8BIT_L2: [u32; 128] = [
    4270715492, 4222494797, 4174646467, 4127164793, 4080044201, 4033279239, 3986864580, 3940795015,
    3895065449, 3849670902, 3804606499, 3759867474, 3715449162, 3671346997, 3627556511, 3584073329,
    3540893168, 3498011834, 3455425220, 3413129301, 3371120137, 3329393864, 3287946700, 3246774933,
    3205874930, 3165243125, 3124876025, 3084770202, 3044922296, 3005329011, 2965987113, 2926893432,
    2888044853, 2849438323, 2811070844, 2772939474, 2735041326, 2697373562, 2659933400, 2622718104,
    2585724991, 2548951424, 2512394810, 2476052606, 2439922311, 2404001468, 2368287663, 2332778523,
    2297471715, 2262364947, 2227455964, 2192742551, 2158222529, 2123893754, 2089754119, 2055801552,
    2022034013, 1988449497, 1955046031, 1921821672, 1888774511, 1855902668, 1823204291, 1790677560,
    1758320682, 1726131893, 1694109454, 1662251657, 1630556815, 1599023271, 1567649391, 1536433567,
    1505374214, 1474469770, 1443718700, 1413119487, 1382670639, 1352370686, 1322218179, 1292211689,
    1262349810, 1232631153, 1203054352, 1173618059, 1144320946, 1115161701, 1086139034, 1057251672,
    1028498358, 999877854, 971388940, 943030410, 914801076, 886699767, 858725327, 830876614,
    803152505, 775551890, 748073672, 720716771, 693480120, 666362667, 639363374, 612481215,
    585715177, 559064263, 532527486, 506103872, 479792461, 453592303, 427502463, 401522014,
    375650043, 349885648, 324227938, 298676034, 273229066, 247886176, 222646516, 197509248,
    172473545, 147538590, 122703574, 97967701, 73330182, 48790236, 24347096, 0,
];

/// `png_log8bit`: -1 for the overflow (log 0) case, else 0 (255 input) .. 7.994 (1 input) scaled by 65536.
// C: png.c:png_log8bit
pub fn log8bit(x: u32) -> i32 {
    let mut lg2: u32 = 0;
    let mut x = x & 0xff;
    if x == 0 {
        return -1;
    }
    if (x & 0xf0) == 0 {
        lg2 = 4;
        x <<= 4;
    }
    if (x & 0xc0) == 0 {
        lg2 += 2;
        x <<= 2;
    }
    if (x & 0x80) == 0 {
        lg2 += 1;
        x <<= 1;
    }
    // result is at most 19 bits, so this cast is safe:
    ((lg2 << 16).wrapping_add(PNG_8BIT_L2[(x - 128) as usize].wrapping_add(32768) >> 16)) as i32
}

/// `png_log16bit`
// C: png.c:png_log16bit
pub fn log16bit(x: u32) -> i32 {
    let mut lg2: u32 = 0;
    let mut x = x & 0xffff;
    // As above, but now the input has 16 bits.
    if x == 0 {
        return -1;
    }
    if (x & 0xff00) == 0 {
        lg2 = 8;
        x <<= 8;
    }
    if (x & 0xf000) == 0 {
        lg2 += 4;
        x <<= 4;
    }
    if (x & 0xc000) == 0 {
        lg2 += 2;
        x <<= 2;
    }
    if (x & 0x8000) == 0 {
        lg2 += 1;
        x <<= 1;
    }

    // Calculate the base logarithm from the top 8 bits as a 28-bit fractional value.
    lg2 <<= 28;
    lg2 = lg2.wrapping_add(PNG_8BIT_L2[((x >> 8) - 128) as usize].wrapping_add(8) >> 4);

    // Now we need to interpolate the factor, this requires a division by the top 8 bits. Do this with maximum
    // precision.
    x = ((x << 16).wrapping_add(x >> 9)) / (x >> 8);

    // Since we divided by the top 8 bits of 'x' there will be a '1' at 1<<24, the value at 1<<16 (ignoring this)
    // will be 0 or 1; this gives us exactly 16 bits to interpolate to get the low bits of the result. Round the
    // answer. Note that the end point values are scaled by 64 to retain overall precision and that 'lg2' is current
    // scaled by an extra 12 bits, so adjust the overall scaling by 6-12. Round at every step.
    x = x.wrapping_sub(1u32 << 24);

    if x <= 65536u32 {
        // <= '257'
        lg2 = lg2.wrapping_add(
            ((23591u32.wrapping_mul(65536u32 - x)).wrapping_add(1u32 << (16 + 6 - 12 - 1)))
                >> (16 + 6 - 12),
        );
    } else {
        lg2 = lg2.wrapping_sub(
            ((23499u32.wrapping_mul(x - 65536u32)).wrapping_add(1u32 << (16 + 6 - 12 - 1)))
                >> (16 + 6 - 12),
        );
    }

    // Safe, because the result can't have more than 20 bits:
    (lg2.wrapping_add(2048) >> 12) as i32
}

/// 32-bit exponent table; the first entry is deliberately set to the maximum 32-bit value.
// C: png.c:png_32bit_exp
static PNG_32BIT_EXP: [u32; 16] = [
    4294967295, 4112874773, 3938502376, 3771522796, 3611622603, 3458501653, 3311872529, 3171459999,
    3037000500, 2908241642, 2784941738, 2666869345, 2553802834, 2445529972, 2341847524, 2242560872,
];

/// `png_exp`: invert the logs above, taking a 20-bit fixed point logarithmic value to a 32-bit number.
// C: png.c:png_exp
pub fn exp(x: i32) -> u32 {
    if x > 0 && x <= 0xfffff {
        // Else overflow or zero (underflow)
        // Obtain a 4-bit approximation
        let xu = x as u32;
        let mut e: u32 = PNG_32BIT_EXP[((xu >> 12) & 0x0f) as usize];

        // Incorporate the low 12 bits - these decrease the returned value by multiplying by a number less than 1 if
        // the bit is set. The multiplier is determined by the table in the C source and the shift.
        if xu & 0x800 != 0 {
            e = e.wrapping_sub(((e >> 16).wrapping_mul(44938) + 16) >> 5);
        }
        if xu & 0x400 != 0 {
            e = e.wrapping_sub(((e >> 16).wrapping_mul(45181) + 32) >> 6);
        }
        if xu & 0x200 != 0 {
            e = e.wrapping_sub(((e >> 16).wrapping_mul(45303) + 64) >> 7);
        }
        if xu & 0x100 != 0 {
            e = e.wrapping_sub(((e >> 16).wrapping_mul(45365) + 128) >> 8);
        }
        if xu & 0x080 != 0 {
            e = e.wrapping_sub(((e >> 16).wrapping_mul(45395) + 256) >> 9);
        }
        if xu & 0x040 != 0 {
            e = e.wrapping_sub(((e >> 16).wrapping_mul(45410) + 512) >> 10);
        }

        // And handle the low 6 bits in a single block.
        e = e.wrapping_sub(((e >> 16).wrapping_mul(355).wrapping_mul(xu & 0x3f) + 256) >> 9);

        // Handle the upper bits of x.
        e >>= xu >> 16;
        return e;
    }

    // Check for overflow
    if x <= 0 {
        return PNG_32BIT_EXP[0];
    }

    // Else underflow
    0
}

/// `png_exp8bit`
// C: png.c:png_exp8bit
pub fn exp8bit(lg2: i32) -> u8 {
    // Get a 32-bit value:
    let mut x = exp(lg2);

    // Convert the 32-bit value to 0..255 by multiplying by 256-1. Note that the second, rounding, step can't overflow
    // because of the first, subtraction, step.
    x -= x >> 8;
    (((x.wrapping_add(0x7fffff)) >> 24) & 0xff) as u8
}

/// `png_exp16bit`
// C: png.c:png_exp16bit
pub fn exp16bit(lg2: i32) -> u16 {
    // Get a 32-bit value:
    let mut x = exp(lg2);

    // Convert the 32-bit value to 0..65535 by multiplying by 65536-1:
    x -= x >> 16;
    (x.wrapping_add(32767) >> 16) as u16
}

// ---------------------------------------------------------------------------------------------------------------
// Gamma correction of single values
// ---------------------------------------------------------------------------------------------------------------

/// `png_gamma_8bit_correct` with floating point arithmetic.
// C: png.c:png_gamma_8bit_correct
pub fn gamma_8bit_correct_float(value: u32, gamma_val: i32) -> u8 {
    if value > 0 && value < 255 {
        let r = (255.0 * ((value as i32) as f64 / 255.0).powf(gamma_val as f64 * 0.00001) + 0.5)
            .floor();
        return r as u8;
    }
    (value & 0xff) as u8
}

/// `png_gamma_8bit_correct` without floating point arithmetic.
// C: png.c:png_gamma_8bit_correct
pub fn gamma_8bit_correct_fixed(value: u32, gamma_val: i32) -> u8 {
    let mut value = value;
    if value > 0 && value < 255 {
        let lg2 = log8bit(value);
        if let Some(res) = muldiv_fixed(gamma_val, lg2, PNG_FP_1) {
            return exp8bit(res);
        }
        // Overflow.
        value = 0;
    }
    (value & 0xff) as u8
}

/// `png_gamma_8bit_correct`: `255 * (value/255)^(gamma/100000)` rounded.
// C: png.c:png_gamma_8bit_correct
pub fn gamma_8bit_correct(value: u32, gamma_val: i32) -> u8 {
    if FIXED_ARITHMETIC {
        gamma_8bit_correct_fixed(value, gamma_val)
    } else {
        gamma_8bit_correct_float(value, gamma_val)
    }
}

/// `png_gamma_16bit_correct` with floating point arithmetic.
// C: png.c:png_gamma_16bit_correct
pub fn gamma_16bit_correct_float(value: u32, gamma_val: i32) -> u16 {
    if value > 0 && value < 65535 {
        let r = (65535.0 * ((value as i32) as f64 / 65535.0).powf(gamma_val as f64 * 0.00001)
            + 0.5)
            .floor();
        return r as u16;
    }
    value as u16
}

/// `png_gamma_16bit_correct` without floating point arithmetic.
// C: png.c:png_gamma_16bit_correct
pub fn gamma_16bit_correct_fixed(value: u32, gamma_val: i32) -> u16 {
    let mut value = value;
    if value > 0 && value < 65535 {
        let lg2 = log16bit(value);
        if let Some(res) = muldiv_fixed(gamma_val, lg2, PNG_FP_1) {
            return exp16bit(res);
        }
        // Overflow.
        value = 0;
    }
    value as u16
}

/// `png_gamma_16bit_correct`
// C: png.c:png_gamma_16bit_correct
pub fn gamma_16bit_correct(value: u32, gamma_val: i32) -> u16 {
    if FIXED_ARITHMETIC {
        gamma_16bit_correct_fixed(value, gamma_val)
    } else {
        gamma_16bit_correct_float(value, gamma_val)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Gamma tables
// ---------------------------------------------------------------------------------------------------------------

/// Internal function to build a single 16-bit table - the table consists of `num` 256 entry subtables, where `num`
/// is determined by `shift` - the amount to shift the input values right (or 16-number_of_signifiant_bits).
// C: png.c:png_build_16bit_table
fn build_16bit_table(png: &mut Png, shift: u32, gamma_val: i32) -> Result<Vec<Vec<u16>>> {
    // Various values derived from 'shift':
    let num: u32 = 1u32 << (8 - shift);
    // CSE the division
    let fmax: f64 = 1.0 / (((1i32) << (16 - shift)) - 1) as f64;
    let max: u32 = (1u32 << (16 - shift)) - 1;
    let max_by_2: u32 = 1u32 << (15 - shift);

    // png_calloc(png_ptr, num * (sizeof (png_uint_16p)))
    png.png_malloc_check(num as usize * std::mem::size_of::<usize>())?;
    let mut table: Vec<Vec<u16>> = Vec::with_capacity(num as usize);

    for i in 0..num {
        png.png_malloc_check(256 * 2)?;
        let mut sub_table: Vec<u16> = vec![0u16; 256];

        // The 'threshold' test is repeated here because it can arise for one of the 16-bit tables even if the others
        // don't hit it.
        if gamma_significant(gamma_val) {
            // The old code would overflow at the end and this would cause the 'pow' function to return a result >1,
            // resulting in an arithmetic error. This code follows the spec exactly; ig is the recovered input
            // sample, it always has 8-16 bits.
            for j in 0..256u32 {
                let mut ig: u32 = (j << (8 - shift)) + i;
                if FIXED_ARITHMETIC {
                    if shift != 0 {
                        ig = (ig * 65535 + max_by_2) / max;
                    }
                    sub_table[j as usize] = gamma_16bit_correct_fixed(ig, gamma_val);
                } else {
                    // Inline the 'max' scaling operation:
                    let d = (65535.0 * (ig as f64 * fmax).powf(gamma_val as f64 * 0.00001) + 0.5)
                        .floor();
                    sub_table[j as usize] = d as u16;
                }
            }
        } else {
            // We must still build a table, but do it the fast way.
            for j in 0..256u32 {
                let mut ig: u32 = (j << (8 - shift)) + i;
                if shift != 0 {
                    ig = (ig * 65535 + max_by_2) / max;
                }
                sub_table[j as usize] = ig as u16;
            }
        }
        table.push(sub_table);
    }
    Ok(table)
}

/// NOTE: this function expects the *inverse* of the overall gamma transformation required.
// C: png.c:png_build_16to8_table
fn build_16to8_table(png: &mut Png, shift: u32, gamma_val: i32) -> Result<Vec<Vec<u16>>> {
    let num: u32 = 1u32 << (8 - shift);
    let max: u32 = (1u32 << (16 - shift)) - 1;

    png.png_malloc_check(num as usize * std::mem::size_of::<usize>())?;
    let mut table: Vec<Vec<u16>> = Vec::with_capacity(num as usize);

    // 'num' is the number of tables and also the number of low bits of low bits of the input 16-bit value used to
    // select a table. Each table is itself indexed by the high 8 bits of the value.
    for _ in 0..num {
        png.png_malloc_check(256 * 2)?;
        table.push(vec![0u16; 256]);
    }

    // 'gamma_val' is set to the reciprocal of the value calculated above, so pow(out,g) is an *input* value. 'last'
    // is the last input value set.
    //
    // In the loop 'i' is used to find output values. Since the output is 8-bit there are only 256 possible values.
    // The tables are set up to select the closest possible output value for each input by finding the input value at
    // the boundary between each pair of output values and filling the table up to that boundary with the lower
    // output value.
    let mut last: u32 = 0;
    let mut set = |table: &mut Vec<Vec<u16>>, last: u32, v: u16| {
        if let Some(sub) = table.get_mut((last & (0xffu32 >> shift)) as usize) {
            if let Some(slot) = sub.get_mut((last >> (8 - shift)) as usize) {
                *slot = v;
            }
        }
    };
    for i in 0..255u32 {
        // 8-bit output value
        // Find the corresponding maximum input value
        let out: u16 = (i.wrapping_mul(257)) as u16; // 16-bit output value

        // Find the boundary value in 16 bits:
        let mut bound: u32 = gamma_16bit_correct(out as u32 + 128, gamma_val) as u32;

        // Adjust (round) to (16-shift) bits:
        bound = (bound.wrapping_mul(max).wrapping_add(32768)) / 65535 + 1;

        while last < bound {
            set(&mut table, last, out);
            last += 1;
        }
    }

    // And fill in the final entries.
    while last < (num << 8) {
        set(&mut table, last, 65535);
        last += 1;
    }
    Ok(table)
}

/// Build a single 8-bit table: same as the 16-bit case but much simpler (and typically much faster).
// C: png.c:png_build_8bit_table
fn build_8bit_table(png: &mut Png, gamma_val: i32) -> Result<Vec<u8>> {
    png.png_malloc_check(256)?;
    let mut table = vec![0u8; 256];
    if gamma_significant(gamma_val) {
        for i in 0..256u32 {
            table[i as usize] = gamma_8bit_correct(i, gamma_val);
        }
    } else {
        for i in 0..256u32 {
            table[i as usize] = (i & 0xff) as u8;
        }
    }
    Ok(table)
}

impl Png {
    /// This does the right thing based on the bit_depth field of the png_struct, interpreting values as 8-bit or
    /// 16-bit. While the result is nominally a 16-bit value if bit depth is 8 then the result is 8-bit (as are the
    /// arguments.)
    // C: png.c:png_gamma_correct
    pub fn gamma_correct(&self, value: u32, gamma_val: i32) -> u16 {
        if self.bit_depth == 8 {
            return gamma_8bit_correct(value, gamma_val) as u16;
        }
        gamma_16bit_correct(value, gamma_val)
    }

    /// Release the memory used by the gamma tables.
    // C: png.c:png_destroy_gamma_table
    pub fn destroy_gamma_table(&mut self) {
        self.gamma_table = None;
        self.gamma_16_table = None;
        self.gamma_from_1 = None;
        self.gamma_to_1 = None;
        self.gamma_16_from_1 = None;
        self.gamma_16_to_1 = None;
    }

    /// We build the 8- or 16-bit gamma tables here. Note that for 16-bit tables, we don't make a full table if we are
    /// reducing to 8-bit in the future.
    // C: png.c:png_build_gamma_table
    pub fn build_gamma_table(&mut self, bit_depth: i32) -> Result<()> {
        // Remove any existing table; this copes with multiple calls to png_read_update_info. The warning is because
        // building the gamma tables multiple times is a performance hit - it's harmless but the ability to call
        // png_read_update_info() multiple times is new in 1.5.6 so it seems sensible to warn if the app introduces
        // such a hit.
        if self.gamma_table.is_some() || self.gamma_16_table.is_some() {
            self.warning("gamma table being rebuilt");
            self.destroy_gamma_table();
        }

        // The following fields are set, finally, in png_init_read_transformations. If file_gamma is 0 (unset)
        // nothing can be done otherwise if screen_gamma is 0 (unset) there is no gamma correction but to/from linear
        // is possible.
        let file_gamma: i32 = self.file_gamma;
        let screen_gamma: i32 = self.screen_gamma;
        let file_to_linear: i32 = reciprocal(file_gamma);
        let linear_to_screen: i32;
        let correction: i32;

        if screen_gamma > 0 {
            linear_to_screen = reciprocal(screen_gamma);
            correction = reciprocal2(screen_gamma, file_gamma);
        } else {
            // screen gamma unknown
            linear_to_screen = file_gamma;
            correction = PNG_FP_1;
        }

        if bit_depth <= 8 {
            self.gamma_table = Some(build_8bit_table(self, correction)?);

            if (self.transformations & (PNG_COMPOSE | PNG_RGB_TO_GRAY)) != 0 {
                self.gamma_to_1 = Some(build_8bit_table(self, file_to_linear)?);
                self.gamma_from_1 = Some(build_8bit_table(self, linear_to_screen)?);
            }
        } else {
            let mut shift: u32;
            let sig_bit: u32;

            if (self.color_type & PNG_COLOR_MASK_COLOR) != 0 {
                let mut sb = self.sig_bit.red;
                if self.sig_bit.green > sb {
                    sb = self.sig_bit.green;
                }
                if self.sig_bit.blue > sb {
                    sb = self.sig_bit.blue;
                }
                sig_bit = sb as u32;
            } else {
                sig_bit = self.sig_bit.gray as u32;
            }

            // 16-bit gamma code uses this equation:
            //
            //   ov = table[(iv & 0xff) >> gamma_shift][iv >> 8]
            //
            // Where 'iv' is the input color value and 'ov' is the output value - pow(iv, gamma).
            if sig_bit > 0 && sig_bit < 16 {
                // shift == insignificant bits
                shift = (16 - sig_bit) & 0xff;
            } else {
                shift = 0; // keep all 16 bits
            }

            if (self.transformations & (PNG_16_TO_8 | PNG_SCALE_16_TO_8)) != 0 {
                // PNG_MAX_GAMMA_8 is the number of bits to keep - effectively the significant bits in the *input*
                // when the output will eventually be 8 bits. By default it is 11.
                if shift < (16 - PNG_MAX_GAMMA_8) {
                    shift = 16 - PNG_MAX_GAMMA_8;
                }
            }

            if shift > 8 {
                shift = 8; // Guarantees at least one table!
            }

            self.gamma_shift = shift as i32;

            // NOTE: prior to 1.5.4 this test used to include PNG_BACKGROUND (now PNG_COMPOSE). This effectively
            // smashed the background calculation for 16-bit output because the 8-bit table assumes the result will
            // be reduced to 8 bits.
            if (self.transformations & (PNG_16_TO_8 | PNG_SCALE_16_TO_8)) != 0 {
                self.gamma_16_table = Some(build_16to8_table(self, shift, reciprocal(correction))?);
            } else {
                self.gamma_16_table = Some(build_16bit_table(self, shift, correction)?);
            }

            if (self.transformations & (PNG_COMPOSE | PNG_RGB_TO_GRAY)) != 0 {
                self.gamma_16_to_1 = Some(build_16bit_table(self, shift, file_to_linear)?);

                // Notice that the '16 from 1' table should be full precision, however the lookup on this table
                // still uses gamma_shift, so it can't be.
                self.gamma_16_from_1 = Some(build_16bit_table(self, shift, linear_to_screen)?);
            }
        }
        Ok(())
    }
}
