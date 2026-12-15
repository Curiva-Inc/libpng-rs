//! Port of `contrib/tools/makesRGB.c`: build the sRGB-to-linear and linear-to-sRGB conversion tables used by
//! `pngpriv.h`, calculate the error of the 8-bit encode approximation and print it plus the tables.
// C: contrib/tools/makesRGB.c
#![forbid(unsafe_code)]
#![allow(non_snake_case)]

use png_tools::cutil::*;
use png_tools::srgb::{linear_from_srgb, srgb_from_linear};

const MAX_INPUT: u32 = 255 * 65535;

struct Tables {
    table: [u16; 256],
    base: [u16; 512],
    delta: [u8; 512],
}

impl Tables {
    /// `PNG_sRGB_FROM_LINEAR` of pngpriv.h applied to the local tables.
    // C: pngpriv.h:PNG_sRGB_FROM_LINEAR
    fn encode(&self, linear: u32) -> u32 {
        let idx = (linear >> 15) as usize;
        let v = self.base[idx] as u32 + (((linear & 0x7fff) * self.delta[idx] as u32) >> 12);
        0xff & (v >> 8)
    }
}

fn out(s: &str) {
    stdout_str(s);
}

fn die(msg: String) -> ! {
    stderr_write(msg.as_bytes());
    exit(1)
}

// C: makesRGB.c:fsRGB
fn fsrgb(l: f64) -> f64 {
    srgb_from_linear(l / MAX_INPUT as f64)
}

// C: makesRGB.c:sRGB
fn srgb(i: u32) -> f64 {
    fsrgb(i as f64)
}

// C: makesRGB.c:finvsRGB
fn finvsrgb(i: u32) -> f64 {
    65535.0 * linear_from_srgb(i as f64 / 255.0)
}

/// `(unsigned int)nearbyint(d)` (the inputs here are never negative or out of range).
fn nearbyint_u(d: f64) -> u32 {
    d.round_ties_even() as u32
}

// C: makesRGB.c:invsRGB
fn invsrgb(i: u32) -> u16 {
    let x = nearbyint_u(finvsrgb(i));
    if x > 65535 {
        die(format!("invsRGB({i}) overflows to {x}\n"));
    }
    x as u16
}

