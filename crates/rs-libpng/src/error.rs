//! pngerror.c: `png_error` and friends. `png_error()` does not longjmp here: it runs the error handler and returns
//! the [`PngError`] to be propagated with `?`. (`png_longjmp`, `png_set_longjmp_fn` and the simplified API's
//! `png_safe_*` live in the C-ABI crate / the simplified API module.)
// C: pngerror.c

use crate::consts::*;
use crate::types::*;
use std::io::Write;

/// `PNG_MAX_ERROR_TEXT`
pub const PNG_MAX_ERROR_TEXT: usize = 196;

/// `png_safecat`: append `string` to `buffer` (a fixed `bufsize` buffer holding a NUL-terminated string in C; here the
/// logical string without NUL) never exceeding `bufsize - 1` bytes. Returns the new length.
// C: pngerror.c:png_safecat
pub fn safecat(buffer: &mut Vec<u8>, bufsize: usize, pos: usize, string: &[u8]) -> usize {
    let mut pos = pos;
    if pos < bufsize {
        buffer.truncate(pos);
        for &c in string {
            if c == 0 || pos >= bufsize - 1 {
                break;
            }
            buffer.push(c);
            pos += 1;
        }
    }
    pos
}

/// `png_format_number`: number formats.
pub const PNG_NUMBER_FORMAT_U: i32 = 1;
pub const PNG_NUMBER_FORMAT_02U: i32 = 2;
pub const PNG_NUMBER_FORMAT_X: i32 = 3;
pub const PNG_NUMBER_FORMAT_02X: i32 = 4;
pub const PNG_NUMBER_FORMAT_FIXED: i32 = 5;

/// `png_format_number`: the text `PNG_FORMAT_NUMBER` would produce for `number` in `format`.
// C: pngerror.c:png_format_number
pub fn format_number(format: i32, number: u64) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut number = number;
    let mut out: Vec<u8> = Vec::new(); // built in reverse
    let mut count = 0;
    let mut mincount = 1;
    let mut output = false;
    while number != 0 || count < mincount {
        match format {
            PNG_NUMBER_FORMAT_FIXED => {
                mincount = 5;
                if output || number % 10 != 0 {
                    out.push(DIGITS[(number % 10) as usize]);
                    output = true;
                }
                number /= 10;
            }
            PNG_NUMBER_FORMAT_02U | PNG_NUMBER_FORMAT_U => {
                if format == PNG_NUMBER_FORMAT_02U {
                    mincount = 2;
                }
                out.push(DIGITS[(number % 10) as usize]);
                number /= 10;
            }
            PNG_NUMBER_FORMAT_02X | PNG_NUMBER_FORMAT_X => {
                if format == PNG_NUMBER_FORMAT_02X {
                    mincount = 2;
                }
                out.push(DIGITS[(number & 0xf) as usize]);
                number >>= 4;
            }
            _ => {
                number = 0;
            }
        }
        count += 1;
        if format == PNG_NUMBER_FORMAT_FIXED && count == 5 {
            if output {
                out.push(b'.');
            } else if number == 0 {
                out.push(b'0');
            }
        }
    }
    out.reverse();
    out
}

/// `png_warning_parameters`: up to `PNG_WARNING_PARAMETER_COUNT` (8) strings of at most 31 bytes.
#[derive(Clone, Debug, Default)]
pub struct WarningParams {
    p: [Vec<u8>; 8],
}

impl WarningParams {
    pub fn new() -> WarningParams {
        WarningParams::default()
    }
    /// `png_warning_parameter`
    pub fn set(&mut self, number: i32, string: &[u8]) {
        if number > 0 && number <= 8 {
            let mut v = Vec::new();
            safecat(&mut v, 32, 0, string);
            self.p[(number - 1) as usize] = v;
        }
    }
    /// `png_warning_parameter_unsigned`
    pub fn set_unsigned(&mut self, number: i32, format: i32, value: u64) {
        let s = format_number(format, value);
        self.set(number, &s);
    }
    /// `png_warning_parameter_signed`
    pub fn set_signed(&mut self, number: i32, format: i32, value: i32) {
        let u = if value < 0 {
            (value as i64).unsigned_abs()
        } else {
            value as u64
        };
        let mut s = format_number(format, u);
        if value < 0 {
            s.insert(0, b'-');
        }
        self.set(number, &s);
    }
}

