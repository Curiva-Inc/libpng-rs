//! Small C-runtime emulation helpers shared by the tool ports of `toolsb` (pngcp, makesRGB, genpng, cvtcolor,
//! png2pnm, pnm2png, the gregbook programs): stdio-like stdout/stderr with `fclose(stdout)` semantics, `strerror`,
//! `strtol`/`strtod`-style number parsing, C `printf`-style float formatting.
// C: (libc stdio / stdlib behaviour relied on by the C programs)

use std::ffi::OsString;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static STDOUT_CLOSED: AtomicBool = AtomicBool::new(false);
static STDOUT_BUF: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// `fwrite(.., stdout)`: bytes are buffered like a fully buffered C stream and dropped silently once stdout has been
/// `fclose`d (as C does: `fwrite` on a closed FILE just fails).  Returns `false` when the stream is closed.
// C: stdio fwrite/printf on stdout
pub fn stdout_write(data: &[u8]) -> bool {
    if STDOUT_CLOSED.load(Ordering::SeqCst) {
        return false;
    }
    let mut b = STDOUT_BUF.lock().unwrap();
    b.extend_from_slice(data);
    if b.len() >= 8192 {
        let out = std::mem::take(&mut *b);
        let _ = io::stdout().write_all(&out);
    }
    true
}

/// `printf("%s")`-style convenience.
pub fn stdout_str(s: &str) -> bool {
    stdout_write(s.as_bytes())
}

/// `fflush(stdout)`
pub fn stdout_flush() {
    if STDOUT_CLOSED.load(Ordering::SeqCst) {
        return;
    }
    let out = std::mem::take(&mut *STDOUT_BUF.lock().unwrap());
    let mut o = io::stdout();
    let _ = o.write_all(&out);
    let _ = o.flush();
}

/// `fclose(stdout)`: flush, then every later write is dropped.
pub fn stdout_close() -> bool {
    stdout_flush();
    STDOUT_CLOSED.store(true, Ordering::SeqCst);
    true
}

/// True once [`stdout_close`] has run.
pub fn stdout_is_closed() -> bool {
    STDOUT_CLOSED.load(Ordering::SeqCst)
}

/// `fprintf(stderr, ...)`: unbuffered, one write.
pub fn stderr_write(data: &[u8]) {
    let _ = io::stderr().write_all(data);
}

/// `exit(code)`: flush the emulated stdout first (C flushes stdio at exit).
pub fn exit(code: i32) -> ! {
    stdout_flush();
    std::process::exit(code)
}

/// `strerror(errno)` text of an I/O error (the libc text, without Rust's " (os error N)" suffix).
// C: string.h:strerror
pub fn strerror(e: &io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// `strerror(code)`
pub fn strerror_code(code: i32) -> String {
    strerror(&io::Error::from_raw_os_error(code))
}

/// `errno == ENOENT`
pub fn is_enoent(e: &io::Error) -> bool {
    e.raw_os_error() == Some(2)
}

/// The command line as raw bytes (C `argv`), program name included.
pub fn args_bytes() -> Vec<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;
    std::env::args_os().map(OsString::into_vec).collect()
}

/// A byte string (C `char*`) as a path.
pub fn path_of(b: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b))
}

/// `strtol(str, &ep, 0)` on a byte string: returns `(value, consumed)`; `consumed == 0` means no conversion
/// (C sets `ep = str`).  Saturates to `i64::MIN/MAX` like glibc's `long` on overflow.
// C: stdlib.h:strtol (base 0)
pub fn strtol0(s: &[u8]) -> (i64, usize) {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = 10u32;
    if i < s.len() && s[i] == b'0' {
        if i + 2 < s.len()
            && (s[i + 1] == b'x' || s[i + 1] == b'X')
            && (s[i + 2] as char).is_ascii_hexdigit()
        {
            base = 16;
            i += 2;
        } else {
            base = 8;
        }
    }
    let start = i;
    let mut v: i128 = 0;
    let mut sat = false;
    while i < s.len() {
        let d = match (s[i] as char).to_digit(base) {
            Some(d) => d,
            None => break,
        };
        if !sat {
            v = v * base as i128 + d as i128;
            if v > (i64::MAX as i128) + 1 {
                sat = true;
            }
        }
        i += 1;
    }
    if i == start {
        // "0" with base 8 and no further digits is a valid conversion of the leading 0
        if base == 8 {
            return (0, start);
        }
        return (0, 0);
    }
    let r = if neg {
        if sat || -v < i64::MIN as i128 {
            i64::MIN
        } else {
            (-v) as i64
        }
    } else if sat || v > i64::MAX as i128 {
        i64::MAX
    } else {
        v as i64
    };
    (r, i)
}