fn main() {
    let argv = args_bytes();
    let mut test_only = false;
    if argv.len() > 1 {
        test_only = argv[1] == b"--test";
    }
    let mut t = Tables {
        table: [0; 256],
        base: [0; 512],
        delta: [0; 512],
    };

    let mut adjust: f64;
    let (mut adjust_lo, mut adjust_hi, mut adjust_mid) = (0.4f64, 0.6f64, 0.5f64);
    let (mut ec_lo, mut ec_hi, mut ec_mid) = (0u32, 0u32, 0u32);
    let mut error_count16: u32;

    // Initialize the encoding table first.
    for i in 0..256u32 {
        t.table[i as usize] = invsrgb(i);
    }

    // Now work out the decoding tables.
    loop {
        if ec_lo == 0 {
            adjust = adjust_lo;
        } else if ec_hi == 0 {
            adjust = adjust_hi;
        } else if ec_mid == 0 {
            adjust = adjust_mid;
        } else if ec_mid < ec_hi {
            adjust = (adjust_mid + adjust_hi) / 2.0;
        } else if ec_mid < ec_lo {
            adjust = (adjust_mid + adjust_lo) / 2.0;
        } else {
            die(format!("not reached: {ec_lo} .. {ec_mid} .. {ec_hi}\n"));
        }

        // Calculate the table using the current 'adjust'.
        for i in 0..=511u32 {
            let lo = 255.0 * srgb(i << 15);
            let hi = 255.0 * srgb((i + 1) << 15);

            let calc = nearbyint_u((lo + adjust) * 256.0);
            if calc > 65535 {
                die(format!(
                    "table[{i}][0]: overflow {calc:08x} ({})\n",
                    calc as i32
                ));
            }
            t.base[i as usize] = calc as u16;

            let calc = nearbyint_u((hi - lo) * 32.0);
            if calc > 255 {
                die(format!(
                    "table[{i}][1]: overflow {calc:08x} ({})\n",
                    calc as i32
                ));
            }
            t.delta[i as usize] = calc as u8;
        }

        // Check the 16-bit linear values alone.
        error_count16 = 0;
        for i16 in 0..=65535u32 {
            let i = 255 * i16;
            let iexact = nearbyint_u(255.0 * srgb(i));
            let icalc = t.encode(i);
            if icalc != iexact {
                error_count16 += 1;
            }
        }

        // Now try changing the adjustment.
        if ec_lo == 0 {
            ec_lo = error_count16;
        } else if ec_hi == 0 {
            ec_hi = error_count16;
        } else if ec_mid == 0 {
            ec_mid = error_count16;
            out(&format!(
                "/* initial error counts: {ec_lo} .. {ec_mid} .. {ec_hi} */\n"
            ));
        } else if error_count16 < ec_mid {
            out(&format!(
                "/* adjust (mid ): {:.6}: {ec_mid} -> {error_count16} */\n",
                adjust
            ));
            ec_mid = error_count16;
            adjust_mid = adjust;
        } else if adjust < adjust_mid && error_count16 < ec_lo {
            out(&format!(
                "/* adjust (low ): {:.6}: {ec_lo} -> {error_count16} */\n",
                adjust
            ));
            ec_lo = error_count16;
            adjust_lo = adjust;
        } else if adjust > adjust_mid && error_count16 < ec_hi {
            out(&format!(
                "/* adjust (high): {:.6}: {ec_hi} -> {error_count16} */\n",
                adjust
            ));
            ec_hi = error_count16;
            adjust_hi = adjust;
        } else {
            adjust = adjust_mid;
            out(&format!("/* adjust: {:.6}: {ec_mid} */\n", adjust));
            break;
        }
    }

    // For each entry in the table try to adjust it to minimize the error count in that entry.
    let mut ibase = 0u32;
    while ibase < 65536 {
        let ix = (ibase >> 7) as usize;
        let mut base: u16 = t.base[ix];
        let mut trybase: u16 = base;
        let ob = base;
        let mut delta: u8 = t.delta[ix];
        let mut trydelta: u8 = delta;
        let od = delta;
        let mut ecbase = 0u32;
        let mut eco = 0u32;

        loop {
            t.base[ix] = trybase;
            t.delta[ix] = trydelta;

            // Check the 16-bit linear values alone.
            error_count16 = 0;
            for i16 in ibase..ibase + 128 {
                let i = 255 * i16;
                let iexact = nearbyint_u(255.0 * srgb(i));
                let icalc = t.encode(i);
                if icalc != iexact {
                    error_count16 += 1;
                }
            }

            if error_count16 == 0 {
                break;
            }

            if ecbase == 0 {
                ecbase = error_count16;
                eco = ecbase;
                trybase = trybase.wrapping_add(1); // First test
            } else if error_count16 < ecbase {
                if trybase > base {
                    base = trybase;
                    trybase = trybase.wrapping_add(1);
                } else if trybase < base {
                    base = trybase;
                    trybase = trybase.wrapping_sub(1);
                } else if trydelta > delta {
                    delta = trydelta;
                    trydelta = trydelta.wrapping_add(1);
                } else if trydelta < delta {
                    delta = trydelta;
                    trydelta = trydelta.wrapping_sub(1);
                } else {
                    die("makesRGB: impossible\n".to_string());
                }
                ecbase = error_count16;
            } else if trybase > base {
                trybase = base.wrapping_sub(1);
            } else if trybase < base {
                trybase = base;
                trydelta = trydelta.wrapping_add(1);
            } else if trydelta > delta {
                trydelta = delta.wrapping_sub(1);
            } else if trydelta < delta {
                break; // end of tests
            }
        }

        t.base[ix] = base;
        t.delta[ix] = delta;
        if base != ob || delta != od {
            out(&format!(
                "/* table[{ix}]={{{ob},{od}}} -> {{{base},{delta}}} {eco} -> {ecbase} errors */\n"
            ));
        }
        ibase += 128;
    }

    // Only do the full (slow) test at the end.
    let mut min_error = -0.4999f64;
    let mut max_error = 0.4999f64;
    let mut error_count = 0u32;

    for i in 0..=MAX_INPUT {
        let iexact = nearbyint_u(255.0 * srgb(i));
        let icalc = t.encode(i);
        if icalc != iexact {
            let err = 255.0 * srgb(i) - icalc as f64;
            if err > (max_error + 0.001) || err < (min_error - 0.001) {
                out(&format!(
                    "/* 0x{i:08x}: exact: {iexact:3}, got: {icalc:3} [tables: {:08x}, {:08x}] ({err:.6}) */\n",
                    t.base[(i >> 15) as usize],
                    t.delta[(i >> 15) as usize]
                ));
            }
            error_count += 1;
            if err > max_error {
                max_error = err;
            } else if err < min_error {
                min_error = err;
            }
        }
    }

    // Re-check the 16-bit cases too, including the warning if there is an error bigger than 1.
    error_count16 = 0;
    let mut max_error16 = 0f64;
    let mut min_error16 = 0f64;
    for i16 in 0..=65535u32 {
        let i = 255 * i16;
        let iexact = nearbyint_u(255.0 * srgb(i));
        let icalc = t.encode(i);
        if icalc != iexact {
            let err = 255.0 * srgb(i) - icalc as f64;
            error_count16 += 1;
            if err > max_error16 {
                max_error16 = err;
            } else if err < min_error16 {
                min_error16 = err;
            }
            if (icalc.wrapping_sub(iexact) as i32).wrapping_abs() > 1 {
                out(&format!(
                    "/* 0x{i16:04x}: exact: {iexact:3}, got: {icalc:3} [tables: {:08x}, {:08x}] ({err:.6}) */\n",
                    t.base[(i >> 15) as usize],
                    t.delta[(i >> 15) as usize]
                ));
            }
        }
    }

    // Check the round trip for each 8-bit sRGB value.
    for i16 in 0..=255u32 {
        let i = 255 * t.table[i16 as usize] as u32;
        let iexact = nearbyint_u(255.0 * srgb(i));
        let icalc = t.encode(i);

        if i16 != iexact {
            die(format!("8-bit rounding error: {i16} -> {iexact}\n"));
        }

        if icalc != i16 {
            let finv = finvsrgb(i16);
            out(&format!(
                "/* 8-bit roundtrip error: {i16} -> {finv:.6} -> {icalc}({:.6}) */\n",
                fsrgb(255.0 * finv)
            ));
        }
    }

    out(&format!(
        "/* error: {} - {}, {} ({}%) of readings inexact */\n",
        fmt_g(min_error, 6),
        fmt_g(max_error, 6),
        error_count,
        fmt_g((100.0 * error_count as f64) / MAX_INPUT as f64, 6)
    ));
    out(&format!(
        "/* 16-bit error: {} - {}, {} ({}%) of readings inexact */\n",
        fmt_g(min_error16, 6),
        fmt_g(max_error16, 6),
        error_count16,
        fmt_g((100.0 * error_count16 as f64) / 65535.0, 6)
    ));

    if !test_only {
        out("const png_uint_16 png_sRGB_table[256] =\n{\n   ");
        print_table(&t.table.iter().map(|&v| v as u32).collect::<Vec<_>>(), 0x7);
        out("const png_uint_16 png_sRGB_base[512] =\n{\n   ");
        print_table(&t.base.iter().map(|&v| v as u32).collect::<Vec<_>>(), 0x7);
        out("const png_byte png_sRGB_delta[512] =\n{\n   ");
        print_table(&t.delta.iter().map(|&v| v as u32).collect::<Vec<_>>(), 0xf);
    }
    exit(0);
}

/// The `do { printf("%d,") } while ((i & mask) != 0 && i < n-1)` table printer shared by the three tables.
fn print_table(v: &[u32], mask: usize) {
    let last = v.len() - 1;
    let mut i = 0usize;
    while i < last {
        loop {
            out(&format!("{},", v[i]));
            i += 1;
            if !((i & mask) != 0 && i < last) {
                break;
            }
        }
        if i < last {
            out("\n   ");
        }
    }
    out(&format!("{}\n}};\n\n", v[i]));
}
