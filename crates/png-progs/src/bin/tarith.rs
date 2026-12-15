//! Rust port of `contrib/libtests/tarith.c`: validate libpng's internal arithmetic (ASCII to floating point, the fp number
//! parser, `png_muldiv`, the gamma log/exp/correction functions).
//!
//! The C program includes the complete source of `png.c`; here the corresponding rs-libpng functions are used
//! (`png_ascii_from_fp`, `png_check_fp_number`, `png_muldiv`, `png_gamma_8bit_correct`, `png_gamma_16bit_correct`).
//!
//! DEVIATIONS: the C program does not build against libpng 1.6.59 as shipped (it includes `pngpriv.h` twice and needs
//! `png_64bit_product`, which libpng no longer has); `png_64bit_product` is modelled here as in the old libpng
//! (`hi:lo` halves of the unsigned 64-bit product) and the C `long` is 64 bits as on the C reference platform.
//! `rand()` is glibc's TYPE_3 generator seeded with 1, so the pseudo-random sequences match the C program.
#![allow(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::too_many_arguments,
    clippy::if_same_then_else,
    clippy::manual_strip,
    clippy::manual_clamp,
    clippy::unnecessary_unwrap
)] // lint allowances: faithful, line-for-line port of the C control flow and float comparisons (NaN semantics)

use png_progs::common::{err_bytes, exit};
use png_progs::pngvalid::run::{c_atof, c_atoi};
use png_progs::pngvalid::{fmt_g, PNG_LIBPNG_VER_STRING};
use png_progs::{err, out};
use rs_libpng::png::{check_fp_number, gamma_16bit_correct, gamma_8bit_correct, muldiv};
use rs_libpng::{Png, PNG_FP_1, PNG_FP_NEGATIVE, PNG_FP_NONZERO, PNG_FP_SAW_DIGIT};

const DBL_DIG: usize = 15;
const DBL_MAX_EXP: i32 = 1024;
const DBL_MIN_EXP: i32 = -1021;
const RAND_MAX: u32 = 0x7fffffff;

const PNG_FP_Z_MASK: i32 = PNG_FP_SAW_DIGIT | PNG_FP_NONZERO;
const PNG_FP_NZ_MASK: i32 = PNG_FP_Z_MASK | PNG_FP_NEGATIVE;

fn fp_is_zero(state: i32) -> bool {
    (state & PNG_FP_Z_MASK) == PNG_FP_SAW_DIGIT
}
fn fp_is_positive(state: i32) -> bool {
    (state & PNG_FP_NZ_MASK) == PNG_FP_Z_MASK
}
fn fp_is_negative(state: i32) -> bool {
    (state & PNG_FP_NZ_MASK) == PNG_FP_NZ_MASK
}

/// glibc `rand()` (TYPE_3 additive feedback generator, default seed 1).
struct Rand {
    pos: usize,
    ring: [u32; 31],
}

impl Rand {
    fn new() -> Rand {
        let mut ring = [0u32; 31];
        ring[0] = 1;
        for i in 1..31 {
            let w = (16807 * ring[i - 1] as i64) % 2147483647;
            ring[i] = (if w < 0 { w + 2147483647 } else { w }) as u32;
        }
        let mut g = Rand { pos: 0, ring };
        // glibc discards the first 310 outputs after seeding
        for _ in 0..310 {
            g.next();
        }
        g
    }

    /// Returns the next value in `0..=RAND_MAX`.
    fn next(&mut self) -> u32 {
        // fptr = pos + 3, rptr = pos (mod 31): *fptr += *rptr; result = *fptr >> 1
        let f = (self.pos + 3) % 31;
        let v = self.ring[f].wrapping_add(self.ring[self.pos]);
        self.ring[f] = v;
        self.pos = (self.pos + 1) % 31;
        v >> 1
    }
}

/// `frexp`: only the exponent-normalized mantissa, the exponent is not needed here.
fn frexp_mant(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    if exp == 0 {
        // subnormal: scale up first
        let y = x * f64::from_bits(((1023 + 54) as u64) << 52);
        return frexp_mant(y);
    }
    f64::from_bits((bits & !(0x7ffu64 << 52)) | (1022u64 << 52))
}

