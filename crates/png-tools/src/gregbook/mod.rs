//! Ports of the non-windowing parts of `contrib/gregbook` (Greg Roelofs, "PNG: The Definitive Guide"):
//! the `readpng`, `readpng2`, `readppm` and `writepng` libraries and the `wpng` program.
//!
//! NOT ported: the X11 / Win32 windows of `rpng-x`, `rpng2-x`, `rpng-win`, `rpng2-win` (and `visupng`); their
//! decoding logic lives in the `readpng` / `readpng2` library modules here and is exercised headlessly.
// C: contrib/gregbook

pub mod headless;
pub mod readpng;
pub mod readpng2;
pub mod readppm;
mod usage_const;
pub mod wpng;
pub mod writepng;

use crate::cutil::stderr_write;
use std::sync::atomic::{AtomicBool, Ordering};

static STDERR_OPEN: AtomicBool = AtomicBool::new(true);

/// `fclose(fdopen(fileno(stderr), "r"))` (wpng's `-text` keyboard stream) closes descriptor 2 for good: everything
/// the program prints afterwards is lost, and so it is here.
pub(crate) fn close_stderr() {
    STDERR_OPEN.store(false, Ordering::SeqCst);
}

pub(crate) fn eprint(s: &str) {
    eprint_bytes(s.as_bytes());
}

pub(crate) fn eprint_bytes(b: &[u8]) {
    if STDERR_OPEN.load(Ordering::SeqCst) {
        stderr_write(b);
    }
}

/// `ZLIB_VERSION` / `zlib_version` of the two "Compiled with ... using ..." lines.
pub(crate) fn zlib_ver() -> &'static str {
    rs_zlib::zlib_version()
}

/// `fprintf (stderr, "<prefix><msg>\n")` with `msg` taken as raw bytes.
pub(crate) fn eprint_msg(prefix: &str, msg: &[u8]) {
    let mut v = prefix.as_bytes().to_vec();
    v.extend_from_slice(msg);
    v.push(b'\n');
    eprint_bytes(&v);
}
