//! `main` of pngvalid: command line parsing, the interlace macro validation and the test driver.
// C: pngvalid.c (INTERLACE MACRO VALIDATION .. main)

use super::gamma::perform_gamma_test;
use super::images::*;
use super::standard::*;
use super::transform::*;
use super::*;
use crate::common::{self, exit};
use crate::{err, out};

#[rustfmt::skip]
const ADAM7: [[u8; 8]; 8] = [
    [1, 6, 4, 6, 2, 6, 4, 6],
    [7, 7, 7, 7, 7, 7, 7, 7],
    [5, 6, 5, 6, 5, 6, 5, 6],
    [7, 7, 7, 7, 7, 7, 7, 7],
    [3, 6, 4, 6, 3, 6, 4, 6],
    [7, 7, 7, 7, 7, 7, 7, 7],
    [5, 6, 5, 6, 5, 6, 5, 6],
    [7, 7, 7, 7, 7, 7, 7, 7],
];

// C: pngvalid.c:png_pass_start_row (the table based reference implementation)
fn ref_pass_start_row(pass: i32) -> u32 {
    let pass = pass + 1;
    for y in 0..8 {
        for x in 0..8 {
            if ADAM7[y][x] as i32 == pass {
                return y as u32;
            }
        }
    }
    0xf
}

fn ref_pass_start_col(pass: i32) -> u32 {
    let pass = pass + 1;
    for x in 0..8 {
        for y in 0..8 {
            if ADAM7[y][x] as i32 == pass {
                return x as u32;
            }
        }
    }
    0xf
}

fn ref_pass_shift(pass: i32, rows: bool) -> i32 {
    let mut base = -1i32;
    let mut inc = 8i32;
    let pass = pass + 1;
    for a in 0..8i32 {
        for b in 0..8i32 {
            let (y, x) = if rows { (a, b) } else { (b, a) };
            if ADAM7[y as usize][x as usize] as i32 == pass {
                if base == -1 {
                    base = a;
                } else if base == a {
                } else if inc == a - base {
                    base = a;
                } else if inc == 8 {
                    inc = a - base;
                    base = a;
                } else if inc != a - base {
                    return 0xff;
                }
            }
        }
    }
    if base == -1 {
        return 0xfe;
    }
    match inc {
        1 if !rows => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => (inc << 8) + 0xfd,
    }
}

fn ref_row_from_pass_row(y: u32, pass: i32) -> u32 {
    match pass {
        0 | 1 => y.wrapping_mul(8) + if pass == 0 { 0 } else { 0 },
        2 => y.wrapping_mul(8).wrapping_add(4),
        3 => y.wrapping_mul(4),
        4 => y.wrapping_mul(4).wrapping_add(2),
        5 => y.wrapping_mul(2),
        6 => y.wrapping_mul(2).wrapping_add(1),
        _ => 0xff,
    }
}

fn ref_col_from_pass_col(x: u32, pass: i32) -> u32 {
    match pass {
        0 => x.wrapping_mul(8),
        1 => x.wrapping_mul(8).wrapping_add(4),
        2 => x.wrapping_mul(4),
        3 => x.wrapping_mul(4).wrapping_add(2),
        4 => x.wrapping_mul(2),
        5 => x.wrapping_mul(2).wrapping_add(1),
        6 => x,
        _ => 0xff,
    }
}

fn ref_row_in_interlace_pass(y: u32, pass: i32) -> u32 {
    let y = (y & 7) as usize;
    let pass = pass + 1;
    (0..8).any(|x| ADAM7[y][x] as i32 == pass) as u32
}

fn ref_col_in_interlace_pass(x: u32, pass: i32) -> u32 {
    let x = (x & 7) as usize;
    let pass = pass + 1;
    (0..8).any(|y| ADAM7[y][x] as i32 == pass) as u32
}

