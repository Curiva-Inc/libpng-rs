//! Entry-point plumbing shared by every exported function: panic containment, error propagation to the
//! application's `longjmp`, and small helpers to read C strings / arrays.
use crate::ffi::*;
use crate::handles::*;
use rs_libpng::{Info, Png, PngError};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Raise `val` to the application: `png_longjmp(png_ptr, val)` semantics (guard of a running callback, then the
/// application's `jmp_buf`, else `abort()`). Never returns. Every local with a destructor must be gone already.
pub unsafe fn raise(p: png_structp, val: c_int) -> ! {
    let (f, buf) = if p.is_null() {
        (None, std::ptr::null_mut())
    } else {
        let c = &mut (*p).c;
        let buf = if c.jmp_size != 0 {
            c.jmp_buf.as_mut_ptr() as *mut c_void
        } else {
            std::ptr::null_mut()
        };
        (c.jmp_fn, buf)
    };
    crate::shim::png_rs_raise(p, f, buf, val)
}

/// Run `f` on the core of `p`. Errors become the longjmp value; a pending jump recorded by a warning handler is
/// raised after a successful call (DEVIATION in docs/deviations.md); a panic is reported and treated as `png_error`.
#[inline(never)]
pub unsafe fn run_core<T>(
    p: png_structp,
    f: impl FnOnce(&mut PngS) -> rs_libpng::Result<T>,
) -> Result<T, c_int> {
    let marker = 0u8;
    crate::shim::png_rs_trim(&marker as *const u8 as *const c_void);
    let s = &mut *p;
    match catch_unwind(AssertUnwindSafe(|| f(&mut *s))) {
        Ok(Ok(v)) => match (*p).png.pending_jump.take() {
            Some(j) => Err(j),
            None => Ok(v),
        },
        Ok(Err(e)) => Err(err_val(e)),
        Err(_) => {
            eprintln!("libpng-rs internal error: panic inside the Rust core");
            (*p).png.pending_jump = None;
            Err(1)
        }
    }
}

fn err_val(e: PngError) -> c_int {
    if e.longjmp_val == 0 {
        1
    } else {
        e.longjmp_val
    }
}

/// Entry point wrapper: NULL `p` returns `null_ret` (what the C returns for a NULL png_ptr).
#[inline]
pub unsafe fn api<T>(
    p: png_structp,
    null_ret: T,
    f: impl FnOnce(&mut PngS) -> rs_libpng::Result<T>,
) -> T {
    if p.is_null() {
        return null_ret;
    }
    match run_core(p, f) {
        Ok(v) => v,
        Err(val) => raise(p, val),
    }
}

/// Like [`api`] for functions that also need a non-NULL `info_ptr` (the C returns/does nothing when it is NULL).
#[inline]
pub unsafe fn api_info<T>(
    p: png_structp,
    ip: png_infop,
    null_ret: T,
    f: impl FnOnce(&mut Png, &mut InfoS) -> rs_libpng::Result<T>,
) -> T {
    if p.is_null() || ip.is_null() {
        return null_ret;
    }
    let ip2 = ip;
    api(p, null_ret, move |s| f(&mut s.png, &mut *ip2))
}

/// Infallible variant of [`api`].
#[inline]
pub unsafe fn get<T>(p: png_structp, null_ret: T, f: impl FnOnce(&Png) -> T) -> T {
    if p.is_null() {
        return null_ret;
    }
    f(&(*p).png)
}

/// Infallible getter needing the info.
#[inline]
pub unsafe fn get_info<T>(
    p: png_structp,
    ip: png_infop,
    null_ret: T,
    f: impl FnOnce(&Png, &mut InfoS) -> T,
) -> T {
    if p.is_null() || ip.is_null() {
        return null_ret;
    }
    f(&(*p).png, &mut *ip)
}

/// `strlen` + bytes of a C string (empty for NULL).
pub unsafe fn cstr_bytes<'a>(s: *const c_char) -> &'a [u8] {
    if s.is_null() {
        return &[];
    }
    std::slice::from_raw_parts(s.cast::<u8>(), libc::strlen(s))
}

pub unsafe fn cstr_opt<'a>(s: *const c_char) -> Option<&'a [u8]> {
    if s.is_null() {
        None
    } else {
        Some(cstr_bytes(s))
    }
}

/// `n` elements at `p` (empty for NULL or n <= 0).
pub unsafe fn slice_of<'a, T>(p: *const T, n: usize) -> &'a [T] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(p, n)
    }
}

pub unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        *p = v;
    }
}

/// NUL-terminated copy.
pub fn nul_terminated(s: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(s.len() + 1);
    v.extend_from_slice(s);
    v.push(0);
    v
}

/// The `Info` of a handle.
#[inline]
pub unsafe fn info_of<'a>(ip: png_infop) -> &'a mut Info {
    &mut (*ip).info
}

/// Mark the info as modified through the C API (invalidates handed-out views at the next getter).
#[inline]
pub unsafe fn touch(ip: png_infop) {
    if !ip.is_null() {
        (*ip).touch();
    }
}
