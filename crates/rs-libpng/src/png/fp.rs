//! png.c: ASCII floating point checking and formatting, `png_fixed`.
use crate::consts::*;
use crate::types::*;

const DBL_DIG: u32 = 15;
const DBL_MIN: f64 = f64::MIN_POSITIVE;
const DBL_MAX: f64 = f64::MAX;
const DBL_MIN_10_EXP: i32 = -307;

// PNG_FP_STATE + PNG_FP_SAW_* combinations used by the state machine of `check_fp_number`.
const INTEGER_SIGN: i32 = PNG_FP_INTEGER + PNG_FP_SAW_SIGN;
const INTEGER_DOT: i32 = PNG_FP_INTEGER + PNG_FP_SAW_DOT;
const INTEGER_DIGIT: i32 = PNG_FP_INTEGER + PNG_FP_SAW_DIGIT;
const INTEGER_E: i32 = PNG_FP_INTEGER + PNG_FP_SAW_E;
const FRACTION_DIGIT: i32 = PNG_FP_FRACTION + PNG_FP_SAW_DIGIT;
const FRACTION_E: i32 = PNG_FP_FRACTION + PNG_FP_SAW_E;
const EXPONENT_SIGN: i32 = PNG_FP_EXPONENT + PNG_FP_SAW_SIGN;
const EXPONENT_DIGIT: i32 = PNG_FP_EXPONENT + PNG_FP_SAW_DIGIT;

/// Check an ASCII formatted floating point value (see pngpriv.h for the state flags). `string[..size]` is examined;
/// `statep` / `whereami` carry the parser state between calls. Returns true iff at least one digit was seen.
// C: png.c:png_check_fp_number
pub fn check_fp_number(string: &[u8], size: usize, statep: &mut i32, whereami: &mut usize) -> bool {
    let mut state = *statep;
    let mut i = *whereami;
    let size = size.min(string.len());

    // `png_fp_add` / `png_fp_set`: the former preserves, the latter keeps only the sticky flags
    macro_rules! fp_add {
        ($flags:expr) => {
            state |= $flags
        };
    }
    macro_rules! fp_set {
        ($value:expr) => {
            state = ($value) | (state & PNG_FP_STICKY)
        };
    }

    'scan: while i < size {
        // First find the type of the next character
        let ty: i32 = match string[i] {
            43 => PNG_FP_SAW_SIGN,
            45 => PNG_FP_SAW_SIGN + PNG_FP_NEGATIVE,
            46 => PNG_FP_SAW_DOT,
            48 => PNG_FP_SAW_DIGIT,
            49..=57 => PNG_FP_SAW_DIGIT + PNG_FP_NONZERO,
            69 | 101 => PNG_FP_SAW_E,
            _ => break 'scan,
        };

        // Now deal with this type according to the current state, the type is arranged to not overlap the bits of
        // the PNG_FP_STATE.
        match (state & PNG_FP_STATE) + (ty & PNG_FP_SAW_ANY) {
            INTEGER_SIGN => {
                if (state & PNG_FP_SAW_ANY) != 0 {
                    break 'scan; // not a part of the number
                }
                fp_add!(ty);
            }
            INTEGER_DOT => {
                // Ok as trailer, ok as lead of fraction.
                if (state & PNG_FP_SAW_DOT) != 0 {
                    break 'scan; // two dots
                } else if (state & PNG_FP_SAW_DIGIT) != 0 {
                    // trailing dot?
                    fp_add!(ty);
                } else {
                    fp_set!(PNG_FP_FRACTION | ty);
                }
            }
            INTEGER_DIGIT => {
                if (state & PNG_FP_SAW_DOT) != 0 {
                    // delayed fraction
                    fp_set!(PNG_FP_FRACTION | PNG_FP_SAW_DOT);
                }
                fp_add!(ty | PNG_FP_WAS_VALID);
            }
            INTEGER_E => {
                if (state & PNG_FP_SAW_DIGIT) == 0 {
                    break 'scan;
                }
                fp_set!(PNG_FP_EXPONENT);
            }
            FRACTION_DIGIT => {
                fp_add!(ty | PNG_FP_WAS_VALID);
            }
            FRACTION_E => {
                // This is correct because the trailing '.' on an integer is handled above - so we can only get here
                // with the sequence ".E" (with no preceding digits).
                if (state & PNG_FP_SAW_DIGIT) == 0 {
                    break 'scan;
                }
                fp_set!(PNG_FP_EXPONENT);
            }
            EXPONENT_SIGN => {
                if (state & PNG_FP_SAW_ANY) != 0 {
                    break 'scan; // not a part of the number
                }
                fp_add!(PNG_FP_SAW_SIGN);
            }
            EXPONENT_DIGIT => {
                fp_add!(PNG_FP_SAW_DIGIT | PNG_FP_WAS_VALID);
            }
            _ => break 'scan,
        }

        // The character seems ok, continue.
        i += 1;
    }

    // Here at the end, update the state and return the correct return code.
    *statep = state;
    *whereami = i;

    (state & PNG_FP_SAW_DIGIT) != 0
}