fn ref_pass_rows(height: u32, pass: i32) -> u32 {
    let tiles = height >> 3;
    let mut rows = 0;
    let height = height & 7;
    let pass = pass + 1;
    for y in 0..8usize {
        for x in 0..8usize {
            if ADAM7[y][x] as i32 == pass {
                rows += tiles;
                if (y as u32) < height {
                    rows += 1;
                }
                break;
            }
        }
    }
    rows
}

fn ref_pass_cols(width: u32, pass: i32) -> u32 {
    let tiles = width >> 3;
    let mut cols = 0;
    let width = width & 7;
    let pass = pass + 1;
    for x in 0..8usize {
        for y in 0..8usize {
            if ADAM7[y][x] as i32 == pass {
                cols += tiles;
                if (x as u32) < width {
                    cols += 1;
                }
                break;
            }
        }
    }
    cols
}

/// The png.h macros with C's wrapping unsigned arithmetic.
fn m_pass_rows(height: u32, pass: u32) -> u32 {
    height.wrapping_add((1u32 << png_pass_row_shift(pass)) - 1 - png_pass_start_row(pass))
        >> png_pass_row_shift(pass)
}

fn m_pass_cols(width: u32, pass: u32) -> u32 {
    width.wrapping_add((1u32 << png_pass_col_shift(pass)) - 1 - png_pass_start_col(pass))
        >> png_pass_col_shift(pass)
}

fn fail99(what: &str, v: Option<u32>, pass: i32, m: u32, f: u32) -> ! {
    match v {
        Some(v) => err!("{}({}, {}) = {} != {:x}\n", what, v, pass, m, f),
        None => err!("{}({}) = {} != {:x}\n", what, pass, m, f),
    }
    exit(99)
}

/// `perform_interlace_macro_validation`
// C: pngvalid.c:perform_interlace_macro_validation
pub fn perform_interlace_macro_validation() {
    for pass in 0..7i32 {
        let up = pass as u32;
        let (m, f) = (png_pass_start_row(up), ref_pass_start_row(pass));
        if m != f {
            fail99("PNG_PASS_START_ROW", None, pass, m, f);
        }
        let (m, f) = (png_pass_start_col(up), ref_pass_start_col(pass));
        if m != f {
            fail99("PNG_PASS_START_COL", None, pass, m, f);
        }
        let (m, f) = (png_pass_row_shift(up), ref_pass_shift(pass, true) as u32);
        if m != f {
            fail99("PNG_PASS_ROW_SHIFT", None, pass, m, f);
        }
        let (m, f) = (png_pass_col_shift(up), ref_pass_shift(pass, false) as u32);
        if m != f {
            fail99("PNG_PASS_COL_SHIFT", None, pass, m, f);
        }

        let mut v: u32 = 0;
        loop {
            if v < ref_pass_rows(0xFFFFFFFF, pass) {
                let m = (v << png_pass_row_shift(up)).wrapping_add(png_pass_start_row(up));
                let f = ref_row_from_pass_row(v, pass);
                if m != f {
                    fail99("PNG_ROW_FROM_PASS_ROW", Some(v), pass, m, f);
                }
            }
            if v < ref_pass_cols(0xFFFFFFFF, pass) {
                let m = (v << png_pass_col_shift(up)).wrapping_add(png_pass_start_col(up));
                let f = ref_col_from_pass_col(v, pass);
                if m != f {
                    fail99("PNG_COL_FROM_PASS_COL", Some(v), pass, m, f);
                }
            }
            let m = common::png_row_in_interlace_pass(v, up) as u32;
            let f = ref_row_in_interlace_pass(v, pass);
            if m != f {
                fail99("PNG_ROW_IN_INTERLACE_PASS", Some(v), pass, m, f);
            }
            let m = common::png_col_in_interlace_pass(v, up) as u32;
            let f = ref_col_in_interlace_pass(v, pass);
            if m != f {
                fail99("PNG_COL_IN_INTERLACE_PASS", Some(v), pass, m, f);
            }

            v += 1;
            let (m, f) = (m_pass_rows(v, up), ref_pass_rows(v, pass));
            if m != f {
                fail99("PNG_PASS_ROWS", Some(v), pass, m, f);
            }
            let (m, f) = (m_pass_cols(v, up), ref_pass_cols(v, pass));
            if m != f {
                fail99("PNG_PASS_COLS", Some(v), pass, m, f);
            }

            if v > 1024 {
                if v == 0x7fffffff {
                    break;
                }
                v = (v << 1) ^ v;
                if v >= 0x7fffffff {
                    v = 0x7fffffff - 1;
                }
            }
        }
    }
}