/// `strtoul(str, &ep, 10)`-like helper for plain decimal parsing used by `atoi`-style callers.
/// C `atoi`: optional whitespace, sign, digits; no overflow checking (wraps to `int`).
// C: stdlib.h:atoi
pub fn atoi(s: &[u8]) -> i32 {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut v: i64 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add((s[i] - b'0') as i64);
        i += 1;
    }
    (if neg { -v } else { v }) as i32
}

/// `strtod(str, &ep)`: returns `(value, consumed)`; decimal and hex-less forms plus inf/nan handled like glibc for the
/// simple cases the tools use.  `consumed == 0` means no conversion.
// C: stdlib.h:strtod
pub fn strtod(s: &[u8]) -> (f64, usize) {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let start = i;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let lower: Vec<u8> = s[i..]
        .iter()
        .take(8)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if lower.starts_with(b"infinity") {
        let t = std::str::from_utf8(&s[start..i + 8]).unwrap();
        return (
            t.to_ascii_lowercase()
                .parse::<f64>()
                .unwrap_or(f64::INFINITY),
            i + 8,
        );
    }
    if lower.starts_with(b"inf") {
        let neg = start < i && s[start] == b'-';
        return (
            if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            },
            i + 3,
        );
    }
    if lower.starts_with(b"nan") {
        // glibc also consumes an optional "(n-char-sequence)"
        let mut j = i + 3;
        if j < s.len() && s[j] == b'(' {
            let mut k = j + 1;
            while k < s.len() && (s[k].is_ascii_alphanumeric() || s[k] == b'_') {
                k += 1;
            }
            if k < s.len() && s[k] == b')' {
                j = k + 1;
            }
        }
        let neg = start < i && s[start] == b'-';
        return (if neg { -f64::NAN } else { f64::NAN }, j);
    }
    if i + 2 < s.len() && s[i] == b'0' && (s[i + 1] | 0x20) == b'x' {
        if let Some((v, end)) = strtod_hex(s, i + 2) {
            let neg = start < i && s[start] == b'-';
            return (if neg { -v } else { v }, end);
        }
    }
    let ds = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    let mut nd = i - ds;
    if i < s.len() && s[i] == b'.' {
        i += 1;
        let fs = i;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
        nd += i - fs;
    }
    if nd == 0 {
        return (0.0, 0);
    }
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        let mut j = i + 1;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        let es = j;
        while j < s.len() && s[j].is_ascii_digit() {
            j += 1;
        }
        if j > es {
            i = j;
        }
    }
    let t = std::str::from_utf8(&s[start..i]).unwrap();
    (t.parse::<f64>().unwrap_or(0.0), i)
}

/// C `printf("%.*g")`-family formatting: `%g` with `prec` significant digits.
// C: stdio.h:printf("%.<prec>g")
pub fn fmt_g(v: f64, prec: usize) -> String {
    fmt_g_flags(v, prec, false)
}

/// `%g` (or `%#g` when `alt`): shortest of `%e`/`%f` after rounding to `prec` significant digits.
pub fn fmt_g_flags(v: f64, prec: usize, alt: bool) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() {
            "-nan".into()
        } else {
            "nan".into()
        };
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf".into() } else { "inf".into() };
    }
    let p = if prec == 0 { 1 } else { prec };
    if v == 0.0 {
        let mut s = String::new();
        if v.is_sign_negative() {
            s.push('-');
        }
        s.push('0');
        if alt && p > 1 {
            s.push('.');
            s.push_str(&"0".repeat(p - 1));
        }
        return s;
    }
    let e = format!("{:.*e}", p - 1, v);
    let (mant, exp) = e.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    if x < -4 || x >= p as i32 {
        let mut m = mant.to_string();
        if !alt && m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        let sign = if x < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", m, sign, x.abs())
    } else {
        let dec = (p as i32 - 1 - x).max(0) as usize;
        let mut f = format!("{:.*}", dec, v);
        if !alt && f.contains('.') {
            while f.ends_with('0') {
                f.pop();
            }
            if f.ends_with('.') {
                f.pop();
            }
        }
        f
    }
}