/// `ldexp` (musl's `scalbn`, correctly rounded)
fn ldexp(x: f64, n: i32) -> f64 {
    let mut y = x;
    let mut n = n;
    let p1023 = f64::from_bits(((1023 + 1023) as u64) << 52); // 2^1023
    let pm969 = f64::from_bits((1023 - 969) as u64 * (1u64 << 52)); // 2^-969
    if n > 1023 {
        y *= p1023;
        n -= 1023;
        if n > 1023 {
            y *= p1023;
            n -= 1023;
            if n > 1023 {
                n = 1023;
            }
        }
    } else if n < -1022 {
        y *= pm969;
        n += 969;
        if n < -1022 {
            y *= pm969;
            n += 969;
            if n < -1022 {
                n = -1022;
            }
        }
    }
    y * f64::from_bits(((0x3ff + n) as u64) << 52)
}

/// A byte string builder for messages that may contain arbitrary bytes (`%c`, `%s` of a char buffer).
struct Msg(Vec<u8>);

impl Msg {
    fn new() -> Msg {
        Msg(Vec::new())
    }
    fn s(&mut self, s: &str) -> &mut Msg {
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    fn b(&mut self, b: &[u8]) -> &mut Msg {
        self.0.extend_from_slice(b);
        self
    }
    fn c(&mut self, c: u8) -> &mut Msg {
        self.0.push(c);
        self
    }
    fn emit(&self) {
        err_bytes(&self.0);
    }
}

/// The part of a char buffer before the first NUL (`%s`).
fn cstr(b: &[u8]) -> &[u8] {
    match b.iter().position(|&c| c == 0) {
        Some(n) => &b[..n],
        None => b,
    }
}

fn is_print(ch: i32) -> bool {
    (32..127).contains(&ch)
}
fn is_digit(ch: i32) -> bool {
    (48..58).contains(&ch)
}

/// Global `verbose` of tarith.c.
struct Globals {
    verbose: i32,
}

// ---------------------------------------------------------------------------------------------------------------------
// ASCII to fp

fn validation_ascii_to_fp(g: &Globals, count: i32, args: &[String]) -> i32 {
    let mut rng = Rand::new();
    let mut showall = false;
    let mut max_error = 2.0f64;
    let mut max_error_abs = 17.0f64;
    let mut max = 0.0f64;
    let mut max_abs = 0.0f64;
    let mut test = 0.0f64;
    let mut precision: i32 = 5;
    let mut nonfinite = 0;
    let mut finite = 0;
    let mut ok = 0;
    let mut failcount = 0;
    let mut minorarith = 0;

    // C: png_ascii_from_fp(0, ...): the png_error calls are redefined as warnings that print and continue
    let mut pp = Png::create_read_struct(
        PNG_LIBPNG_VER_STRING,
        0,
        Some(Box::new(|_p: &mut Png, msg: &[u8]| {
            let mut m = Msg::new();
            m.s("validation: ").b(msg).s("\n");
            m.emit();
            None
        })),
        None,
    )
    .expect("png_create_read_struct");

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let remaining = args.len() - i - 1;
        if a == "-a" {
            showall = true;
        } else if a == "-e" && remaining > 0 {
            i += 1;
            max_error = c_atof(&args[i]);
        } else if a == "-E" && remaining > 0 {
            i += 1;
            max_error_abs = c_atof(&args[i]);
        } else {
            err!("unknown argument {}\n", a);
            return 1;
        }
        i += 1;
    }

