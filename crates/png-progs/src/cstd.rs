//! Small emulations of C library functions used by the ported C programs (`strtoul`, `atoi`, `strerror`, ...),
//! operating on byte strings so that arbitrary (non-UTF-8) command line arguments behave like in C.
// C: <stdlib.h> strtoul / atoi, <string.h> strerror

/// `isspace` in the C locale.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `strtoul(s, &end, base)` for `base` 0 or 10: returns the value and the index of `*endptr` in `s` (0 when no
/// conversion could be performed, i.e. `endptr == s`).  The end of the slice acts as the terminating NUL.  Overflow
/// gives `u64::MAX` (`ULONG_MAX` with `ERANGE`); a leading `-` negates (wrapping) like C.
// C: stdlib.h:strtoul (glibc semantics; unsigned long is 64-bit on the LP64 targets we run on)
pub fn strtoul(s: &[u8], base: u32) -> (u64, usize) {
    let at = |i: usize| -> u8 { s.get(i).copied().unwrap_or(0) };
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    let mut neg = false;
    if at(i) == b'+' || at(i) == b'-' {
        neg = at(i) == b'-';
        i += 1;
    }
    let digit = |c: u8| -> Option<u32> {
        match c {
            b'0'..=b'9' => Some((c - b'0') as u32),
            b'a'..=b'z' => Some((c - b'a') as u32 + 10),
            b'A'..=b'Z' => Some((c - b'A') as u32 + 10),
            _ => None,
        }
    };
    let mut base = base;
    if (base == 0 || base == 16)
        && at(i) == b'0'
        && (at(i + 1) == b'x' || at(i + 1) == b'X')
        && digit(at(i + 2)).is_some_and(|d| d < 16)
    {
        i += 2;
        base = 16;
    } else if base == 0 {
        base = if at(i) == b'0' { 8 } else { 10 };
    }
    let start = i;
    let mut v: u64 = 0;
    let mut overflow = false;
    while let Some(d) = digit(at(i)) {
        if d >= base {
            break;
        }
        match v
            .checked_mul(base as u64)
            .and_then(|x| x.checked_add(d as u64))
        {
            Some(x) => v = x,
            None => overflow = true,
        }
        i += 1;
    }
    if i == start {
        return (0, 0);
    }
    if overflow {
        return (u64::MAX, i);
    }
    (if neg { v.wrapping_neg() } else { v }, i)
}

/// `atoi(s)` (`(int)strtol(s, NULL, 10)`).
// C: stdlib.h:atoi
pub fn atoi(s: &[u8]) -> i32 {
    let at = |i: usize| -> u8 { s.get(i).copied().unwrap_or(0) };
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    let mut neg = false;
    if at(i) == b'+' || at(i) == b'-' {
        neg = at(i) == b'-';
        i += 1;
    }
    let mut v: i64 = 0;
    while at(i).is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((at(i) - b'0') as i64);
        i += 1;
    }
    let v = if neg { -v } else { v };
    v as i32
}

/// `strerror(errno)` for an I/O error: the OS message without Rust's ` (os error N)` suffix.
// C: string.h:strerror
pub fn strerror(e: &std::io::Error) -> String {
    let mut m = e.to_string();
    if let Some(p) = m.rfind(" (os error ") {
        m.truncate(p);
    }
    m
}

/// `%s` of a byte string: lossy UTF-8 is not used, the raw bytes are written by [`crate::common::err_bytes`]; this
/// helper just concatenates parts into one byte vector.
pub fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strtoul_cases() {
        assert_eq!(strtoul(b"123abc", 0), (123, 3));
        assert_eq!(strtoul(b"0x1F", 0), (31, 4));
        assert_eq!(strtoul(b"0x", 0), (0, 1));
        assert_eq!(strtoul(b"017", 0), (15, 3));
        assert_eq!(strtoul(b"089", 0), (0, 1));
        assert_eq!(strtoul(b"  -1", 0), (u64::MAX, 4));
        assert_eq!(strtoul(b"abc", 0), (0, 0));
        assert_eq!(strtoul(b"", 0), (0, 0));
        assert_eq!(strtoul(b"99999999999999999999", 0), (u64::MAX, 20));
        assert_eq!(strtoul(b"65535", 0), (65535, 5));
    }

    #[test]
    fn atoi_cases() {
        assert_eq!(atoi(b"12x"), 12);
        assert_eq!(atoi(b" -7"), -7);
        assert_eq!(atoi(b"x"), 0);
    }
}
