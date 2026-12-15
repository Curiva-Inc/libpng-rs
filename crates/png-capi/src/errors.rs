//! pngerror.c exports: `png_error` family, `png_longjmp`, `png_set_longjmp_fn`, `png_set_error_fn`.
//!
//! The error entry points run the user's handler through the core (`Png::error`), which calls it via the shim guard
//! wrapper (see `callbacks::error_closure`), then the default handler; the resulting `PngError` is raised to the
//! application after all Rust locals are dropped.
use crate::callbacks::*;
use crate::ffi::*;
use crate::handles::*;
use crate::util::*;
use std::io::Write;
use std::os::raw::{c_char, c_int, c_void};

/// Error path with no usable png_struct: `png_default_error` + `png_longjmp(NULL)` = abort.
unsafe fn null_png_error(prefix: &str, msg: *const c_char) -> ! {
    let m = cstr_bytes(msg);
    let mut out = Vec::new();
    out.extend_from_slice(prefix.as_bytes());
    out.extend_from_slice(m);
    out.push(b'\n');
    let _ = std::io::stderr().write_all(&out);
    drop(out);
    libc::abort()
}

// C: pngerror.c:png_error
#[no_mangle]
pub unsafe extern "C" fn png_error(png_ptr: png_structp, error_message: *const c_char) -> ! {
    if png_ptr.is_null() {
        null_png_error("libpng error: ", error_message);
    }
    let val = match run_core(png_ptr, |s| -> rs_libpng::Result<()> {
        Err(s.png.error(cstr_bytes(error_message)))
    }) {
        Err(v) => v,
        Ok(()) => 1,
    };
    raise(png_ptr, val)
}

// C: pngerror.c:png_err
#[no_mangle]
pub unsafe extern "C" fn png_err(png_ptr: png_structp) -> ! {
    png_error(png_ptr, b"\0".as_ptr() as *const c_char)
}

// C: pngerror.c:png_chunk_error
#[no_mangle]
pub unsafe extern "C" fn png_chunk_error(png_ptr: png_structp, error_message: *const c_char) -> ! {
    if png_ptr.is_null() {
        null_png_error("libpng error: ", error_message);
    }
    let val = match run_core(png_ptr, |s| -> rs_libpng::Result<()> {
        Err(s.png.chunk_error(cstr_bytes(error_message)))
    }) {
        Err(v) => v,
        Ok(()) => 1,
    };
    raise(png_ptr, val)
}

// C: pngerror.c:png_warning
#[no_mangle]
pub unsafe extern "C" fn png_warning(png_ptr: png_structp, warning_message: *const c_char) {
    if png_ptr.is_null() {
        let m = cstr_bytes(warning_message);
        let mut out = b"libpng warning: ".to_vec();
        out.extend_from_slice(m);
        out.push(b'\n');
        let _ = std::io::stderr().write_all(&out);
        return;
    }
    api(png_ptr, (), |s| {
        s.png.warning(cstr_bytes(warning_message));
        Ok(())
    })
}

// C: pngerror.c:png_chunk_warning
#[no_mangle]
pub unsafe extern "C" fn png_chunk_warning(png_ptr: png_structp, warning_message: *const c_char) {
    if png_ptr.is_null() {
        png_warning(png_ptr, warning_message);
        return;
    }
    api(png_ptr, (), |s| {
        s.png.chunk_warning(cstr_bytes(warning_message));
        Ok(())
    })
}

// C: pngerror.c:png_benign_error
#[no_mangle]
pub unsafe extern "C" fn png_benign_error(png_ptr: png_structp, error_message: *const c_char) {
    if png_ptr.is_null() {
        png_error(png_ptr, error_message);
    }
    api(png_ptr, (), |s| {
        s.png.benign_error(cstr_bytes(error_message))
    })
}

// C: pngerror.c:png_chunk_benign_error
#[no_mangle]
pub unsafe extern "C" fn png_chunk_benign_error(
    png_ptr: png_structp,
    error_message: *const c_char,
) {
    if png_ptr.is_null() {
        png_error(png_ptr, error_message);
    }
    api(png_ptr, (), |s| {
        s.png.chunk_benign_error(cstr_bytes(error_message))
    })
}

// C: pngerror.c:png_set_benign_errors
#[no_mangle]
pub unsafe extern "C" fn png_set_benign_errors(png_ptr: png_structp, allowed: c_int) {
    api(png_ptr, (), |s| {
        s.png.set_benign_errors(allowed);
        Ok(())
    })
}

// C: pngerror.c:png_longjmp
#[no_mangle]
pub unsafe extern "C" fn png_longjmp(png_ptr: png_structp, val: c_int) -> ! {
    raise(png_ptr, val)
}

// C: pngerror.c:png_set_longjmp_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_longjmp_fn(
    png_ptr: png_structp,
    longjmp_fn: png_longjmp_ptr,
    jmp_buf_size: usize,
) -> *mut c_void {
    if png_ptr.is_null() {
        return std::ptr::null_mut();
    }
    // The only paths that can raise (png_warning with a user handler that longjmps) are handled through `api`.
    let size_ok = {
        let c = &mut (*png_ptr).c;
        if c.jmp_size == 0 {
            let words = (jmp_buf_size.max(1) + 15) / 16;
            c.jmp_buf = vec![0u128; words];
            c.jmp_size = jmp_buf_size.max(1);
            true
        } else {
            c.jmp_size == jmp_buf_size.max(1)
        }
    };
    if !size_ok {
        api(png_ptr, (), |s| {
            s.png.warning("Application jmp_buf size changed");
            Ok(())
        });
        return std::ptr::null_mut();
    }
    let c = &mut (*png_ptr).c;
    c.jmp_fn = longjmp_fn;
    c.jmp_buf.as_mut_ptr() as *mut c_void
}

// C: pngerror.c:png_set_error_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_error_fn(
    png_ptr: png_structp,
    error_ptr: *mut c_void,
    error_fn: png_error_ptr,
    warning_fn: png_error_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    let ef = error_fn.map(|f| error_closure(f, png_ptr));
    let wf = warning_fn.map(|f| warning_closure(f, png_ptr));
    (*png_ptr).png.set_error_fn(error_ptr as usize, ef, wf);
}

// C: pngerror.c:png_get_error_ptr
#[no_mangle]
pub unsafe extern "C" fn png_get_error_ptr(png_ptr: png_structp) -> *mut c_void {
    if png_ptr.is_null() {
        return std::ptr::null_mut();
    }
    (*png_ptr).png.get_error_ptr() as *mut c_void
}

// C: pngerror.c:png_set_strip_error_numbers (PNG_ERROR_NUMBERS_SUPPORTED only; a no-op in libpng 1.6)
#[no_mangle]
pub unsafe extern "C" fn png_set_strip_error_numbers(_png_ptr: png_structp, _strip_mode: u32) {}
