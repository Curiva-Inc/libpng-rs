//! Port of `contrib/tools/cvtcolor.c`: convert 8-bit sRGB or 16-bit linear component values to the other encoding,
//! optionally converting between gray and color.
// C: contrib/tools/cvtcolor.c
#![forbid(unsafe_code)]

use png_tools::cutil::*;
use png_tools::srgb::{linear_from_srgb, srgb_from_linear, y_from_rgb};

// C: cvtcolor.c:usage
fn usage(prog: &[u8]) -> ! {
    let mut m = Vec::new();
    m.extend_from_slice(prog);
    m.extend_from_slice(b": usage: ");
    m.extend_from_slice(prog);
    m.extend_from_slice(b" [-linear|-sRGB] [-gray|-color] component{1,4}\n");
    stderr_write(&m);
    exit(1)
}

// C: cvtcolor.c:component
fn component(prog: &[u8], arg: &[u8], is_srgb: bool) -> u64 {
    let (c, n) = strtoul(arg, 0);
    // `ep <= arg || *ep`: no conversion, or trailing characters (an embedded NUL ends the C string)
    let rest_nonempty = n < arg.len() && arg[n] != 0;
    if n == 0 || rest_nonempty || c > 65535 || (is_srgb && c > 255) {
        let mut m = Vec::new();
        m.extend_from_slice(prog);
        m.extend_from_slice(b": ");
        m.extend_from_slice(arg);
        m.extend_from_slice(format!(": invalid component value ({c})\n").as_bytes());
        stderr_write(&m);
        usage(prog);
    }
    c
}

fn main() {
    let argv = args_bytes();
    let prog = argv[0].clone();
    let mut rest: &[Vec<u8>] = &argv[1..];
    let mut to_linear = false;
    let mut to_gray = false;
    let mut to_color = false;
    let mut channels: i32 = 0;
    let mut c = [0f64; 4];

    while !rest.is_empty() && rest[0].first() == Some(&b'-') {
        let arg = &rest[0][1..];
        rest = &rest[1..];
        match arg {
            b"sRGB" => to_linear = false,
            b"linear" => to_linear = true,
            b"gray" => {
                to_gray = true;
                to_color = false;
            }
            b"color" => {
                to_gray = false;
                to_color = true;
            }
            _ => usage(&prog),
        }
    }

    match rest.len() {
        4 => {
            c[3] = component(&prog, &rest[3], to_linear) as f64;
            channels += 1;
            c[2] = component(&prog, &rest[2], to_linear) as f64;
            channels += 1;
            c[1] = component(&prog, &rest[1], to_linear) as f64;
            channels += 1;
            c[0] = component(&prog, &rest[0], to_linear) as f64;
            channels += 1;
        }
        3 => {
            c[2] = component(&prog, &rest[2], to_linear) as f64;
            channels += 1;
            c[1] = component(&prog, &rest[1], to_linear) as f64;
            channels += 1;
            c[0] = component(&prog, &rest[0], to_linear) as f64;
            channels += 1;
        }
        2 => {
            c[1] = component(&prog, &rest[1], to_linear) as f64;
            channels += 1;
            c[0] = component(&prog, &rest[0], to_linear) as f64;
            channels += 1;
        }
        1 => {
            c[0] = component(&prog, &rest[0], to_linear) as f64;
            channels += 1;
        }
        _ => usage(&prog),
    }

    if to_linear {
        let mut components = channels;
        if components & 1 == 0 {
            components -= 1;
        }
        for v in c.iter_mut().take(components as usize) {
            *v = linear_from_srgb(*v / 255.0);
        }
        if components < channels {
            let k = components as usize;
            c[k] /= 255.0;
        }
    } else {
        for v in c.iter_mut() {
            *v /= 65535.0;
        }
        if channels & 1 == 0 {
            let alpha = c[(channels - 1) as usize];
            if alpha > 0.0 {
                for v in c.iter_mut().take((channels - 1) as usize) {
                    *v /= alpha;
                }
            } else {
                for v in c.iter_mut().take((channels - 1) as usize) {
                    *v = 1.0;
                }
            }
        }
    }

    if to_gray {
        if channels < 3 {
            stderr_write(
                format!(
                    "{}: too few channels ({}) for -gray\n",
                    String::from_utf8_lossy(&prog),
                    channels
                )
                .as_bytes(),
            );
            usage(&prog);
        }
        c[0] = y_from_rgb(c[0], c[1], c[2]);
        channels -= 2;
    }

    if to_color {
        if channels > 2 {
            stderr_write(
                format!(
                    "{}: too many channels ({}) for -color\n",
                    String::from_utf8_lossy(&prog),
                    channels
                )
                .as_bytes(),
            );
            usage(&prog);
        }
        c[3] = c[1]; // alpha, if present
        c[1] = c[0];
        c[2] = c[0];
    }

    if to_linear {
        if channels & 1 == 0 {
            let alpha = c[(channels - 1) as usize];
            for v in c.iter_mut().take((channels - 1) as usize) {
                *v *= alpha;
            }
        }
        for v in c.iter_mut().take(channels as usize) {
            *v = (*v * 65535.0).round_ties_even();
        }
    } else {
        // to sRGB
        let mut i = (channels + 1) & !1;
        loop {
            i -= 1;
            if i < 0 {
                break;
            }
            c[i as usize] = srgb_from_linear(c[i as usize]);
        }
        for v in c.iter_mut().take(channels as usize) {
            *v = (*v * 255.0).round_ties_even();
        }
    }

    for v in c.iter().take(channels as usize) {
        stdout_str(&format!(" {}", fmt_g(*v, 6)));
    }
    stdout_str("\n");
    exit(0);
}
