//! inflateBack* over `rs_zlib::InflateBack` (C: infback.c public API).
//!
//! DEVIATION: the caller's `window` argument of `inflateBackInit_` is only checked for non-NULL; the Rust
//! `InflateBack` owns its window (`2^windowBits` bytes) and passes slices of it to the `out` callback, so the
//! caller's window buffer is never written.

use crate::stream::BACK_MAGIC;
use crate::{default_alloc, guard, intern, version_ok, z_stream};
use rs_zlib::{consts::*, InflateBack};
use std::cell::Cell;
use std::os::raw::{c_char, c_int, c_uint, c_void};

/// C: zlib.h `in_func`
pub type in_func = Option<unsafe extern "C" fn(*mut c_void, *mut *const u8) -> c_uint>;
/// C: zlib.h `out_func`
pub type out_func = Option<unsafe extern "C" fn(*mut c_void, *mut u8, c_uint) -> c_int>;

#[repr(C)]
pub(crate) struct BState {
    magic: u32,
    strm: *mut z_stream,
    b: InflateBack,
}

unsafe fn bstate<'a>(strm: *mut z_stream) -> Option<&'a mut BState> {
    if strm.is_null() || (*strm).state.is_null() {
        return None;
    }
    let st = (*strm).state as *mut BState;
    // a deflate/inflate state carries another magic and is rejected here
    if *(st as *const u32) != BACK_MAGIC || (*st).strm != strm {
        return None;
    }
    Some(&mut *st)
}

/// C: `inflateBackInit_`
#[no_mangle]
pub unsafe extern "C" fn inflateBackInit_(
    strm: *mut z_stream,
    window_bits: c_int,
    window: *mut u8,
    version: *const c_char,
    stream_size: c_int,
) -> c_int {
    guard(Z_MEM_ERROR, || {
        if !version_ok(version, stream_size) {
            return Z_VERSION_ERROR;
        }
        if strm.is_null() || window.is_null() || !(8..=15).contains(&window_bits) {
            return Z_STREAM_ERROR;
        }
        (*strm).msg = std::ptr::null();
        default_alloc(strm);
        let b = match InflateBack::new(window_bits) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let st = Box::new(BState { magic: BACK_MAGIC, strm, b });
        (*strm).state = Box::into_raw(st) as *mut c_void;
        Z_OK
    })
}

/// C: `inflateBack`
#[no_mangle]
pub unsafe extern "C" fn inflateBack(strm: *mut z_stream, in_fn: in_func, in_desc: *mut c_void, out_fn: out_func, out_desc: *mut c_void) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = bstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let (Some(in_fn), Some(out_fn)) = (in_fn, out_fn) else {
            return Z_STREAM_ERROR;
        };
        let (mut first_ptr, mut first_len) = ((*strm).next_in, (*strm).avail_in);
        if first_ptr.is_null() {
            first_len = 0;
            first_ptr = std::ptr::NonNull::dangling().as_ptr();
        }
        let initial: &[u8] = std::slice::from_raw_parts(first_ptr, first_len as usize);
        // the chunk `in()` handed out last, to compute strm->next_in on return
        let last: Cell<(*const u8, c_uint)> = Cell::new((first_ptr, first_len));
        let r = st.b.inflate_back(
            initial,
            |slot: &mut &[u8]| {
                let mut p: *const u8 = std::ptr::null();
                let n = in_fn(in_desc, &mut p);
                last.set((p, n));
                *slot = if n == 0 || p.is_null() { &[] } else { std::slice::from_raw_parts(p, n as usize) };
                n
            },
            |w: &[u8]| out_fn(out_desc, w.as_ptr() as *mut u8, w.len() as c_uint),
        );
        let (p, n) = last.get();
        if r.in_failed {
            (*strm).next_in = std::ptr::null();
            (*strm).avail_in = 0;
        } else {
            (*strm).next_in = if p.is_null() { p } else { p.add((n - r.avail_in) as usize) };
            (*strm).avail_in = r.avail_in;
        }
        if let Some(m) = st.b.msg() {
            (*strm).msg = intern(&m);
        }
        r.ret
    })
}

/// C: `inflateBackEnd`
#[no_mangle]
pub unsafe extern "C" fn inflateBackEnd(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = bstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let st: *mut BState = st;
        (*strm).state = std::ptr::null_mut();
        let b = Box::from_raw(st);
        b.b.end();
        Z_OK
    })
}