fn isnonalpha(c: u32) -> bool {
    c < 65 || c > 122 || (c > 90 && c < 97)
}

impl Png {
    /// `png_error()`: run the error handler (default: print `libpng error: <msg>` to stderr) and return the error.
    // C: pngerror.c:png_error, png_default_error
    pub fn error(&mut self, msg: impl AsRef<[u8]>) -> PngError {
        let msg = msg.as_ref();
        if let Some(mut f) = self.error_fn.take() {
            let r = f(self, msg);
            if self.error_fn.is_none() {
                self.error_fn = Some(f);
            }
            if let Some(v) = r {
                return PngError {
                    message: msg.to_vec(),
                    longjmp_val: v,
                };
            }
        }
        // png_default_error
        let mut out = Vec::with_capacity(msg.len() + 16);
        out.extend_from_slice(b"libpng error: ");
        out.extend_from_slice(msg);
        out.push(b'\n');
        let _ = std::io::stderr().write_all(&out);
        PngError {
            message: msg.to_vec(),
            longjmp_val: 1,
        }
    }

    /// `png_warning()`
    // C: pngerror.c:png_warning, png_default_warning
    pub fn warning(&mut self, msg: impl AsRef<[u8]>) {
        let msg = msg.as_ref();
        if let Some(mut f) = self.warning_fn.take() {
            let r = f(self, msg);
            if self.warning_fn.is_none() {
                self.warning_fn = Some(f);
            }
            if let Some(v) = r {
                if self.pending_jump.is_none() {
                    self.pending_jump = Some(v);
                }
            }
            return;
        }
        let mut out = Vec::with_capacity(msg.len() + 18);
        out.extend_from_slice(b"libpng warning: ");
        out.extend_from_slice(msg);
        out.push(b'\n');
        let _ = std::io::stderr().write_all(&out);
    }

    /// `png_formatted_warning()`
    // C: pngerror.c:png_formatted_warning
    pub fn formatted_warning(&mut self, p: Option<&WarningParams>, message: &[u8]) {
        let mut msg: Vec<u8> = Vec::new();
        let mut i = 0usize;
        while msg.len() < 191 && i < message.len() && message[i] != 0 {
            if let Some(p) = p {
                if message[i] == b'@' && i + 1 < message.len() && message[i + 1] != 0 {
                    i += 1;
                    let c = message[i];
                    let parameter = b"123456789".iter().position(|&x| x == c).unwrap_or(9);
                    if parameter < 8 {
                        for &b in p.p[parameter].iter() {
                            if msg.len() >= 191 || b == 0 {
                                break;
                            }
                            msg.push(b);
                        }
                        i += 1;
                        continue;
                    }
                }
            }
            msg.push(message[i]);
            i += 1;
        }
        self.warning(msg);
    }

    /// `png_format_buffer()`: `NAME: message` with non-letter chunk-name bytes as `[HH]`, message cut at 195 bytes.
    // C: pngerror.c:png_format_buffer
    pub fn format_buffer(&self, error_message: Option<&[u8]>) -> Vec<u8> {
        const DIGIT: &[u8; 16] = b"0123456789ABCDEF";
        let mut buffer = Vec::with_capacity(18 + PNG_MAX_ERROR_TEXT);
        let mut ishift: i32 = 24;
        while ishift >= 0 {
            let c = (self.chunk_name >> ishift) & 0xff;
            ishift -= 8;
            if isnonalpha(c) {
                buffer.push(b'[');
                buffer.push(DIGIT[((c & 0xf0) >> 4) as usize]);
                buffer.push(DIGIT[(c & 0x0f) as usize]);
                buffer.push(b']');
            } else {
                buffer.push(c as u8);
            }
        }
        if let Some(m) = error_message {
            buffer.push(b':');
            buffer.push(b' ');
            for &b in m.iter().take(PNG_MAX_ERROR_TEXT - 1) {
                if b == 0 {
                    break;
                }
                buffer.push(b);
            }
        }
        buffer
    }