    let mut count = count;
    loop {
        let mut failed = false;
        let mut buffer = [0u8; 64];

        if test.is_finite() {
            finite += 1;
        } else {
            nonfinite += 1;
        }

        if g.verbose != 0 {
            err!("{} {}\n", fmt_g(test, DBL_DIG), precision);
        }

        buffer.fill(71);

        let _ = pp.ascii_from_fp(&mut buffer, precision as usize + 10, test, precision as u32);

        if buffer[precision as usize + 7] != 71 {
            let mut m = Msg::new();
            m.s(&fmt_g(test, 6))
                .s(&format!("[{}] -> '", precision))
                .b(cstr(&buffer))
                .s(&format!("'[{}] buffer overflow\n", cstr(&buffer).len()));
            m.emit();
            failed = true;
        }

        let mut state: i32 = 0;
        let mut index: usize = 0;
        if !test.is_finite() {
            let bs = cstr(&buffer);
            if (test >= 0.0 && bs != b"inf") || (test < 0.0 && bs != b"-inf") {
                let mut m = Msg::new();
                m.s(&fmt_g(test, 6))
                    .s(&format!("[{}] -> '", precision))
                    .b(bs)
                    .s("' but expected 'inf'\n");
                m.emit();
                failed = true;
            }
        } else if !check_fp_number(&buffer, precision as usize + 10, &mut state, &mut index)
            || buffer[index] != 0
        {
            let mut m = Msg::new();
            m.s(&fmt_g(test, 6))
                .s(&format!("[{}] -> '", precision))
                .b(cstr(&buffer))
                .s("' but has bad format ('")
                .c(buffer[index])
                .s("')\n");
            m.emit();
            failed = true;
        } else if fp_is_negative(state) && !(test < 0.0) {
            let mut m = Msg::new();
            m.s(&fmt_g(test, 6))
                .s(&format!("[{}] -> '", precision))
                .b(cstr(&buffer))
                .s("' but negative value not so reported\n");
            m.emit();
            failed = true;
        } else if fp_is_zero(state) && !(test == 0.0) {
            let mut m = Msg::new();
            m.s(&fmt_g(test, 6))
                .s(&format!("[{}] -> '", precision))
                .b(cstr(&buffer))
                .s("' but zero value not so reported\n");
            m.emit();
            failed = true;
        } else if fp_is_positive(state) && !(test > 0.0) {
            let mut m = Msg::new();
            m.s(&fmt_g(test, 6))
                .s(&format!("[{}] -> '", precision))
                .b(cstr(&buffer))
                .s("' but positive value not so reported\n");
            m.emit();
            failed = true;
        } else {
            let out = atof_bytes(cstr(&buffer));
            let change = ((out - test) / test).abs();
            let allow = 0.5
                / 10f64.powf(if precision as usize >= DBL_DIG {
                    (DBL_DIG - 1) as f64
                } else {
                    (precision - 1) as f64
                });

            if change >= allow && (out.is_finite() || (test / f64::MAX).abs() <= 1.0 - allow) {
                let percent = if precision as usize >= DBL_DIG {
                    max_error_abs
                } else {
                    max_error
                };
                let allowp = (change - allow) * 100.0 / allow;

                if precision as usize >= DBL_DIG {
                    if max_abs < allowp {
                        max_abs = allowp;
                    }
                } else if max < allowp {
                    max = allowp;
                }

                if showall || allowp >= percent {
                    let mut m = Msg::new();
                    m.s(&fmt_g(test, DBL_DIG))
                        .s(&format!("[{}] -> '", precision))
                        .b(cstr(&buffer))
                        .s("' -> ")
                        .s(&fmt_g(out, DBL_DIG))
                        .s(&format!(
                            " number changed ({} > {} ({}%))\n",
                            fmt_g(change, 6),
                            fmt_g(allow, 6),
                            allowp.round() as i32
                        ));
                    m.emit();
                    failed = true;
                } else {
                    minorarith += 1;
                }
            }
        }

        if failed {
            failcount += 1;
        } else {
            ok += 1;
        }

        // Generate a new number and precision.
        precision = rng.next() as i32;
        if precision & 1 != 0 {
            test = -test;
        }
        precision >>= 1;

        if test == 0.0 || !test.is_finite() {
            test = (precision + 1) as f64;
        } else {
            let exponent = precision % (DBL_MAX_EXP - DBL_MIN_EXP) + DBL_MIN_EXP;
            let r = rng.next();
            test = frexp_mant(test * r as f64);
            test = ldexp(test, exponent);
            precision >>= 8;
        }

        precision = (precision & 0x1f) + 1;

        count -= 1;
        if count == 0 {
            break;
        }
    }