/// The same but for a complete string. Returns the state (non-zero) or 0.
// C: png.c:png_check_fp_string
pub fn check_fp_string(string: &[u8], size: usize) -> i32 {
    let mut state = 0;
    let mut char_index = 0usize;
    if check_fp_number(string, size, &mut state, &mut char_index)
        && (char_index == size || string.get(char_index).copied().unwrap_or(0) == 0)
    {
        return state; // must be non-zero - see above
    }
    0 // i.e. fail
}

/// A simple accurate power of ten from an integral exponent.
// C: png.c:png_pow10
fn pow10(power: i32) -> f64 {
    let mut power = power;
    let mut recip = false;
    let mut d: f64 = 1.0;

    // Handle negative exponent with a reciprocal at the end because 10 is exact whereas .1 is inexact in base 2
    if power < 0 {
        if power < DBL_MIN_10_EXP {
            return 0.0;
        }
        recip = true;
        power = -power;
    }

    if power > 0 {
        // Decompose power bitwise.
        let mut mult: f64 = 10.0;
        loop {
            if (power & 1) != 0 {
                d *= mult;
            }
            mult *= mult;
            power >>= 1;
            if power <= 0 {
                break;
            }
        }
        if recip {
            d = 1.0 / d;
        }
    }
    // else power is 0 and d is 1
    d
}

/// `frexp` for a positive normal finite `x`: the base 2 exponent such that `x = m * 2^e`, `m` in `[0.5, 1)`.
fn frexp_exp(x: f64) -> i32 {
    (((x.to_bits() >> 52) & 0x7ff) as i32) - 1022
}

