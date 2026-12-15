//! inflateBack* over `rs_zlib::InflateBack` (C: infback.c public API).
//!
//! DEVIATION: the Rust `InflateBack` owns its window (`2^windowBits` bytes); before every `out()` call the bytes
//! are copied into the caller's `window` buffer, which is what `out()` is handed, as in C (the caller's buffer is
//! not used as working memory in between).

use crate::stream::BACK_MAGIC;
use crate::{
    default_alloc, guard, intern, version_ok, z_stream, zalloc, zfree, Head, SIZEOF_INFLATE_STATE,
};
use rs_zlib::{consts::*, InflateBack};
use std::cell::Cell;
use std::os::raw::{c_char, c_int, c_uint, c_void};

/// C: zlib.h `in_func`
pub type in_func = Option<unsafe extern "C" fn(*mut c_void, *mut *const u8) -> c_uint>;
/// C: zlib.h `out_func`
pub type out_func = Option<unsafe extern "C" fn(*mut c_void, *mut u8, c_uint) -> c_int>;

pub(crate) struct BState {
    b: InflateBack,
    /// the caller's window buffer (`out()` is handed its start)
    window: *mut u8,
}

/// C: `inflate_mode` TYPE, the mode `inflateBack()` starts in
const MODE_TYPE: c_int = 16191;

unsafe fn bhead(strm: *mut z_stream) -> Option<*mut Head> {
    if strm.is_null() || (*strm).state.is_null() {
        return None;
    }
    let h = (*strm).state as *mut Head;
    // a deflate/inflate state carries another magic and is rejected here
    if (*h).magic != BACK_MAGIC || (*h).strm != strm {
        return None;
    }
    Some(h)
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
        let block = zalloc(strm, 1, SIZEOF_INFLATE_STATE) as *mut Head;
        if block.is_null() {
            return Z_MEM_ERROR;
        }
        let b = match InflateBack::new(window_bits) {
            Ok(b) => b,
            Err(e) => {
                zfree(strm, block as *mut c_void);
                return e;
            }
        };
        let mode = b.mode_code();
        let st = Box::new(BState { b, window });
        block.write(Head {
            strm,
            mode,
            magic: BACK_MAGIC,
            rs: Box::into_raw(st) as *mut c_void,
        });
        (*strm).state = block as *mut c_void;
        Z_OK
    })
}

/// C: `inflateBack`
#[no_mangle]
pub unsafe extern "C" fn inflateBack(
    strm: *mut z_stream,
    in_fn: in_func,
    in_desc: *mut c_void,
    out_fn: out_func,
    out_desc: *mut c_void,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(h) = bhead(strm) else {
            return Z_STREAM_ERROR;
        };
        let st = &mut *((*h).rs as *mut BState);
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
        // C: inflateBack() starts with state->mode = TYPE; a C `in()` callback may write state->mode (infcover.c)
        (*h).mode = MODE_TYPE;
        let poke = st.b.mode_poke();
        let window = st.window;
        let r = st.b.inflate_back(
            initial,
            |slot: &mut &[u8]| {
                let mut p: *const u8 = std::ptr::null();
                let n = in_fn(in_desc, &mut p);
                last.set((p, n));
                if (*h).mode != MODE_TYPE {
                    poke.store((*h).mode, std::sync::atomic::Ordering::Relaxed);
                    (*h).mode = MODE_TYPE;
                }
                *slot = if n == 0 || p.is_null() {
                    &[]
                } else {
                    std::slice::from_raw_parts(p, n as usize)
                };
                n
            },
            |w: &[u8]| {
                // C hands `out()` the caller's window (`state->window`): copy the bytes there
                std::ptr::copy_nonoverlapping(w.as_ptr(), window, w.len());
                out_fn(out_desc, window, w.len() as c_uint)
            },
        );
        let (p, n) = last.get();
        if r.in_failed {
            (*strm).next_in = std::ptr::null();
            (*strm).avail_in = 0;
        } else {
            (*strm).next_in = if p.is_null() {
                p
            } else {
                p.add((n - r.avail_in) as usize)
            };
            (*strm).avail_in = r.avail_in;
        }
        (*h).mode = st.b.mode_code();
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
        let Some(h) = bhead(strm) else {
            return Z_STREAM_ERROR;
        };
        if (*strm).zfree.is_none() {
            return Z_STREAM_ERROR;
        }
        let st = Box::from_raw((*h).rs as *mut BState);
        st.b.end();
        zfree(strm, h as *mut c_void);
        (*strm).state = std::ptr::null_mut();
        Z_OK
    })
}