    out!(
        "Tested {} finite values, {} non-finite, {} OK ({} failed) {} minor arithmetic errors\n",
        finite,
        nonfinite,
        ok,
        failcount,
        minorarith
    );
    out!(
        " Error with >={} digit precision {:.2}%\n",
        DBL_DIG,
        max_abs
    );
    out!(" Error with < {} digit precision {:.2}%\n", DBL_DIG, max);
    0
}

/// C `atof` of a byte string.
fn atof_bytes(b: &[u8]) -> f64 {
    c_atof(&String::from_utf8_lossy(b))
}

// ---------------------------------------------------------------------------------------------------------------------
// checkfp

const START: i32 = 0;
const FRACTION: i32 = 1;
const EXPONENT: i32 = 2;

const HEXDIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// `state_characters[].tests`
fn state_tests(state: i32) -> &'static [u8] {
    match state {
        START => b"+-.e*0369",
        FRACTION => b"+-.E#0147",
        _ => b"+-.eE^0258",
    }
}

struct CheckFpCommand {
    number: [u8; 1024],
    limit: i32,
    verbose: i32,
    ctimes: i32,
    cmillions: i32,
    cinvalid: i32,
    cnoaccept: i32,
}

#[derive(Clone, Copy)]
struct CheckFpControl {
    cnumber: usize,
    check_state: i32,
    at_start: bool,
    cdigits_in_state: i32,
    limit: i32,
    state: i32,
    is_negative: bool,
    is_zero: bool,
    number_was_valid: bool,
}

fn check_one_character(co: &mut CheckFpCommand, mut c: CheckFpControl, ch: i32) -> bool {
    let mut index: usize = 0;
    let test = [ch as u8];
    let number_is_valid = check_fp_number(&test, 1, &mut c.state, &mut index);
    let character_accepted = index == 1;

    if c.check_state != EXPONENT && is_digit(ch) && ch != 48 {
        c.is_zero = false;
    }

    if c.check_state == START && c.at_start && ch == 45 {
        c.is_negative = true;
    }

    if is_print(ch) {
        co.number[c.cnumber] = ch as u8;
        c.cnumber += 1;
    } else {
        co.number[c.cnumber] = b'<';
        co.number[c.cnumber + 1] = HEXDIGITS[((ch >> 4) & 0xf) as usize];
        co.number[c.cnumber + 2] = HEXDIGITS[(ch & 0xf) as usize];
        co.number[c.cnumber + 3] = b'>';
        c.cnumber += 4;
    }
    co.number[c.cnumber] = 0;

    if co.verbose > 1 {
        let mut m = Msg::new();
        m.b(cstr(&co.number)).s("\n");
        m.emit();
    }

    co.ctimes += 1;
    if co.ctimes == 1000000 {
        if co.verbose == 1 {
            err!(".");
        }
        co.ctimes = 0;
        co.cmillions += 1;
    }

    if !number_is_valid {
        co.cinvalid += 1;
    }
    if !character_accepted {
        co.cnoaccept += 1;
    }

    let num = |co: &CheckFpCommand| cstr(&co.number).to_vec();

    if index != 0 && index != 1 {
        let mut m = Msg::new();
        m.b(&num(co))
            .s(&format!(": read beyond end of string ({})\n", index));
        m.emit();
        return false;
    }

    if fp_is_negative(c.state) != (number_is_valid && !c.is_zero && c.is_negative) {
        let mut m = Msg::new();
        m.b(&num(co)).s(": negative when it is not\n");
        m.emit();
        return false;
    }

    if fp_is_zero(c.state) != (number_is_valid && c.is_zero) {
        let mut m = Msg::new();
        m.b(&num(co)).s(": zero when it is not\n");
        m.emit();
        return false;
    }

    if fp_is_positive(c.state) != (number_is_valid && !c.is_zero && !c.is_negative) {
        let mut m = Msg::new();
        m.b(&num(co)).s(": positive when it is not\n");
        m.emit();
        return false;
    }

    if is_digit(ch) {
        if !character_accepted {
            let mut m = Msg::new();
            m.b(&num(co))
                .s(": digit '")
                .c(ch as u8)
                .s("' not accepted\n");
            m.emit();
            return false;
        }

        if !number_is_valid {
            let mut m = Msg::new();
            m.b(&num(co))
                .s(": saw a digit (")
                .c(ch as u8)
                .s(") but number not valid\n");
            m.emit();
            return false;
        }

        c.cdigits_in_state += 1;
        c.at_start = false;
        c.number_was_valid = true;

        if c.cdigits_in_state < 1 {
            return check_all_characters(co, c);
        } else {
            return check_some_characters(co, c, state_tests(c.check_state));
        }
    } else if ((ch == 43 || ch == 45) && c.check_state != FRACTION && c.at_start)
        || (ch == 46 && c.check_state == START)
        || ((ch == 101 || ch == 69) && c.number_was_valid && c.check_state != EXPONENT)
    {
        if !character_accepted {
            let mut m = Msg::new();
            m.b(&num(co))
                .s(": character '")
                .c(ch as u8)
                .s("' not accepted\n");
            m.emit();
            return false;
        }

        if number_is_valid && (c.check_state != START || ch != 46) {
            let mut m = Msg::new();
            m.b(&num(co))
                .s(": saw a non-digit (")
                .c(ch as u8)
                .s(") but number valid\n");
            m.emit();
            return false;
        }

        c.number_was_valid = number_is_valid;

        if c.check_state == START && ch == 46 {
            c.check_state = FRACTION;
            c.at_start = !number_is_valid;
            c.cdigits_in_state = 0;
            c.limit = co.limit;
            return check_all_characters(co, c);
        } else if c.check_state < EXPONENT && (ch == 101 || ch == 69) {
            c.check_state = EXPONENT;
            c.at_start = true;
            c.cdigits_in_state = 0;
            c.limit = co.limit;
            return check_all_characters(co, c);
        } else {
            if ch != 45 && ch != 43 {
                err!("checkfp: internal error (1)\n");
                return false;
            }
            c.at_start = false;
            return check_all_characters(co, c);
        }
    } else {
        if character_accepted {
            let mut m = Msg::new();
            m.b(&num(co))
                .s(": character '")
                .c(ch as u8)
                .s(&format!("' [0x{:02x}] accepted\n", ch));
            m.emit();
            return false;
        }

        if number_is_valid != c.number_was_valid {
            let mut m = Msg::new();
            m.b(&num(co))
                .s(": character '")
                .c(ch as u8)
                .s(&format!("' [0x{:02x}] changed number validity\n", ch));
            m.emit();
            return false;
        }
    }

    true
}