impl Png {
    /// Format a floating point value in ASCII with a given precision; `ascii[..size]` is the buffer.
    // C: png.c:png_ascii_from_fp
    // C `!(fp >= DBL_MIN)` deliberately also catches NaN; `fp < DBL_MIN` would not.
    // the put! macro mirrors C `*ascii++ = ...`; the final increment is never read.
    #[allow(unused_assignments)]
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    pub fn ascii_from_fp(
        &mut self,
        ascii: &mut [u8],
        size: usize,
        fp: f64,
        precision: u32,
    ) -> Result<()> {
        let mut size = size.min(ascii.len());
        let mut fp = fp;
        let mut precision = precision;
        // `ascii` pointer of the C as an index
        let mut a: usize = 0;
        macro_rules! put {
            ($v:expr) => {{
                if let Some(slot) = ascii.get_mut(a) {
                    *slot = $v as u8;
                }
                a += 1;
            }};
        }
        macro_rules! pre_dec {
            () => {{
                a = a.saturating_sub(1);
                ascii.get(a).copied().unwrap_or(0)
            }};
        }

        if precision < 1 {
            precision = DBL_DIG;
        }
        // Enforce the limit of the implementation precision too.
        if precision > DBL_DIG + 1 {
            precision = DBL_DIG + 1;
        }

        // Basic sanity checks
        if size >= precision as usize + 5 {
            // See the requirements below.
            if fp < 0.0 {
                fp = -fp;
                put!(45); // '-'  PLUS 1 TOTAL 1
                size -= 1;
            }

            if fp >= DBL_MIN && fp <= DBL_MAX {
                // First extract a base 10 exponent of the number, the calculation below rounds down when converting
                // from base 2 to base 10 (multiply by log10(2) - 0.3010, but 77/256 is 0.3008, so exp_b10 needs to
                // be increased. The arithmetic shift performs a floor() unlike C arithmetic.
                let mut exp_b10: i32 = frexp_exp(fp);
                exp_b10 = (exp_b10 * 77) >> 8; // <= exponent to base 10

                // Avoid underflow here.
                let mut base = pow10(exp_b10); // May underflow

                while base < DBL_MIN || base < fp {
                    // And this may overflow.
                    let test = pow10(exp_b10 + 1);
                    if test <= DBL_MAX {
                        exp_b10 += 1;
                        base = test;
                    } else {
                        break;
                    }
                }

                // Normalize fp and correct exp_b10, after this fp is in the range [.1,1) and exp_b10 is both the
                // exponent and the digit *before* which the decimal point should be inserted (starting with 0 for
                // the first digit).
                fp /= base;
                while fp >= 1.0 {
                    fp /= 10.0;
                    exp_b10 += 1;
                }

                // Because of the code above fp may, at this point, be less than .1, this is ok because the code
                // below can handle the leading zeros this generates.
                let mut czero: u32;
                let mut clead: u32;
                let mut cdigits: u32;
                let mut exponent = [0u8; 10];

                // Allow up to two leading zeros - this will not lengthen the number compared to using E-n.
                if exp_b10 < 0 && exp_b10 > -3 {
                    // PLUS 3 TOTAL 4
                    czero = 0u32.wrapping_sub(exp_b10 as u32); // PLUS 2 digits: TOTAL 3
                    exp_b10 = 0; // Dot added below before first output.
                } else {
                    czero = 0; // No zeros to add
                }

                // Generate the digit list, stripping trailing zeros and inserting a '.' before a digit if the
                // exponent is 0.
                clead = czero; // Count of leading zeros
                cdigits = 0; // Count of digits in list.

                loop {
                    let mut d: f64;

                    fp *= 10.0;
                    // Use modf here, not floor and subtract, so that the separation is done in one step. At the end
                    // of the loop don't break the number into parts so that the final digit is rounded.
                    if cdigits.wrapping_add(czero).wrapping_add(1) < precision.wrapping_add(clead) {
                        d = fp.trunc();
                        fp -= d;
                    } else {
                        d = (fp + 0.5).floor();

                        if d > 9.0 {
                            // Rounding up to 10, handle that here.
                            if czero > 0 {
                                czero -= 1;
                                d = 1.0;
                                if cdigits == 0 {
                                    clead = clead.wrapping_sub(1);
                                }
                            } else {
                                while cdigits > 0 && d > 9.0 {
                                    let mut ch = pre_dec!() as i8 as i32;

                                    if exp_b10 != -1 {
                                        exp_b10 += 1;
                                    } else if ch == 46 {
                                        ch = pre_dec!() as i8 as i32;
                                        size = size.wrapping_add(1);
                                        // Advance exp_b10 to '1', so that the decimal point happens after the
                                        // previous digit.
                                        exp_b10 = 1;
                                    }

                                    cdigits -= 1;
                                    d = (ch - 47) as f64; // I.e. 1+(ch-48)
                                }

                                // Did we reach the beginning? If so adjust the exponent but take into account the
                                // leading decimal point.
                                if d > 9.0 {
                                    // cdigits == 0
                                    if exp_b10 == -1 {
                                        // Leading decimal point (plus zeros?), if we lose the decimal point here it
                                        // must be reentered below.
                                        let ch = pre_dec!() as i8 as i32;

                                        if ch == 46 {
                                            size = size.wrapping_add(1);
                                            exp_b10 = 1;
                                        }
                                        // Else lost a leading zero, so 'exp_b10' is still ok at (-1)
                                    } else {
                                        exp_b10 += 1;
                                    }

                                    // In all cases we output a '1'
                                    d = 1.0;
                                }
                            }
                        }
                        fp = 0.0; // Guarantees termination below.
                    }

                    if d == 0.0 {
                        czero = czero.wrapping_add(1);
                        if cdigits == 0 {
                            clead = clead.wrapping_add(1);
                        }
                    } else {
                        // Included embedded zeros in the digit count.
                        cdigits = cdigits.wrapping_add(czero).wrapping_sub(clead);
                        clead = 0;

                        while czero > 0 {
                            // exp_b10 == (-1) means we just output the decimal place - after the DP don't adjust
                            // 'exp_b10' any more!
                            if exp_b10 != -1 {
                                if exp_b10 == 0 {
                                    put!(46);
                                    size = size.wrapping_sub(1);
                                }
                                // PLUS 1: TOTAL 4
                                exp_b10 -= 1;
                            }
                            put!(48);
                            czero -= 1;
                        }

                        if exp_b10 != -1 {
                            if exp_b10 == 0 {
                                put!(46); // counted above
                                size = size.wrapping_sub(1);
                            }
                            exp_b10 -= 1;
                        }
                        put!(48 + d as i32);
                        cdigits = cdigits.wrapping_add(1);
                    }

                    if !(cdigits.wrapping_add(czero) < precision.wrapping_add(clead)
                        && fp > DBL_MIN)
                    {
                        break;
                    }
                }

                // The total output count (max) is now 4+precision

                // Check for an exponent, if we don't need one we are done and just need to terminate the string. At
                // this point, exp_b10==(-1) is effectively a flag: it got to '-1' because of the decrement, after
                // outputting the decimal point above. (The exponent required is *not* -1.)
                if exp_b10 >= -1 && exp_b10 <= 2 {
                    // The following only happens if we didn't output the leading zeros above for negative exponent,
                    // so this doesn't add to the digit requirement.
                    while exp_b10 > 0 {
                        exp_b10 -= 1;
                        put!(48);
                    }
                    put!(0);
                    // Total buffer requirement (including the '\0') is 5+precision - see check at the start.
                    return Ok(());
                }

                // Here if an exponent is required, adjust size for the digits we output but did not count. The
                // total digit output here so far is at most 1+precision - no decimal point and no leading or
                // trailing zeros have been output.
                size = size.wrapping_sub(cdigits as usize);

                put!(69); // 'E': PLUS 1 TOTAL 2+precision
                size = size.wrapping_sub(1);

                // The following use of an unsigned temporary avoids ambiguities in the signed arithmetic on exp_b10.
                let mut uexp_b10: u32;
                if exp_b10 < 0 {
                    put!(45); // '-': PLUS 1 TOTAL 3+precision
                    size = size.wrapping_sub(1);
                    uexp_b10 = 0u32.wrapping_sub(exp_b10 as u32);
                } else {
                    uexp_b10 = exp_b10 as u32;
                }

                cdigits = 0;
                while uexp_b10 > 0 {
                    exponent[cdigits as usize] = (48 + uexp_b10 % 10) as u8;
                    cdigits += 1;
                    uexp_b10 /= 10;
                }

                // Need another size check here for the exponent digits, so this need not be considered above.
                if size > cdigits as usize {
                    while cdigits > 0 {
                        cdigits -= 1;
                        put!(exponent[cdigits as usize]);
                    }
                    put!(0);
                    return Ok(());
                }
            } else if !(fp >= DBL_MIN) {
                put!(48); // '0'
                put!(0);
                return Ok(());
            } else {
                put!(105); // 'i'
                put!(110); // 'n'
                put!(102); // 'f'
                put!(0);
                return Ok(());
            }
        }

        // Here on buffer too small.
        Err(self.error("ASCII conversion buffer too small"))
    }