macro_rules! enc {
    ($g:expr, [$rx:expr, $ry:expr, $rz:expr], [$gx:expr, $gy:expr, $gz:expr], [$bx:expr, $by:expr, $bz:expr]) => {
        ColorEncoding {
            gamma: $g,
            red: CieColor {
                x: $rx,
                y: $ry,
                z: $rz,
            },
            green: CieColor {
                x: $gx,
                y: $gy,
                z: $gz,
            },
            blue: CieColor {
                x: $bx,
                y: $by,
                z: $bz,
            },
        }
    };
}

/// `test_encodings[]`: the first entry must be sRGB.
// C: pngvalid.c:test_encodings
pub fn test_encodings() -> Vec<ColorEncoding> {
    vec![
        enc!(
            1.0 / 2.2,
            [0.412390799265959, 0.212639005871510, 0.019330818715592],
            [0.357584339383878, 0.715168678767756, 0.119194779794626],
            [0.180480788401834, 0.072192315360734, 0.950532152249660]
        ),
        enc!(
            1.0 / 1.6,
            [0.797760489672303, 0.288071128229293, 0.000000000000000],
            [0.135185837175740, 0.711843217810102, 0.000000000000000],
            [0.031349349581525, 0.000085653960605, 0.825104602510460]
        ),
        enc!(
            1.0 / (2.0 + 51.0 / 256.0),
            [0.576669042910131, 0.297344975250536, 0.027031361386412],
            [0.185558237906546, 0.627363566255466, 0.070688852535827],
            [0.188228646234995, 0.075291458493998, 0.991337536837639]
        ),
        enc!(
            1.0 / (2.0 + 51.0 / 256.0),
            [0.716500716779386, 0.258728243040113, 0.000000000000000],
            [0.101020574397477, 0.724682314948566, 0.051211818965388],
            [0.146774385252705, 0.016589442011321, 0.773892783545073]
        ),
        enc!(
            1.45 / 2.2,
            [0.716500716779386, 0.000000000000000, 0.000000000000000],
            [0.101020574397477, 1.000000000000000, 0.051211818965388],
            [0.146774385252705, 0.000000000000000, 0.773892783545073]
        ),
    ]
}

/// C `atoi`
pub fn c_atoi(s: &str) -> i32 {
    let t = s.trim_start();
    let mut end = 0;
    for (i, c) in t.char_indices() {
        if (i == 0 && (c == '-' || c == '+')) || c.is_ascii_digit() {
            end = i + 1;
        } else {
            break;
        }
    }
    t[..end].parse::<i64>().unwrap_or(0) as i32
}

/// C `atof`: the longest prefix that parses as a number, else 0.
pub fn c_atof(s: &str) -> f64 {
    let t = s.trim_start();
    let mut best = 0.0;
    for end in (1..=t.len()).rev() {
        if !t.is_char_boundary(end) {
            continue;
        }
        if let Ok(v) = t[..end].parse::<f64>() {
            best = v;
            break;
        }
    }
    best
}