fn check_all_characters(co: &mut CheckFpCommand, c: CheckFpControl) -> bool {
    if c.cnumber + 4 < co.number.len() {
        for ch in 0..256 {
            if !check_one_character(co, c, ch) {
                return false;
            }
        }
    }
    true
}

fn check_some_characters(co: &mut CheckFpCommand, mut c: CheckFpControl, tests: &[u8]) -> bool {
    c.limit -= 1;

    if c.cnumber + 4 < co.number.len() && c.limit >= 0 {
        if c.limit > 0 {
            for &t in tests {
                if !check_one_character(co, c, t as i32) {
                    return false;
                }
            }
        } else {
            return check_all_characters(co, c);
        }
    }
    true
}

fn validation_checkfp(g: &Globals, _count: i32, args: &[String]) -> i32 {
    let mut command = CheckFpCommand {
        number: [0; 1024],
        limit: 3,
        verbose: g.verbose,
        ctimes: 0,
        cmillions: 0,
        cinvalid: 0,
        cnoaccept: 0,
    };

    let mut i = 0;
    while i < args.len() {
        let remaining = args.len() - i - 1;
        if remaining > 0 && args[i] == "-l" {
            i += 1;
            command.limit = c_atoi(&args[i]);
        } else {
            err!("unknown argument {}\n", args[i]);
            return 1;
        }
        i += 1;
    }

    let control = CheckFpControl {
        cnumber: 0,
        check_state: START,
        at_start: true,
        cdigits_in_state: 0,
        limit: command.limit,
        state: 0,
        is_negative: false,
        is_zero: true,
        number_was_valid: false,
    };

    let result = check_all_characters(&mut command, control);

    out!(
        "checkfp: {}: checked {},{:03},{:03},{:03} strings ({} invalid)\n",
        if result { "pass" } else { "FAIL" },
        command.cmillions / 1000,
        command.cmillions % 1000,
        command.ctimes / 1000,
        command.ctimes % 1000,
        command.cinvalid
    );

    // C: `return result;` (1 for a pass)
    result as i32
}