/// `strtoul(str, &ep, base)` on a byte string: `(value, consumed)`, `consumed == 0` means no conversion.  A leading
/// `-` negates modulo 2^64 and overflow saturates to `ULONG_MAX`, like glibc.  `base` is 0 or 2..=36.
// C: stdlib.h:strtoul
pub fn strtoul(s: &[u8], base: u32) -> (u64, usize) {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = base;
    let hex_prefix = i + 2 < s.len()
        && s[i] == b'0'
        && (s[i + 1] == b'x' || s[i + 1] == b'X')
        && (s[i + 2] as char).is_ascii_hexdigit();
    if base == 0 {
        if hex_prefix {
            base = 16;
        } else if i < s.len() && s[i] == b'0' {
            base = 8;
        } else {
            base = 10;
        }
    }
    if base == 16 && hex_prefix {
        i += 2;
    }
    let start = i;
    let mut v: u128 = 0;
    let mut sat = false;
    while i < s.len() {
        let d = match (s[i] as char).to_digit(base) {
            Some(d) => d,
            None => break,
        };
        if !sat {
            v = v * base as u128 + d as u128;
            if v > u64::MAX as u128 {
                sat = true;
            }
        }
        i += 1;
    }
    if i == start {
        return (0, 0);
    }
    if sat {
        return (u64::MAX, i);
    }
    let v = v as u64;
    (if neg { v.wrapping_neg() } else { v }, i)
}

/// Hexadecimal floating constant after the `0x` of a `strtod` argument: `hexdigits[.hexdigits][p[+-]digits]`.
/// Returns `(magnitude, end)`, `None` when there is no hex digit (C then converts just the `0`).
fn strtod_hex(s: &[u8], mut i: usize) -> Option<(f64, usize)> {
    let mut m: u64 = 0;
    let mut exp: i64 = 0;
    let mut ndig = 0usize;
    let mut sticky = false;
    let mut seen_dot = false;
    let mut kept = 0usize;
    while i < s.len() {
        let c = s[i];
        if c == b'.' && !seen_dot {
            seen_dot = true;
            i += 1;
            continue;
        }
        let d = match (c as char).to_digit(16) {
            Some(d) => d as u64,
            None => break,
        };
        ndig += 1;
        if kept < 15 || (kept == 0 && d == 0) {
            if m != 0 || d != 0 {
                kept += 1;
            }
            m = (m << 4) | d;
            if seen_dot {
                exp -= 4;
            }
        } else {
            if d != 0 {
                sticky = true;
            }
            if !seen_dot {
                exp += 4;
            }
        }
        i += 1;
    }
    if ndig == 0 {
        return None;
    }
    if i < s.len() && (s[i] | 0x20) == b'p' {
        let mut j = i + 1;
        let mut eneg = false;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            eneg = s[j] == b'-';
            j += 1;
        }
        let es = j;
        let mut e: i64 = 0;
        while j < s.len() && s[j].is_ascii_digit() {
            e = (e * 10 + (s[j] - b'0') as i64).min(1 << 20);
            j += 1;
        }
        if j > es {
            exp += if eneg { -e } else { e };
            i = j;
        }
    }
    if sticky {
        m |= 1;
    }
    let mut v = m as f64;
    let mut e = exp;
    while e > 0 && v.is_finite() {
        let step = e.min(1000);
        v *= 2f64.powi(step as i32);
        e -= step;
    }
    while e < 0 && v != 0.0 {
        let step = (-e).min(1000);
        v *= 2f64.powi(-(step as i32));
        e += step;
    }
    Some((v, i))
}
