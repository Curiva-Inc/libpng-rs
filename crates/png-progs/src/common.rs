//! Helpers shared by the ported C programs: C-stdio-like buffered `stdout` (so that interleaving with the unbuffered
//! `stderr` matches the C programs when both are redirected to one file) and a few png.h macros.
// C: stdio (printf / fprintf(stdout) / fflush), png.h:PNG_ROW_IN_INTERLACE_PASS

use std::io::{IsTerminal, Write};
use std::sync::Mutex;

/// glibc's `stdout` buffer size for pipes and regular files (`st_blksize`).
const STDOUT_BUFSIZ: usize = 4096;

struct Out {
    buf: Vec<u8>,
    tty: Option<bool>,
}

static OUT: Mutex<Out> = Mutex::new(Out {
    buf: Vec::new(),
    tty: None,
});

fn flush_locked(o: &mut Out) {
    if !o.buf.is_empty() {
        let so = std::io::stdout();
        let mut l = so.lock();
        let _ = l.write_all(&o.buf);
        let _ = l.flush();
        o.buf.clear();
    }
}

/// `fwrite(data, 1, len, stdout)` with glibc's buffering policy: line buffered on a terminal, otherwise a 4096-byte
/// buffer that is flushed when full data arrives.
pub fn out_bytes(data: &[u8]) {
    let mut o = OUT.lock().unwrap_or_else(|e| e.into_inner());
    if o.tty.is_none() {
        o.tty = Some(std::io::stdout().is_terminal());
    }
    let tty = o.tty == Some(true);
    let mut data = data;
    while !data.is_empty() {
        let avail = STDOUT_BUFSIZ - o.buf.len();
        if avail == 0 {
            flush_locked(&mut o);
            continue;
        }
        let n = avail.min(data.len());
        o.buf.extend_from_slice(&data[..n]);
        data = &data[n..];
    }
    if tty && o.buf.contains(&b'\n') {
        flush_locked(&mut o);
    }
}

/// `fflush(stdout)`
pub fn flush_stdout() {
    let mut o = OUT.lock().unwrap_or_else(|e| e.into_inner());
    flush_locked(&mut o);
}

/// `fprintf`-style output to `stdout`; used by the [`out!`] macro.
pub fn out_fmt(args: std::fmt::Arguments<'_>) {
    let s = std::fmt::format(args);
    out_bytes(s.as_bytes());
}

/// `exit(code)`: flushes the C-style `stdout` buffer first.
pub fn exit(code: i32) -> ! {
    flush_stdout();
    std::process::exit(code)
}

/// `printf` / `fprintf(stdout, ...)`
#[macro_export]
macro_rules! out {
    ($($arg:tt)*) => { $crate::common::out_fmt(format_args!($($arg)*)) };
}

/// `fprintf(stderr, ...)`: unbuffered.
#[macro_export]
macro_rules! err {
    ($($arg:tt)*) => { $crate::common::err_fmt(format_args!($($arg)*)) };
}

/// `fprintf(stderr, ...)` used by the [`err!`] macro.
pub fn err_fmt(args: std::fmt::Arguments<'_>) {
    let s = std::fmt::format(args);
    err_bytes(s.as_bytes());
}

/// `fwrite(data, 1, len, stderr)`
pub fn err_bytes(data: &[u8]) {
    let se = std::io::stderr();
    let mut l = se.lock();
    let _ = l.write_all(data);
}

/// `PNG_PASS_MASK(pass, off)` (png.h)
pub const fn png_pass_mask(pass: u32, off: u32) -> u32 {
    ((0x110145AFu32 >> (((7 - off) - pass) << 2)) & 0xF)
        | ((0x01145AF0u32 >> (((7 - off) - pass) << 2)) & 0xF0)
}

/// `PNG_ROW_IN_INTERLACE_PASS(y, pass)` (png.h)
pub const fn png_row_in_interlace_pass(y: u32, pass: u32) -> bool {
    (png_pass_mask(pass, 0) >> (y & 7)) & 1 != 0
}

/// `PNG_COL_IN_INTERLACE_PASS(x, pass)` (png.h)
pub const fn png_col_in_interlace_pass(x: u32, pass: u32) -> bool {
    (png_pass_mask(pass, 1) >> (x & 7)) & 1 != 0
}

/// Render `bytes` the way `%s` of a C string prints them: up to the first NUL.
pub fn cstr_lossy(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}