// ---------------------------------------------------------------------------------------------------------------------
// muldiv

/// The old `png_64bit_product`: the high and low 32 bit halves of the product of two non-negative values.
fn png_64bit_product(v1: i64, v2: i64) -> (u64, u64) {
    let p = (v1 as u64).wrapping_mul(v2 as u64);
    (p >> 32, p & 0xffffffff)
}

fn validation_muldiv(g: &Globals, args: &[String], count: i32) -> i32 {
    if let Some(a) = args.first() {
        err!("unknown argument {}\n", a);
        return 1;
    }

    let mut rng = Rand::new();
    let mut tested = 0;
    let mut overflow = 0;
    let mut error = 0;
    let mut error64 = 0;
    let mut passed = 0;
    let mut randbits = 0;

    let mut randbuffer: u32 = RAND_MAX;
    while randbuffer != 0 {
        randbits += 1;
        randbuffer >>= 1;
    }
    out!(
        "Using random number generator that makes {} bits\n",
        randbits
    );
    let mut div: i32 = 0;
    while div < 32 {
        randbuffer = (randbuffer << randbits) ^ rng.next();
        div += randbits;
    }

    let mut a: i32 = 0;
    let mut times: i32 = 0;
    div = 0;
    let mut count = count;
    loop {
        let (hi, lo);
        {
            let mut n = false;
            let u1: i64 = if a < 0 {
                n = true;
                -(a as i64)
            } else {
                a as i64
            };
            let u2: i64 = if times < 0 {
                n = !n;
                -(times as i64)
            } else {
                times as i64
            };
            let (mut h, mut l) = png_64bit_product(u1, u2);
            if n {
                l = (!l).wrapping_add(1) & 0xffffffff;
                h = !h;
                if l == 0 {
                    h = h.wrapping_add(1);
                }
            }
            hi = h;
            lo = l;
        }

        let mut fp: i64 = a as i64;
        fp = fp.wrapping_mul(times as i64);
        if ((fp & 0xffffffff) as u64) != lo || (((fp >> 32) & 0xffffffff) as u64) != hi {
            err!(
                "png_64bit_product {} * {} -> {:x}|{:08x} not {:x}\n",
                a,
                times,
                hi,
                lo,
                fp as u64
            );
            error64 += 1;
        }

        let ok;
        let mut fpround: i64;
        if div != 0 {
            if (fp < 0) != (div < 0) {
                fp -= (div / 2) as i64;
            } else {
                fp += (div / 2) as i64;
            }
            fp /= div as i64;
            fpround = fp;
            ok = (-1 - 0x7fffffffi64..=0x7fffffff).contains(&fpround);
            if !ok {
                overflow += 1;
            }
        } else {
            ok = false;
            overflow += 1;
            fpround = fp;
        }
        let _ = &mut fpround;

        if g.verbose != 0 {
            err!(
                "TEST {} * {} / {} -> {} ({})\n",
                a,
                times,
                div,
                fp,
                if ok { "ok" } else { "overflow" }
            );
        }

        tested += 1;
        let res = muldiv(a, times, div);
        if res.is_some() != ok {
            error += 1;
            if ok {
                err!(
                    "{} * {} / {} -> overflow (expected {})\n",
                    a,
                    times,
                    div,
                    fp
                );
            } else {
                err!(
                    "{} * {} / {} -> {} (expected overflow {})\n",
                    a,
                    times,
                    div,
                    res.unwrap_or(0),
                    fp
                );
            }
        } else if ok && res.map(|r| r as i64) != Some(fpround) {
            error += 1;
            err!(
                "{} * {} / {} -> {} not {}\n",
                a,
                times,
                div,
                res.unwrap_or(0),
                fp
            );
        } else {
            passed += 1;
        }

        // CRUDE
        a = a.wrapping_add(times);
        times = times.wrapping_add(div);
        div = randbuffer as i32;
        randbuffer = (randbuffer << randbits) ^ rng.next();

        count -= 1;
        if count <= 0 {
            break;
        }
    }

    out!(
        "{} tests including {} overflows, {} passed, {} failed ({} 64-bit errors)\n",
        tested,
        overflow,
        passed,
        error,
        error64
    );
    0
}

