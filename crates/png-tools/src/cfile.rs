//! C `stdio` emulation used by the `toolsc` ports (png2pnm, pnm2png, wpng, readppm, ...): a buffered input stream
//! with `fgetc`/`ungetc`/`fread`/`fgets` semantics, a glibc-like buffered output file whose `fwrite` failures are
//! observable, and the `sscanf` conversions the programs use.
// C: (libc stdio behaviour relied on by contrib/pngminus and contrib/gregbook)

use crate::cutil::{stdout_flush, stdout_write};
use std::fs::File;
use std::io::{self, Read, Write};

/// `EOF`
pub const EOF: i32 = -1;

const IN_BUF: usize = 4096;

/// A `FILE*` opened for reading.
pub struct CIn {
    src: Box<dyn Read>,
    buf: Vec<u8>,
    pos: usize,
    len: usize,
    pushback: Vec<u8>,
    eof: bool,
}

impl CIn {
    pub fn new(src: Box<dyn Read>) -> CIn {
        CIn {
            src,
            buf: vec![0; IN_BUF],
            pos: 0,
            len: 0,
            pushback: Vec::new(),
            eof: false,
        }
    }

    pub fn from_file(f: File) -> CIn {
        CIn::new(Box::new(f))
    }

    pub fn stdin() -> CIn {
        CIn::new(Box::new(io::stdin()))
    }

    fn fill(&mut self) -> bool {
        if self.eof {
            return false;
        }
        loop {
            match self.src.read(&mut self.buf) {
                Ok(0) => {
                    self.eof = true;
                    return false;
                }
                Ok(n) => {
                    self.pos = 0;
                    self.len = n;
                    return true;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.eof = true;
                    return false;
                }
            }
        }
    }

    /// `fgetc`: the byte or [`EOF`].
    // C: stdio.h:fgetc
    pub fn getc(&mut self) -> i32 {
        if let Some(c) = self.pushback.pop() {
            return c as i32;
        }
        if self.pos >= self.len && !self.fill() {
            return EOF;
        }
        let c = self.buf[self.pos];
        self.pos += 1;
        c as i32
    }

    /// `ungetc(c, f)` (EOF is ignored like in C).
    // C: stdio.h:ungetc
    pub fn ungetc(&mut self, c: i32) {
        if c != EOF {
            self.pushback.push(c as u8);
        }
    }

    /// `fread(out, 1, out.len(), f)`: the number of bytes read.
    // C: stdio.h:fread
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        let mut n = 0;
        while n < out.len() {
            let c = self.getc();
            if c == EOF {
                break;
            }
            out[n] = c as u8;
            n += 1;
        }
        n
    }

    /// `fgets(buf, size, f)`: `false` is the NULL return (buffer untouched); otherwise `buf` holds the line and a NUL.
    // C: stdio.h:fgets
    pub fn gets(&mut self, buf: &mut [u8], size: usize) -> bool {
        if size == 0 {
            return false;
        }
        let mut n = 0;
        while n + 1 < size {
            let c = self.getc();
            if c == EOF {
                if n == 0 {
                    return false;
                }
                break;
            }
            buf[n] = c as u8;
            n += 1;
            if c == b'\n' as i32 {
                break;
            }
        }
        buf[n] = 0;
        true
    }
}

/// glibc `FILE` write buffer size for regular files / pipes (`st_blksize`).
const OUT_BUF: usize = 4096;

/// A `FILE*` opened for writing (`"wb"`), fully buffered like glibc: `fwrite` only fails when the buffer has to be
/// flushed to a failing descriptor (so e.g. `/dev/full` only fails once more than a buffer's worth was written).
/// `fclose` is the drop: it flushes and ignores errors, as the C programs do.
pub struct CFile {
    f: File,
    buf: Vec<u8>,
}

impl CFile {
    pub fn new(f: File) -> CFile {
        CFile {
            f,
            buf: Vec::with_capacity(OUT_BUF),
        }
    }

    fn raw_write(&mut self, data: &[u8]) -> bool {
        self.f.write_all(data).is_ok()
    }

    fn flush_buf(&mut self) -> bool {
        if self.buf.is_empty() {
            return true;
        }
        let b = std::mem::take(&mut self.buf);
        let ok = self.raw_write(&b);
        self.buf = b;
        self.buf.clear();
        ok
    }

    /// `fwrite(data, 1, n, f)`: returns the count written (short on failure), following glibc's `_IO_new_file_xsputn`.
    // C: stdio.h:fwrite
    pub fn fwrite(&mut self, data: &[u8]) -> usize {
        let n = data.len();
        let mut to_do = n;
        let mut off = 0;
        let space = OUT_BUF - self.buf.len();
        if space > 0 {
            let c = space.min(to_do);
            self.buf.extend_from_slice(&data[..c]);
            off += c;
            to_do -= c;
        }
        if to_do > 0 {
            if !self.flush_buf() {
                return n - to_do;
            }
            let do_write = to_do - (to_do % OUT_BUF);
            if do_write > 0 {
                if !self.raw_write(&data[off..off + do_write]) {
                    return n - to_do;
                }
                off += do_write;
                to_do -= do_write;
            }
            if to_do > 0 {
                self.buf.extend_from_slice(&data[off..off + to_do]);
                to_do = 0;
            }
        }
        n - to_do
    }