    /// `png_chunk_error()`
    // C: pngerror.c:png_chunk_error
    pub fn chunk_error(&mut self, msg: impl AsRef<[u8]>) -> PngError {
        let m = self.format_buffer(Some(msg.as_ref()));
        self.error(m)
    }

    /// `png_chunk_warning()`
    // C: pngerror.c:png_chunk_warning
    pub fn chunk_warning(&mut self, msg: impl AsRef<[u8]>) {
        let m = self.format_buffer(Some(msg.as_ref()));
        self.warning(m);
    }

    /// `png_benign_error()`: a warning when `PNG_FLAG_BENIGN_ERRORS_WARN` is set, else an error.
    // C: pngerror.c:png_benign_error
    pub fn benign_error(&mut self, msg: impl AsRef<[u8]>) -> Result<()> {
        let msg = msg.as_ref();
        if self.flags & PNG_FLAG_BENIGN_ERRORS_WARN != 0 {
            if self.is_read() && self.chunk_name != 0 {
                self.chunk_warning(msg);
            } else {
                self.warning(msg);
            }
            Ok(())
        } else if self.is_read() && self.chunk_name != 0 {
            Err(self.chunk_error(msg))
        } else {
            Err(self.error(msg))
        }
    }

    /// `png_app_warning()`
    // C: pngerror.c:png_app_warning
    pub fn app_warning(&mut self, msg: impl AsRef<[u8]>) -> Result<()> {
        if self.flags & PNG_FLAG_APP_WARNINGS_WARN != 0 {
            self.warning(msg);
            Ok(())
        } else {
            Err(self.error(msg))
        }
    }

    /// `png_app_error()`
    // C: pngerror.c:png_app_error
    pub fn app_error(&mut self, msg: impl AsRef<[u8]>) -> Result<()> {
        if self.flags & PNG_FLAG_APP_ERRORS_WARN != 0 {
            self.warning(msg);
            Ok(())
        } else {
            Err(self.error(msg))
        }
    }

    /// `png_chunk_benign_error()`
    // C: pngerror.c:png_chunk_benign_error
    pub fn chunk_benign_error(&mut self, msg: impl AsRef<[u8]>) -> Result<()> {
        if self.flags & PNG_FLAG_BENIGN_ERRORS_WARN != 0 {
            self.chunk_warning(msg);
            Ok(())
        } else {
            Err(self.chunk_error(msg))
        }
    }

    /// `png_chunk_report()`: `error` is `PNG_CHUNK_WARNING` / `PNG_CHUNK_ERROR` / `PNG_CHUNK_WRITE_ERROR`.
    // C: pngerror.c:png_chunk_report
    pub fn chunk_report(&mut self, msg: impl AsRef<[u8]>, error: u32) -> Result<()> {
        if self.is_read() {
            if error < PNG_CHUNK_ERROR {
                self.chunk_warning(msg);
                Ok(())
            } else {
                self.chunk_benign_error(msg)
            }
        } else if error < PNG_CHUNK_WRITE_ERROR {
            self.app_warning(msg)
        } else {
            self.app_error(msg)
        }
    }

    /// `png_fixed_error()`: "fixed point overflow in `name`".
    // C: pngerror.c:png_fixed_error
    pub fn fixed_error(&mut self, name: &str) -> PngError {
        let mut msg = b"fixed point overflow in ".to_vec();
        msg.extend(name.bytes().take(PNG_MAX_ERROR_TEXT - 1));
        self.error(msg)
    }

    /// `png_set_error_fn()` (the Rust form: closures own the user pointer; `error_ptr` is the opaque C token).
    // C: pngerror.c:png_set_error_fn
    pub fn set_error_fn(
        &mut self,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warning_fn: Option<WarnFn>,
    ) {
        self.error_ptr = error_ptr;
        self.error_fn = error_fn;
        self.warning_fn = warning_fn;
    }

    /// `png_get_error_ptr()`
    // C: pngerror.c:png_get_error_ptr
    pub fn get_error_ptr(&self) -> usize {
        self.error_ptr
    }
}