    /// Format a fixed point value in ASCII.
    // C: png.c:png_ascii_from_fixed
    // the put! macro mirrors C `*ascii++ = ...`; the final increment is never read.
    #[allow(unused_assignments)]
    pub fn ascii_from_fixed(&mut self, ascii: &mut [u8], size: usize, fp: i32) -> Result<()> {
        let size = size.min(ascii.len());
        let mut a: usize = 0;
        macro_rules! put {
            ($v:expr) => {{
                if let Some(slot) = ascii.get_mut(a) {
                    *slot = $v as u8;
                }
                a += 1;
            }};
        }

        // Require space for 10 decimal digits, a decimal point, a minus sign and a trailing \0, 13 characters:
        if size > 12 {
            let mut num: u32;

            // Avoid overflow here on the minimum integer.
            if fp < 0 {
                put!(45);
                num = fp.wrapping_neg() as u32;
            } else {
                num = fp as u32;
            }

            if num <= 0x8000_0000 {
                // else overflowed
                let mut ndigits: u32 = 0;
                let mut first: u32 = 16; // flag value
                let mut digits = [0u8; 10];

                while num != 0 {
                    // Split the low digit off num:
                    let tmp = num / 10;
                    num -= tmp * 10;
                    digits[ndigits as usize] = (48 + num) as u8;
                    ndigits += 1;
                    // Record the first non-zero digit, note that this is a number starting at 1, it's not
                    // actually the array index.
                    if first == 16 && num > 0 {
                        first = ndigits;
                    }
                    num = tmp;
                }

                if ndigits > 0 {
                    while ndigits > 5 {
                        ndigits -= 1;
                        put!(digits[ndigits as usize]);
                    }
                    // The remaining digits are fractional digits, ndigits is '5' or smaller at this point. It is
                    // certainly not zero. Check for a non-zero fractional digit:
                    if first <= 5 {
                        put!(46); // decimal point
                                  // ndigits may be <5 for small numbers, output leading zeros then ndigits digits to first:
                        let mut i = 5;
                        while ndigits < i {
                            put!(48);
                            i -= 1;
                        }
                        while ndigits >= first {
                            ndigits -= 1;
                            put!(digits[ndigits as usize]);
                        }
                        // Don't output the trailing zeros!
                    }
                } else {
                    put!(48);
                }

                // And null terminate the string:
                put!(0);
                return Ok(());
            }
        }

        // Here on buffer too small.
        Err(self.error("ASCII conversion buffer too small"))
    }

    /// `png_fixed`: convert a double to a 1/100000 fixed point value, `png_fixed_error(text)` on overflow.
    // C: png.c:png_fixed
    pub fn fixed(&mut self, fp: f64, text: &str) -> Result<i32> {
        let r = (100000.0 * fp + 0.5).floor();
        if r > 2147483647.0 || r < -2147483648.0 {
            return Err(self.fixed_error(text));
        }
        Ok(r as i32)
    }

    /// `png_fixed_ITU`: convert a double to a 1/10000 unsigned fixed point value.
    // C: png.c:png_fixed_ITU
    pub fn fixed_itu(&mut self, fp: f64, text: &str) -> Result<u32> {
        let r = (10000.0 * fp + 0.5).floor();
        if r > 2147483647.0 || r < 0.0 {
            return Err(self.fixed_error(text));
        }
        Ok(r as u32)
    }
}
