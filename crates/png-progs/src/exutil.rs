//! Small C-library emulations shared by the `contrib/examples` ports (argument bytes, `atol`, byte-exact output of
//! file names that need not be UTF-8).
// C: stdlib.h:atol, stdio.h (fprintf of %s with arbitrary bytes)

use crate::common;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

/// `argv` as raw bytes, `argv[0]` included (like C's `main(int argc, char **argv)`).
pub fn argv_bytes() -> Vec<Vec<u8>> {
    std::env::args_os().map(|a| a.into_vec()).collect()
}

/// A C string (bytes up to the first NUL) as a filesystem path.
pub fn path_of(arg: &[u8]) -> PathBuf {
    let end = arg.iter().position(|&b| b == 0).unwrap_or(arg.len());
    PathBuf::from(OsString::from_vec(arg[..end].to_vec()))
}

/// `fprintf(stderr, "%s%s%s...", ...)` for byte-string pieces.
pub fn err_parts(parts: &[&[u8]]) {
    let mut v = Vec::new();
    for p in parts {
        v.extend_from_slice(p);
    }
    common::err_bytes(&v);
}

/// `printf("%s%s...", ...)` for byte-string pieces.
pub fn out_parts(parts: &[&[u8]]) {
    let mut v = Vec::new();
    for p in parts {
        v.extend_from_slice(p);
    }
    common::out_bytes(&v);
}

/// `atol(s)`: `strtol(s, NULL, 10)` (leading white space, optional sign, digits; saturates like glibc on a 64-bit
/// `long`; 0 when there are no digits).
pub fn atol(s: &[u8]) -> i64 {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut v: i128 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = (v * 10 + (s[i] - b'0') as i128).min(1 << 70);
        i += 1;
    }
    if neg {
        v = -v;
    }
    v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// Name of a path as raw bytes.
pub fn path_bytes(p: &std::path::Path) -> &[u8] {
    p.as_os_str().as_bytes()
}

/// `malloc(n)` of a zeroed buffer that reports failure as `None` instead of aborting.
pub fn try_alloc(n: usize) -> Option<Vec<u8>> {
    let mut v: Vec<u8> = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atol_matches_strtol() {
        assert_eq!(atol(b"  12abc"), 12);
        assert_eq!(atol(b"-7"), -7);
        assert_eq!(atol(b"+3"), 3);
        assert_eq!(atol(b"abc"), 0);
        assert_eq!(atol(b"99999999999999999999999"), i64::MAX);
        assert_eq!(atol(b"-99999999999999999999999"), i64::MIN);
    }
}