/// `main`
// C: pngvalid.c:main
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut summary = true;
    let mut memstats = false;
    let mut touch: Option<String> = None;
    let gammas = vec![2.2, 1.0, 2.2 / 1.45, 1.8, 1.5, 2.4, 2.5, 2.62, 2.9];

    let mut command = String::from("pngvalid");

    let pm = Pm::new();
    {
        let mut m = pm.m();
        let _ = store_ensure_image(
            &mut m.this,
            false,
            2,
            TRANSFORM_ROWMAX,
            TRANSFORM_HEIGHTMAX as u32,
        );
        m.this.treat_warnings_as_errors = true;
        m.assume_16_bit_calculations = false;
        m.calculations_use_input_precision = true;
        m.gammas = gammas;
        m.ngamma_tests = 0;
        m.test_trns = true;
        m.test_lbg = true;
        m.test_lbg_gamma_threshold = true;
        m.test_lbg_gamma_transform = true;
        m.test_lbg_gamma_sbit = true;
        m.test_lbg_gamma_composition = false;
        m.encodings = test_encodings();
        m.sbitlow = 8;
        m.use_input_precision_16to8 = true;
        m.use_input_precision_sbit = true;
        m.maxout8 = 0.1;
        m.maxabs8 = 0.00005;
        m.maxcalc8 = 1.0 / 255.0;
        m.maxpc8 = 0.499;
        m.maxout16 = 0.499;
        m.maxabs16 = 0.00005;
        m.maxcalc16 = 1.0 / 65535.0;
        m.maxcalc_g = 1.0 / ((1u32 << PNG_MAX_GAMMA_8) - 1) as f64;
        m.maxpc16 = 0.005;
    }

    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        let remaining = args.len() - i - 1; // C: argc - 1 after the decrement
        command.push(' ');
        command.push_str(a);
        let mut catmore = false;
        let mut pending: Option<(bool, String)> = None;
        let mut m = pm.m();

        if a == "-v" {
            m.this.verbose = true;
        } else if a == "-l" {
            m.log = true;
        } else if a == "-q" {
            summary = false;
            m.this.verbose = false;
            m.log = false;
        } else if a == "-w" || a == "--strict" {
            m.this.treat_warnings_as_errors = true;
        } else if a == "--nostrict" {
            m.this.treat_warnings_as_errors = false;
        } else if a == "--speed" {
            m.this.speed = true;
            m.ngamma_tests = m.ngammas();
            m.test_standard = false;
            summary = false;
        } else if a == "--memory" {
            memstats = true;
        } else if a == "--size" {
            m.test_size = true;
        } else if a == "--nosize" {
            m.test_size = false;
        } else if a == "--standard" {
            m.test_standard = true;
        } else if a == "--nostandard" {
            m.test_standard = false;
        } else if a == "--transform" {
            m.test_transform = true;
        } else if a == "--notransform" {
            m.test_transform = false;
        } else if a.starts_with("--transform-disable=") {
            m.test_transform = true;
            pending = Some((false, a[20..].to_string()));
        } else if a.starts_with("--transform-enable=") {
            m.test_transform = true;
            pending = Some((true, a[19..].to_string()));
        } else if a == "--gamma" {
            m.ngamma_tests = 2;
            m.test_gamma_threshold = true;
            m.test_gamma_transform = true;
            m.test_gamma_sbit = true;
            m.test_gamma_scale16 = true;
            m.test_gamma_background = true;
            m.test_gamma_alpha_mode = true;
        } else if a == "--nogamma" {
            m.ngamma_tests = 0;
        } else if a == "--gamma-threshold" {
            m.ngamma_tests = 2;
            m.test_gamma_threshold = true;
        } else if a == "--nogamma-threshold" {
            m.test_gamma_threshold = false;
        } else if a == "--gamma-transform" {
            m.ngamma_tests = 2;
            m.test_gamma_transform = true;
        } else if a == "--nogamma-transform" {
            m.test_gamma_transform = false;
        } else if a == "--gamma-sbit" {
            m.ngamma_tests = 2;
            m.test_gamma_sbit = true;
        } else if a == "--nogamma-sbit" {
            m.test_gamma_sbit = false;
        } else if a == "--gamma-16-to-8" {
            m.ngamma_tests = 2;
            m.test_gamma_scale16 = true;
        } else if a == "--nogamma-16-to-8" {
            m.test_gamma_scale16 = false;
        } else if a == "--gamma-background" {
            m.ngamma_tests = 2;
            m.test_gamma_background = true;
        } else if a == "--nogamma-background" {
            m.test_gamma_background = false;
        } else if a == "--gamma-alpha-mode" {
            m.ngamma_tests = 2;
            m.test_gamma_alpha_mode = true;
        } else if a == "--nogamma-alpha-mode" {
            m.test_gamma_alpha_mode = false;
        } else if a == "--expand16" {
            m.test_gamma_expand16 = true;
        } else if a == "--noexpand16" {
            m.test_gamma_expand16 = false;
        } else if a == "--low-depth-gray" {
            m.test_lbg = true;
            m.test_lbg_gamma_threshold = true;
            m.test_lbg_gamma_transform = true;
            m.test_lbg_gamma_sbit = true;
            m.test_lbg_gamma_composition = true;
        } else if a == "--nolow-depth-gray" {
            m.test_lbg = false;
            m.test_lbg_gamma_threshold = false;
            m.test_lbg_gamma_transform = false;
            m.test_lbg_gamma_sbit = false;
            m.test_lbg_gamma_composition = false;
        } else if a == "--tRNS" {
            m.test_trns = true;
        } else if a == "--notRNS" {
            m.test_trns = false;
        } else if a == "--more-gammas" {
            m.ngamma_tests = 3;
        } else if a == "--all-gammas" {
            m.ngamma_tests = m.ngammas();
        } else if a == "--progressive-read" {
            m.this.progressive = true;
        } else if a == "--use-update-info" {
            m.use_update_info += 1;
        } else if a == "--interlace" {
            m.interlace_type = PNG_INTERLACE_ADAM7;
        } else if a == "--use-input-precision" {
            m.use_input_precision = true;
        } else if a == "--use-calculation-precision" {
            m.use_input_precision = false;
        } else if a == "--calculations-use-input-precision" {
            m.calculations_use_input_precision = true;
        } else if a == "--assume-16-bit-calculations" {
            m.assume_16_bit_calculations = true;
        } else if a == "--calculations-follow-bit-depth" {
            m.calculations_use_input_precision = false;
            m.assume_16_bit_calculations = false;
        } else if a == "--exhaustive" {
            m.test_exhaustive = true;
        } else if remaining >= 1 && a == "--sbitlow" {
            i += 1;
            m.sbitlow = c_atoi(&args[i]) as u8;
            catmore = true;
        } else if remaining >= 1 && a == "--touch" {
            i += 1;
            touch = Some(args[i].clone());
            catmore = true;
        } else if remaining >= 1 && a.starts_with("--max") {
            let which = &a[5..];
            let val = |i: &mut usize| {
                *i += 1;
                c_atof(&args[*i])
            };
            match which {
                "abs8" => m.maxabs8 = val(&mut i),
                "abs16" => m.maxabs16 = val(&mut i),
                "calc8" => m.maxcalc8 = val(&mut i),
                "calc16" => m.maxcalc16 = val(&mut i),
                "out8" => m.maxout8 = val(&mut i),
                "out16" => m.maxout16 = val(&mut i),
                "pc8" => m.maxpc8 = val(&mut i),
                "pc16" => m.maxpc16 = val(&mut i),
                _ => {
                    err!("pngvalid: {}: unknown 'max' option\n", a);
                    exit(99);
                }
            }
            catmore = true;
        } else if remaining >= 1 && a == "--log8" {
            i += 1;
            m.log8 = c_atof(&args[i]);
            catmore = true;
        } else if remaining >= 1 && a == "--log16" {
            i += 1;
            m.log16 = c_atof(&args[i]);
            catmore = true;
        } else if let Some(arg) = a.strip_prefix("--option=") {
            let (option, rest) = if let Some(r) = arg.strip_prefix("max-inflate-window:") {
                (PNG_MAXIMUM_INFLATE_WINDOW as u8, r)
            } else {
                err!("pngvalid: {}: {}: unknown option\n", a, arg);
                exit(99);
            };
            let setting = if rest == "off" {
                PNG_OPTION_OFF as u8
            } else if rest == "on" {
                PNG_OPTION_ON as u8
            } else {
                err!(
                    "pngvalid: {}: {}: unknown setting (use 'on' or 'off')\n",
                    a,
                    rest
                );
                exit(99);
            };
            m.this.options.push((option, setting));
        } else {
            err!("pngvalid: {}: unknown argument\n", a);
            exit(99);
        }
        drop(m);
        if let Some((enable, name)) = pending {
            if enable {
                transform_enable(&name);
            } else {
                transform_disable(&name);
            }
        }

        if catmore {
            command.push(' ');
            command.push_str(&args[i]);
        }
        i += 1;
    }
    let command = trunc(command, 1024);

    {
        let mut m = pm.m();
        if !m.test_standard && !m.test_size && !m.test_transform && m.ngamma_tests == 0 {
            m.test_standard = true;
            m.test_size = true;
            m.test_transform = true;
            m.ngamma_tests = 2;
        }
        if m.ngamma_tests > 0
            && !m.test_gamma_threshold
            && !m.test_gamma_transform
            && !m.test_gamma_sbit
            && !m.test_gamma_scale16
            && !m.test_gamma_background
            && !m.test_gamma_alpha_mode
        {
            m.test_gamma_threshold = true;
            m.test_gamma_transform = true;
            m.test_gamma_sbit = true;
            m.test_gamma_scale16 = true;
            m.test_gamma_background = true;
            m.test_gamma_alpha_mode = true;
        } else if m.ngamma_tests == 0 {
            m.test_gamma_threshold = false;
            m.test_gamma_transform = false;
            m.test_gamma_sbit = false;
            m.test_gamma_scale16 = false;
            m.test_gamma_background = false;
            m.test_gamma_alpha_mode = false;
        }
    }

    make_transform_images(&pm);

    let (test_standard, test_size, test_transform, ngamma_tests) = {
        let m = pm.r();
        (
            m.test_standard,
            m.test_size,
            m.test_transform,
            m.ngamma_tests,
        )
    };
    if test_standard {
        perform_interlace_macro_validation();
        perform_formatting_test(&pm);
        perform_standard_test(&pm);
        perform_error_test(&pm);
    }
    if test_size {
        make_size_images(&pm);
        perform_size_test(&pm);
    }
    if test_transform {
        perform_transform_test(&pm);
    }
    if ngamma_tests > 0 {
        perform_gamma_test(&pm, summary);
    }

    let failed = |pm: &Pm| {
        let m = pm.r();
        m.this.nerrors != 0 || (m.this.treat_warnings_as_errors && m.this.nwarnings != 0)
    };

    if summary {
        out!(
            "{}: {} (floating point arithmetic)\n",
            if failed(&pm) { "FAIL" } else { "PASS" },
            command
        );
    }

    if memstats {
        // DEVIATION: libpng's allocations cannot be intercepted, so the pool statistics are zero.
        out!(
            "Allocated memory statistics (in bytes):\n\tread  {} maximum single, {} peak, {} total\n\twrite {} maximum single, {} peak, {} total\n",
            0, 0, 0, 0, 0, 0
        );
    }

    store_delete(&pm);

    if failed(&pm) {
        let (verbose, error, ne, nw) = {
            let m = pm.r();
            (
                m.this.verbose,
                m.this.error.clone(),
                m.this.nerrors,
                m.this.nwarnings,
            )
        };
        if !verbose {
            err!("pngvalid: {}\n", error);
        }
        err!("pngvalid: {} errors, {} warnings\n", ne, nw);
        exit(1);
    }

    if let Some(t) = touch {
        match std::fs::write(&t, b"PNG validation succeeded\n") {
            Ok(()) => {}
            Err(_) => {
                err!("{}: open failed\n", t);
                exit(1);
            }
        }
    }
    0
}