// ---------------------------------------------------------------------------------------------------------------------
// gamma

const LN2: f64 = 0.000_010_576_586_617_430_806;
const L2INV: f64 = 94_548.462_199_699_1;

fn png_log8bit(x: u32) -> u32 {
    if x > 0 {
        return (0.5 - (x as f64 / 255.0).ln() * L2INV).floor() as u32;
    }
    0xffffffff
}

fn png_log16bit(x: u32) -> u32 {
    if x > 0 {
        return (0.5 - (x as f64 / 65535.0).ln() * L2INV).floor() as u32;
    }
    0xffffffff
}

fn png_exp(x: u32) -> u32 {
    (0.5 + (x as f64 * -LN2).exp() * 4294967295.0f64).floor() as u32
}

fn png_exp8bit(log: u32) -> u8 {
    (0.5 + (log as f64 * -LN2).exp() * 255.0).floor() as u8
}

fn png_exp16bit(log: u32) -> u16 {
    (0.5 + (log as f64 * -LN2).exp() * 65535.0).floor() as u16
}

fn validation_gamma(args: &[String]) -> i32 {
    let gamma = [
        2.2,
        1.8,
        1.52,
        1.45,
        1.0,
        1.0 / 1.45,
        1.0 / 1.52,
        1.0 / 1.8,
        1.0 / 2.2,
    ];
    let mut silent = false;
    let mut onlygamma = false;

    for a in args {
        if a == "-s" {
            silent = true;
        } else if a == "-g" {
            onlygamma = true;
        } else {
            err!("unknown argument {}\n", a);
            return 1;
        }
    }

    let ln2 = 2f64.ln();
    if !onlygamma {
        let mut maxerr = 0.0f64;
        for i in 0..256u32 {
            let correct = -(i as f64 / 255.0).ln() / ln2 * 65536.0;
            let error = png_log8bit(i) as f64 - correct;

            if i != 0 && error.abs() > maxerr {
                maxerr = error.abs();
            }

            if (i == 0 && png_log8bit(i) != 0xffffffff)
                || (i != 0 && png_log8bit(i) as f64 != (correct + 0.5).floor())
            {
                err!(
                    "8-bit log error: {}: got {}, expected {:.6}\n",
                    i,
                    png_log8bit(i),
                    correct
                );
            }
        }

        if !silent {
            out!("maximum 8-bit log error = {:.6}\n", maxerr);
        }

        maxerr = 0.0;
        for i in 0..65536u32 {
            let correct = -(i as f64 / 65535.0).ln() / ln2 * 65536.0;
            let error = png_log16bit(i) as f64 - correct;

            if i != 0 && error.abs() > maxerr {
                maxerr = error.abs();
            }

            if ((i == 0 && png_log16bit(i) != 0xffffffff)
                || (i != 0 && png_log16bit(i) as f64 != (correct + 0.5).floor()))
                && error > 0.68
            {
                err!(
                    "16-bit log error: {}: got {}, expected {:.6} error: {:.6}\n",
                    i,
                    png_log16bit(i),
                    correct,
                    error
                );
            }
        }

        if !silent {
            out!("maximum 16-bit log error = {:.6}\n", maxerr);
        }

        maxerr = 0.0;
        for i in 0..=0xfffffu32 {
            let correct = (-(i as f64) / 65536.0 * ln2).exp() * (65536.0 * 65536.0);
            let error = png_exp(i) as f64 - correct;

            if error.abs() > maxerr {
                maxerr = error.abs();
            }
            if error.abs() > 1883.0 {
                err!(
                    "32-bit exp error: {}: got {}, expected {:.6} error: {:.6}\n",
                    i,
                    png_exp(i),
                    correct,
                    error
                );
            }
        }

        if !silent {
            out!("maximum 32-bit exp error = {:.6}\n", maxerr);
        }

        maxerr = 0.0;
        for i in 0..=0xfffffu32 {
            let correct = (-(i as f64) / 65536.0 * ln2).exp() * 255.0;
            let error = png_exp8bit(i) as f64 - correct;

            if error.abs() > maxerr {
                maxerr = error.abs();
            }
            if error.abs() > 0.50002 {
                err!(
                    "8-bit exp error: {}: got {}, expected {:.6} error: {:.6}\n",
                    i,
                    png_exp8bit(i),
                    correct,
                    error
                );
            }
        }

        if !silent {
            out!("maximum 8-bit exp error = {:.6}\n", maxerr);
        }

        maxerr = 0.0;
        for i in 0..=0xfffffu32 {
            let correct = (-(i as f64) / 65536.0 * ln2).exp() * 65535.0;
            let error = png_exp16bit(i) as f64 - correct;

            if error.abs() > maxerr {
                maxerr = error.abs();
            }
            if error.abs() > 0.524 {
                err!(
                    "16-bit exp error: {}: got {}, expected {:.6} error: {:.6}\n",
                    i,
                    png_exp16bit(i),
                    correct,
                    error
                );
            }
        }

        if !silent {
            out!("maximum 16-bit exp error = {:.6}\n", maxerr);
        }
    }

    for g in gamma.iter() {
        let g = *g;
        let gfp = (g * PNG_FP_1 as f64 + 0.5).floor() as i32;

        if !silent {
            out!("Test gamma {:.6}\n", g);
        }

        let mut maxerr = 0.0f64;
        for j in 0..256u32 {
            let correct = (j as f64 / 255.0).powf(g) * 255.0;
            let o = gamma_8bit_correct(j, gfp);
            let error = o as f64 - correct;

            if error.abs() > maxerr {
                maxerr = error.abs();
            }
            if o as f64 != (correct + 0.5).floor() {
                err!(
                    "8bit {} ^ {:.6}: got {} expected {:.6} error {:.6}\n",
                    j,
                    g,
                    o,
                    correct,
                    error
                );
            }
        }

        if !silent {
            out!("gamma {:.6}: maximum 8-bit error {:.6}\n", g, maxerr);
        }

        maxerr = 0.0;
        for j in 0..65536u32 {
            let correct = (j as f64 / 65535.0).powf(g) * 65535.0;
            let o = gamma_16bit_correct(j, gfp);
            let error = o as f64 - correct;

            if error.abs() > maxerr {
                maxerr = error.abs();
            }
            if error.abs() > 1.62 {
                err!(
                    "16bit {} ^ {:.6}: got {} expected {:.6} error {:.6}\n",
                    j,
                    g,
                    o,
                    correct,
                    error
                );
            }
        }

        if !silent {
            out!("gamma {:.6}: maximum 16-bit error {:.6}\n", g, maxerr);
        }
    }

    0
}