    /// `fflush`
    pub fn fflush(&mut self) -> bool {
        self.flush_buf()
    }
}

impl Write for CFile {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.fwrite(data) == data.len() {
            Ok(data.len())
        } else {
            Err(io::Error::from_raw_os_error(28))
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.fflush() {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(28))
        }
    }
}

impl Drop for CFile {
    fn drop(&mut self) {
        let _ = self.flush_buf();
    }
}

/// A `FILE*` that is either the process `stdout` (through the shared emulated buffer in [`crate::cutil`]) or a file.
pub enum COut {
    Stdout,
    File(CFile),
}

impl COut {
    /// `fwrite`; errors are ignored like the C programs ignore the results of `fputc`/`fprintf`.
    pub fn put(&mut self, data: &[u8]) {
        match self {
            COut::Stdout => {
                stdout_write(data);
            }
            COut::File(f) => {
                f.fwrite(data);
            }
        }
    }

    /// `fputc`
    pub fn putc(&mut self, c: u8) {
        self.put(&[c]);
    }

    /// `fprintf(f, "%s", s)`
    pub fn puts(&mut self, s: &str) {
        self.put(s.as_bytes());
    }

    /// `fflush`
    pub fn flush(&mut self) {
        match self {
            COut::Stdout => stdout_flush(),
            COut::File(f) => {
                f.fflush();
            }
        }
    }
}

/// The `png_default_write_data` / flush target for a [`COut`] (handed to `Png::init_io_write`).
pub struct COutWriter(pub COut);

impl Write for COutWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match &mut self.0 {
            COut::Stdout => {
                if stdout_write(data) {
                    Ok(data.len())
                } else {
                    Err(io::Error::from_raw_os_error(9))
                }
            }
            COut::File(f) => f.write(data),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match &mut self.0 {
            COut::Stdout => {
                stdout_flush();
                Ok(())
            }
            COut::File(f) => f.flush(),
        }
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `strlen` of a NUL-terminated buffer.
pub fn cstr_len(b: &[u8]) -> usize {
    b.iter().position(|&c| c == 0).unwrap_or(b.len())
}

/// Parses the decimal digits of one `%ld`/`%lu`/`%d` conversion: whitespace, optional sign, digits.
/// Returns `(negative, magnitude saturated at u64::MAX, overflowed, bytes consumed)`; `None` is a matching failure
/// (no digits) or end of input.
fn scan_decimal(s: &[u8]) -> Option<(bool, u64, bool, usize)> {
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let ds = i;
    let mut v: u64 = 0;
    let mut ovf = false;
    while i < s.len() && s[i].is_ascii_digit() {
        let d = (s[i] - b'0') as u64;
        match v.checked_mul(10).and_then(|x| x.checked_add(d)) {
            Some(x) => v = x,
            None => ovf = true,
        }
        i += 1;
    }
    if i == ds {
        return None;
    }
    Some((neg, if ovf { u64::MAX } else { v }, ovf, i))
}

/// `sscanf(s, "%ld")` first conversion (glibc: `strtol` semantics, saturating): `(value, bytes consumed)`.
// C: stdio.h:sscanf("%ld")
pub fn scan_long(s: &[u8]) -> Option<(i64, usize)> {
    let (neg, mag, ovf, used) = scan_decimal(s)?;
    let v = if neg {
        if ovf || mag > (i64::MAX as u64) + 1 {
            i64::MIN
        } else {
            (mag as i64).wrapping_neg()
        }
    } else if ovf || mag > i64::MAX as u64 {
        i64::MAX
    } else {
        mag as i64
    };
    Some((v, used))
}

/// `sscanf(s, "%lu")` (glibc: `strtoul`, negation wraps, overflow gives `ULONG_MAX`).
// C: stdio.h:sscanf("%lu")
pub fn scan_ulong(s: &[u8]) -> Option<(u64, usize)> {
    let (neg, mag, ovf, used) = scan_decimal(s)?;
    let v = if ovf {
        u64::MAX
    } else if neg {
        mag.wrapping_neg()
    } else {
        mag
    };
    Some((v, used))
}

/// `sscanf(s, "%d")`: the `long` result truncated to `int`, as glibc stores it.
// C: stdio.h:sscanf("%d")
pub fn scan_int(s: &[u8]) -> Option<(i32, usize)> {
    scan_long(s).map(|(v, n)| (v as i32, n))
}

/// Skips `isspace` characters (the whitespace directive of a scanf format) and returns the new offset.
pub fn skip_space(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    i
}

/// `atof(s)`: `strtod` of the longest valid prefix, 0.0 when none.
// C: stdlib.h:atof
pub fn atof(s: &[u8]) -> f64 {
    crate::cutil::strtod(s).0
}