// ---------------------------------------------------------------------------------------------------------------------

const COUNT: i32 = 1000000000;

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let mut g = Globals { verbose: 0 };
    let mut count = COUNT;

    let mut a = 1usize; // index of argv[1] in the C code
    while argv.len() - a > 0 {
        let remaining = argv.len() - a; // C: argc - 1 + 1 == argc
        if remaining > 1 && argv[a] == "-c" {
            count = c_atoi(&argv[a + 1]);
            a += 2;
        } else if argv[a] == "-v" {
            g.verbose += 1;
            a += 1;
        } else {
            break;
        }
    }

    let rest = &argv[a..];
    if count > 0 && !rest.is_empty() {
        let code = match rest[0].as_str() {
            "ascii" => Some(validation_ascii_to_fp(&g, count, &rest[1..])),
            "checkfp" => Some(validation_checkfp(&g, count, &rest[1..])),
            "muldiv" => Some(validation_muldiv(&g, &rest[1..], count)),
            "gamma" => Some(validation_gamma(&rest[1..])),
            _ => None,
        };
        if let Some(code) = code {
            exit(code);
        }
    }

    err!("usage: tarith [-v] [-c count] {{ascii,muldiv,gamma}} [args]\n");
    err!(" arguments: ascii [-a (all results)] [-e error%]\n");
    err!("            checkfp [-l max-number-chars]\n");
    err!("            muldiv\n");
    err!("            gamma -s (silent) -g (only gamma; no log)\n");
    exit(1);
}
