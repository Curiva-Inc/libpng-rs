//! deflate*/inflate* entry points over `rs_zlib::{Deflater, Inflater}` (C: deflate.c / inflate.c public API).
//!
//! All functions here are `unsafe extern "C"` with the contract of their zlib.h prototype; the bodies run in an
//! implicit unsafe context whose only operations are reads/writes of the caller's `z_stream` / `gz_header` and
//! slices built from the caller's `next_in/avail_in/next_out/avail_out` (valid by the zlib API contract).

use crate::{
    default_alloc, err_msg_c, guard, gz_header, head_of, intern, version_ok, z_stream, zalloc,
    zfree, Head, SIZEOF_DEFLATE_STATE, SIZEOF_INFLATE_STATE,
};
use rs_zlib::{consts::*, Deflater, GzHeader, Inflater};
use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr::null;

pub(crate) const DEFLATE_MAGIC: u32 = 0x5a44_4546;
pub(crate) const INFLATE_MAGIC: u32 = 0x5a49_4e46;
pub(crate) const BACK_MAGIC: u32 = 0x5a42_4143;

/// The Rust side of `strm->state` of a deflate stream (the block `strm->state` points at is a `Head`).
pub(crate) struct DState {
    d: Deflater,
    /// the zalloc'd buffers of the C `deflate_state` (window, prev, head, pending_buf), in allocation order; the
    /// data lives in the `Deflater`, these only make the allocator see the C library's requests
    shadow: [*mut c_void; 4],
}

/// The Rust side of `strm->state` of an inflate stream.
pub(crate) struct IState {
    i: Inflater,
    /// the caller's `gz_header` registered by `inflateGetHeader` (C: `state->head`)
    head: *mut gz_header,
    /// the caller's original buffers (C nulls `head->extra/name/comment` when the field is absent)
    h_extra: *mut u8,
    h_name: *mut u8,
    h_comment: *mut u8,
    /// header complete and copied back: stop touching the caller's struct
    head_done: bool,
    /// the zalloc'd window of the C `inflate_state` (`1 << wbits` bytes; data lives in the `Inflater`)
    shadow_window: *mut c_void,
    /// the `mode` value this layer last wrote into the C-visible state block
    last_mode: c_int,
}

// C: deflate.c:deflateStateCheck
unsafe fn dstate<'a>(strm: *mut z_stream) -> Option<&'a mut DState> {
    let h = head_of(strm, DEFLATE_MAGIC)?;
    let st = &mut *((*h).rs as *mut DState);
    // the counters are plain fields of the caller's z_stream in C (gzappend.c assigns adler and total_in)
    st.d.set_stream_counters(
        (*strm).total_in as u64,
        (*strm).total_out as u64,
        (*strm).adler as u64,
    );
    Some(st)
}

/// Access to the Rust state of an inflate stream. Before the call the `mode` of the C-visible block is taken
/// over when a C program changed it; after it (on drop) the block shows the current mode again and a window
/// the Rust state freed is freed through the caller's `zfree` too.
pub(crate) struct IGuard<'a> {
    st: &'a mut IState,
    blk: *mut Head,
}

impl std::ops::Deref for IGuard<'_> {
    type Target = IState;
    fn deref(&self) -> &IState {
        self.st
    }
}

impl std::ops::DerefMut for IGuard<'_> {
    fn deref_mut(&mut self) -> &mut IState {
        self.st
    }
}

impl Drop for IGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: `head` is the live state block of the stream (checked when the guard was made).
        unsafe {
            if !self.st.shadow_window.is_null() && !self.st.i.window_allocated() {
                zfree((*self.blk).strm, self.st.shadow_window);
                self.st.shadow_window = std::ptr::null_mut();
            }
            (*self.blk).mode = self.st.i.mode_code();
            self.st.last_mode = (*self.blk).mode;
        }
    }
}

// C: inflate.c:inflateStateCheck (mode range included)
unsafe fn istate<'a>(strm: *mut z_stream) -> Option<IGuard<'a>> {
    let h = head_of(strm, INFLATE_MAGIC)?;
    if (*h).mode < 16180 || (*h).mode > 16211 {
        return None;
    }
    let st = &mut *((*h).rs as *mut IState);
    if (*h).mode != st.last_mode {
        // a C program wrote `state->mode`
        st.i.set_mode_code((*h).mode);
    }
    st.i.set_stream_counters(
        (*strm).total_in as u64,
        (*strm).total_out as u64,
        (*strm).adler as u64,
    );
    Some(IGuard { st, blk: h })
}

unsafe fn in_slice<'a>(p: *const u8, n: c_uint) -> &'a [u8] {
    if n == 0 || p.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(p, n as usize)
    }
}

unsafe fn out_slice<'a>(p: *mut u8, n: c_uint) -> &'a mut [u8] {
    if n == 0 || p.is_null() {
        &mut []
    } else {
        std::slice::from_raw_parts_mut(p, n as usize)
    }
}

unsafe fn advance(strm: *mut z_stream, used_in: usize, used_out: usize) {
    (*strm).next_in = (*strm).next_in.add(used_in);
    (*strm).avail_in -= used_in as c_uint;
    (*strm).next_out = (*strm).next_out.add(used_out);
    (*strm).avail_out -= used_out as c_uint;
}

// Copies the counters of the Rust state into the C stream. `msg` is only written when the Rust message changed
// (zlib keeps `strm->msg` until the next error or reset); resets clear it explicitly through `msg_before`.
unsafe fn sync_d(strm: *mut z_stream, d: &Deflater, msg_before: &Option<String>) {
    (*strm).total_in = d.total_in() as c_ulong;
    (*strm).total_out = d.total_out() as c_ulong;
    (*strm).adler = d.adler() as c_ulong;
    (*strm).data_type = d.data_type();
    let m = d.msg();
    if m != *msg_before {
        (*strm).msg = m.map_or(null(), |s| intern(&s));
    }
}

unsafe fn sync_i(strm: *mut z_stream, i: &Inflater, msg_before: &Option<String>) {
    (*strm).total_in = i.total_in() as c_ulong;
    (*strm).total_out = i.total_out() as c_ulong;
    (*strm).adler = i.adler() as c_ulong;
    (*strm).data_type = i.data_type();
    let m = i.msg();
    if m != *msg_before {
        (*strm).msg = m.map_or(null(), |s| intern(&s));
    }
}

// ERR_RETURN(strm, err) of deflate.c
unsafe fn err_return(strm: *mut z_stream, err: c_int) -> c_int {
    (*strm).msg = err_msg_c(err);
    err
}

// ------------------------------------------------------------------------------------------------ deflate

/// C: `deflateInit2_` (`deflateInit_` below passes the default parameters)
#[no_mangle]
pub unsafe extern "C" fn deflateInit2_(
    strm: *mut z_stream,
    level: c_int,
    method: c_int,
    window_bits: c_int,
    mem_level: c_int,
    strategy: c_int,
    version: *const c_char,
    stream_size: c_int,
) -> c_int {
    guard(Z_MEM_ERROR, || {
        if !version_ok(version, stream_size) {
            return Z_VERSION_ERROR;
        }
        if strm.is_null() {
            return Z_STREAM_ERROR;
        }
        (*strm).msg = null();
        default_alloc(strm);
        let d = match Deflater::new(level, method, window_bits, mem_level, strategy) {
            Ok(d) => d,
            Err(e) => return e,
        };
        // the allocations of deflateInit2_: the state, then window, prev, head, pending_buf
        let block = zalloc(strm, 1, SIZEOF_DEFLATE_STATE) as *mut Head;
        if block.is_null() {
            return Z_MEM_ERROR;
        }
        let (w, h, l) = d.alloc_dims();
        let shadow = [
            zalloc(strm, w, 2),
            zalloc(strm, w, 2),
            zalloc(strm, h, 2),
            zalloc(strm, l, 4),
        ];
        if shadow.iter().any(|p| p.is_null()) {
            // C: status = FINISH_STATE, msg = ERR_MSG(Z_MEM_ERROR), deflateEnd()
            for p in shadow.iter().rev() {
                zfree(strm, *p);
            }
            zfree(strm, block as *mut c_void);
            (*strm).state = std::ptr::null_mut();
            (*strm).msg = err_msg_c(Z_MEM_ERROR);
            return Z_MEM_ERROR;
        }
        let st = Box::new(DState { d, shadow });
        // deflateReset() of the C init: counters, adler and data_type start from the fresh Rust state
        sync_d(strm, &st.d, &None);
        block.write(Head {
            strm,
            mode: 42,
            magic: DEFLATE_MAGIC,
            rs: Box::into_raw(st) as *mut c_void,
        });
        (*strm).state = block as *mut c_void;
        Z_OK
    })
}

/// C: `deflateInit_` (`deflateInit` macro)
#[no_mangle]
pub unsafe extern "C" fn deflateInit_(
    strm: *mut z_stream,
    level: c_int,
    version: *const c_char,
    stream_size: c_int,
) -> c_int {
    deflateInit2_(
        strm,
        level,
        Z_DEFLATED,
        MAX_WBITS,
        DEF_MEM_LEVEL,
        Z_DEFAULT_STRATEGY,
        version,
        stream_size,
    )
}

/// C: `deflateEnd`
#[no_mangle]
pub unsafe extern "C" fn deflateEnd(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(h) = head_of(strm, DEFLATE_MAGIC) else {
            return Z_STREAM_ERROR;
        };
        (*strm).state = std::ptr::null_mut();
        let st = Box::from_raw((*h).rs as *mut DState);
        // C: TRY_FREE(pending_buf, head, prev, window), ZFREE(state)
        for p in st.shadow.iter().rev() {
            zfree(strm, *p);
        }
        zfree(strm, h as *mut c_void);
        st.d.end()
    })
}

/// C: `deflate`
#[no_mangle]
pub unsafe extern "C" fn deflate(strm: *mut z_stream, flush: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        if !(0..=Z_BLOCK).contains(&flush) {
            return Z_STREAM_ERROR;
        }
        if (*strm).next_out.is_null() || ((*strm).avail_in != 0 && (*strm).next_in.is_null()) {
            return err_return(strm, Z_STREAM_ERROR);
        }
        let before = st.d.msg();
        let input = in_slice((*strm).next_in, (*strm).avail_in);
        let output = out_slice((*strm).next_out, (*strm).avail_out);
        let (ret, ci, co) = st.d.deflate(input, output, flush);
        advance(strm, ci, co);
        sync_d(strm, &st.d, &before);
        ret
    })
}

/// C: `deflateSetDictionary`
#[no_mangle]
pub unsafe extern "C" fn deflateSetDictionary(
    strm: *mut z_stream,
    dictionary: *const u8,
    dict_length: c_uint,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        if dictionary.is_null() {
            return Z_STREAM_ERROR;
        }
        let before = st.d.msg();
        let r = st.d.set_dictionary(in_slice(dictionary, dict_length));
        sync_d(strm, &st.d, &before);
        r
    })
}

/// C: `deflateGetDictionary`
#[no_mangle]
pub unsafe extern "C" fn deflateGetDictionary(
    strm: *mut z_stream,
    dictionary: *mut u8,
    dict_length: *mut c_uint,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let (r, v) = st.d.get_dictionary();
        if r != Z_OK {
            return r;
        }
        if !dictionary.is_null() && !v.is_empty() {
            std::ptr::copy_nonoverlapping(v.as_ptr(), dictionary, v.len());
        }
        if !dict_length.is_null() {
            *dict_length = v.len() as c_uint;
        }
        Z_OK
    })
}

/// C: `deflateCopy`
#[no_mangle]
pub unsafe extern "C" fn deflateCopy(dest: *mut z_stream, source: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(ss) = dstate(source) else {
            return Z_STREAM_ERROR;
        };
        if dest.is_null() {
            return Z_STREAM_ERROR;
        }
        let copy = match ss.d.copy() {
            Ok(c) => c,
            Err(e) => return e,
        };
        // zmemcpy(dest, source, sizeof(z_stream)) then the new state
        std::ptr::copy_nonoverlapping(source as *const z_stream, dest, 1);
        let block = zalloc(dest, 1, SIZEOF_DEFLATE_STATE) as *mut Head;
        if block.is_null() {
            return Z_MEM_ERROR;
        }
        let (w, h, l) = copy.alloc_dims();
        let shadow = [
            zalloc(dest, w, 2),
            zalloc(dest, w, 2),
            zalloc(dest, h, 2),
            zalloc(dest, l, 4),
        ];
        if shadow.iter().any(|p| p.is_null()) {
            for p in shadow.iter().rev() {
                zfree(dest, *p);
            }
            zfree(dest, block as *mut c_void);
            (*dest).state = std::ptr::null_mut();
            return Z_MEM_ERROR;
        }
        let st = Box::new(DState { d: copy, shadow });
        block.write(Head {
            strm: dest,
            mode: 42,
            magic: DEFLATE_MAGIC,
            rs: Box::into_raw(st) as *mut c_void,
        });
        (*dest).state = block as *mut c_void;
        Z_OK
    })
}

/// C: `deflateResetKeep`
#[no_mangle]
pub unsafe extern "C" fn deflateResetKeep(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let r = st.d.reset_keep();
        (*strm).msg = null();
        sync_d(strm, &st.d, &None);
        r
    })
}

/// C: `deflateReset`
#[no_mangle]
pub unsafe extern "C" fn deflateReset(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let r = st.d.reset();
        (*strm).msg = null();
        sync_d(strm, &st.d, &None);
        r
    })
}

/// C: `deflateParams`
#[no_mangle]
pub unsafe extern "C" fn deflateParams(
    strm: *mut z_stream,
    level: c_int,
    strategy: c_int,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let before = st.d.msg();
        let input = in_slice((*strm).next_in, (*strm).avail_in);
        let output = out_slice((*strm).next_out, (*strm).avail_out);
        let (r, ci, co) = st.d.params(level, strategy, input, output);
        advance(strm, ci, co);
        sync_d(strm, &st.d, &before);
        r
    })
}

/// C: `deflateTune`
#[no_mangle]
pub unsafe extern "C" fn deflateTune(
    strm: *mut z_stream,
    good_length: c_int,
    max_lazy: c_int,
    nice_length: c_int,
    max_chain: c_int,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.d.tune(good_length, max_lazy, nice_length, max_chain)
    })
}

/// C: `deflateBound`
#[no_mangle]
pub unsafe extern "C" fn deflateBound(strm: *mut z_stream, source_len: c_ulong) -> c_ulong {
    guard(0, || {
        let source_len = source_len as u64;
        match dstate(strm) {
            Some(st) => st.d.bound(source_len) as c_ulong,
            None => {
                // C: deflate.c:deflateBound, "if can't get parameters, return larger bound plus a zlib wrapper"
                let fixedlen =
                    source_len + (source_len >> 3) + (source_len >> 8) + (source_len >> 9) + 4;
                let storelen =
                    source_len + (source_len >> 5) + (source_len >> 7) + (source_len >> 11) + 7;
                (fixedlen.max(storelen) + 6) as c_ulong
            }
        }
    })
}

/// C: `deflatePending`
#[no_mangle]
pub unsafe extern "C" fn deflatePending(
    strm: *mut z_stream,
    pending: *mut c_uint,
    bits: *mut c_int,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let (r, p, b) = st.d.pending();
        if !pending.is_null() {
            *pending = p;
        }
        if !bits.is_null() {
            *bits = b;
        }
        r
    })
}

/// C: `deflatePrime`
#[no_mangle]
pub unsafe extern "C" fn deflatePrime(strm: *mut z_stream, bits: c_int, value: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.d.prime(bits, value)
    })
}

/// C: `deflateSetHeader`. The header is snapshotted when this is called (zlib keeps the pointer and reads the
/// caller's buffers while the header is written); a NULL `head` leaves the stream's header unchanged.
#[no_mangle]
pub unsafe extern "C" fn deflateSetHeader(strm: *mut z_stream, head: *mut gz_header) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        if head.is_null() {
            // C stores NULL (= default header); the Rust API has no "no header" value, so only the wrap check of
            // the C is reproduced (probe on a copy) and the stream's header stays as it is
            return st.d.clone().set_header(GzHeader::default());
        }
        let c = &*head;
        let cstr = |p: *mut u8| -> Option<Vec<u8>> {
            if p.is_null() {
                None
            } else {
                Some(
                    std::ffi::CStr::from_ptr(p as *const c_char)
                        .to_bytes()
                        .to_vec(),
                )
            }
        };
        let h = GzHeader {
            text: c.text,
            time: c.time as u64,
            xflags: c.xflags,
            os: c.os,
            extra: if c.extra.is_null() {
                None
            } else {
                Some(in_slice(c.extra, c.extra_len).to_vec())
            },
            extra_len: c.extra_len,
            extra_max: 0,
            name: cstr(c.name),
            name_max: 0,
            comment: cstr(c.comment),
            comm_max: 0,
            hcrc: c.hcrc,
            done: 0,
        };
        st.d.set_header(h)
    })
}

// ------------------------------------------------------------------------------------------------ inflate

/// C: `inflateInit2_`
#[no_mangle]
pub unsafe extern "C" fn inflateInit2_(
    strm: *mut z_stream,
    window_bits: c_int,
    version: *const c_char,
    stream_size: c_int,
) -> c_int {
    guard(Z_MEM_ERROR, || {
        if !version_ok(version, stream_size) {
            return Z_VERSION_ERROR;
        }
        if strm.is_null() {
            return Z_STREAM_ERROR;
        }
        (*strm).msg = null();
        default_alloc(strm);
        let block = zalloc(strm, 1, SIZEOF_INFLATE_STATE) as *mut Head;
        if block.is_null() {
            return Z_MEM_ERROR;
        }
        let i = match Inflater::new(window_bits) {
            Ok(i) => i,
            Err(e) => {
                zfree(strm, block as *mut c_void);
                (*strm).state = std::ptr::null_mut();
                return e;
            }
        };
        let mode = i.mode_code();
        sync_i(strm, &i, &None);
        let st = Box::new(IState {
            i,
            head: std::ptr::null_mut(),
            h_extra: std::ptr::null_mut(),
            h_name: std::ptr::null_mut(),
            h_comment: std::ptr::null_mut(),
            head_done: false,
            shadow_window: std::ptr::null_mut(),
            last_mode: mode,
        });
        block.write(Head {
            strm,
            mode,
            magic: INFLATE_MAGIC,
            rs: Box::into_raw(st) as *mut c_void,
        });
        (*strm).state = block as *mut c_void;
        Z_OK
    })
}

/// C: `inflateInit_` (`inflateInit` macro)
#[no_mangle]
pub unsafe extern "C" fn inflateInit_(
    strm: *mut z_stream,
    version: *const c_char,
    stream_size: c_int,
) -> c_int {
    inflateInit2_(strm, MAX_WBITS, version, stream_size)
}

/// C: `inflateEnd`
#[no_mangle]
pub unsafe extern "C" fn inflateEnd(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(g) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let h = g.blk;
        std::mem::forget(g);
        let st = Box::from_raw((*h).rs as *mut IState);
        // C: if (state->window) ZFREE(window); ZFREE(state)
        zfree(strm, st.shadow_window);
        zfree(strm, h as *mut c_void);
        (*strm).state = std::ptr::null_mut();
        Z_OK
    })
}

// Copies the header fields the Rust inflater has filled in so far into the caller's `gz_header` and its buffers
// (zlib writes them straight into the caller's memory while inflating).
unsafe fn sync_head(st: &mut IState) {
    if st.head.is_null() || st.head_done {
        return;
    }
    let Some(h) = st.i.header() else {
        return;
    };
    let c = st.head;
    (*c).text = h.text;
    (*c).time = h.time as c_ulong;
    (*c).xflags = h.xflags;
    (*c).os = h.os;
    (*c).extra_len = h.extra_len;
    (*c).hcrc = h.hcrc;
    (*c).done = h.done;
    let put = |dst: *mut u8, v: &Option<Vec<u8>>, max: c_uint, field: &mut *mut u8| match v {
        Some(v) => {
            if !dst.is_null() {
                let n = v.len().min(max as usize);
                std::ptr::copy_nonoverlapping(v.as_ptr(), dst, n);
            }
        }
        None => *field = std::ptr::null_mut(),
    };
    put(st.h_extra, &h.extra, (*c).extra_max, &mut (*c).extra);
    put(st.h_name, &h.name, (*c).name_max, &mut (*c).name);
    put(st.h_comment, &h.comment, (*c).comm_max, &mut (*c).comment);
    if h.done != 0 {
        st.head_done = true;
    }
}

/// C: `inflate`
#[no_mangle]
pub unsafe extern "C" fn inflate(strm: *mut z_stream, flush: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        if (*strm).next_out.is_null() || ((*strm).next_in.is_null() && (*strm).avail_in != 0) {
            return Z_STREAM_ERROR;
        }
        let before = st.i.msg();
        let saved = (
            (*strm).total_in as u64,
            (*strm).total_out as u64,
            (*strm).adler as u64,
            (*strm).data_type,
        );
        let win_before = st.i.window_allocated();
        let input = in_slice((*strm).next_in, (*strm).avail_in);
        let output = out_slice((*strm).next_out, (*strm).avail_out);
        let (ret, ci, co) = st.i.inflate(input, output, flush);
        advance(strm, ci, co);
        if !win_before && st.i.window_allocated() {
            // C: updatewindow() allocates the window at inf_leave; when that fails inflate() returns Z_MEM_ERROR
            // before it updates the stream counters
            let p = zalloc(strm, 1u32 << st.i.window_bits(), 1);
            if p.is_null() {
                let hd = st.i.havedict();
                st.i.fail_window_alloc(saved, hd);
                return Z_MEM_ERROR;
            }
            st.shadow_window = p;
        }
        sync_i(strm, &st.i, &before);
        sync_head(&mut st);
        ret
    })
}

/// C: `inflateSetDictionary`
#[no_mangle]
pub unsafe extern "C" fn inflateSetDictionary(
    strm: *mut z_stream,
    dictionary: *const u8,
    dict_length: c_uint,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let before = st.i.msg();
        let win_before = st.i.window_allocated();
        let hd = st.i.havedict();
        let saved = (
            st.i.total_in(),
            st.i.total_out(),
            st.i.adler(),
            st.i.data_type(),
        );
        let r = st.i.set_dictionary(in_slice(dictionary, dict_length));
        if r == Z_OK && !win_before && st.i.window_allocated() {
            // C: updatewindow() allocation failure: mode = MEM, Z_MEM_ERROR
            let p = zalloc(strm, 1u32 << st.i.window_bits(), 1);
            if p.is_null() {
                st.i.fail_window_alloc(saved, hd);
                return Z_MEM_ERROR;
            }
            st.shadow_window = p;
        }
        sync_i(strm, &st.i, &before);
        r
    })
}

/// C: `inflateGetDictionary`
#[no_mangle]
pub unsafe extern "C" fn inflateGetDictionary(
    strm: *mut z_stream,
    dictionary: *mut u8,
    dict_length: *mut c_uint,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let (r, v) = st.i.get_dictionary(usize::MAX);
        if r != Z_OK {
            return r;
        }
        if !v.is_empty() && !dictionary.is_null() {
            std::ptr::copy_nonoverlapping(v.as_ptr(), dictionary, v.len());
        }
        if !dict_length.is_null() {
            *dict_length = v.len() as c_uint;
        }
        Z_OK
    })
}

/// C: `inflateSync`
#[no_mangle]
pub unsafe extern "C" fn inflateSync(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let before = st.i.msg();
        let input = in_slice((*strm).next_in, (*strm).avail_in);
        let (r, used) = st.i.sync(input);
        (*strm).next_in = (*strm).next_in.add(used);
        (*strm).avail_in -= used as c_uint;
        // inflateReset() inside a successful sync clears msg and the registered header
        if r == Z_OK {
            (*strm).msg = null();
            st.head = std::ptr::null_mut();
        }
        sync_i(strm, &st.i, &before);
        r
    })
}

/// C: `inflateSyncPoint`
#[no_mangle]
pub unsafe extern "C" fn inflateSyncPoint(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.sync_point()
    })
}

/// C: `inflateCopy`
#[no_mangle]
pub unsafe extern "C" fn inflateCopy(dest: *mut z_stream, source: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut ss) = istate(source) else {
            return Z_STREAM_ERROR;
        };
        if dest.is_null() {
            return Z_STREAM_ERROR;
        }
        // C: allocate the new state, then (when the source has a window) a window of the same size
        let block = zalloc(source, 1, SIZEOF_INFLATE_STATE) as *mut Head;
        if block.is_null() {
            return Z_MEM_ERROR;
        }
        let mut shadow_window = std::ptr::null_mut();
        if !ss.shadow_window.is_null() {
            shadow_window = zalloc(source, 1u32 << ss.i.window_bits(), 1);
            if shadow_window.is_null() {
                zfree(source, block as *mut c_void);
                return Z_MEM_ERROR;
            }
        }
        let copy = match ss.i.copy() {
            Ok(c) => c,
            Err(e) => {
                zfree(source, shadow_window);
                zfree(source, block as *mut c_void);
                return e;
            }
        };
        std::ptr::copy_nonoverlapping(source as *const z_stream, dest, 1);
        let mode = copy.mode_code();
        let st = Box::new(IState {
            i: copy,
            head: ss.head,
            h_extra: ss.h_extra,
            h_name: ss.h_name,
            h_comment: ss.h_comment,
            head_done: ss.head_done,
            shadow_window,
            last_mode: mode,
        });
        block.write(Head {
            strm: dest,
            mode,
            magic: INFLATE_MAGIC,
            rs: Box::into_raw(st) as *mut c_void,
        });
        (*dest).state = block as *mut c_void;
        Z_OK
    })
}

/// C: `inflateResetKeep`
#[no_mangle]
pub unsafe extern "C" fn inflateResetKeep(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let r = st.i.reset_keep();
        st.head = std::ptr::null_mut();
        (*strm).msg = null();
        sync_i(strm, &st.i, &None);
        r
    })
}

/// C: `inflateReset`
#[no_mangle]
pub unsafe extern "C" fn inflateReset(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let r = st.i.reset();
        st.head = std::ptr::null_mut();
        (*strm).msg = null();
        sync_i(strm, &st.i, &None);
        r
    })
}

/// C: `inflateReset2`
#[no_mangle]
pub unsafe extern "C" fn inflateReset2(strm: *mut z_stream, window_bits: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let r = st.i.reset2(window_bits);
        if r == Z_OK {
            st.head = std::ptr::null_mut();
            (*strm).msg = null();
            sync_i(strm, &st.i, &None);
        }
        r
    })
}

/// C: `inflatePrime`
#[no_mangle]
pub unsafe extern "C" fn inflatePrime(strm: *mut z_stream, bits: c_int, value: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.prime(bits, value)
    })
}

/// C: `inflateMark`
#[no_mangle]
pub unsafe extern "C" fn inflateMark(strm: *mut z_stream) -> c_long {
    guard(-(1 << 16), || {
        let Some(mut st) = istate(strm) else {
            return -(1 << 16);
        };
        st.i.mark() as c_long
    })
}

/// C: `inflateGetHeader`
#[no_mangle]
pub unsafe extern "C" fn inflateGetHeader(strm: *mut z_stream, head: *mut gz_header) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        if head.is_null() {
            return Z_STREAM_ERROR; // C dereferences head->done: not a valid call
        }
        let c = &mut *head;
        let h = GzHeader {
            extra: if c.extra.is_null() {
                None
            } else {
                Some(Vec::new())
            },
            extra_max: c.extra_max,
            name: if c.name.is_null() {
                None
            } else {
                Some(Vec::new())
            },
            name_max: c.name_max,
            comment: if c.comment.is_null() {
                None
            } else {
                Some(Vec::new())
            },
            comm_max: c.comm_max,
            ..GzHeader::default()
        };
        let r = st.i.get_header(h);
        if r == Z_OK {
            c.done = 0;
            st.head = head;
            st.h_extra = c.extra;
            st.h_name = c.name;
            st.h_comment = c.comment;
            st.head_done = false;
        }
        r
    })
}

/// C: `inflateUndermine` (returns `Z_DATA_ERROR` like zlib 1.3.1 built without
/// `INFLATE_ALLOW_INVALID_DISTANCE_TOOFAR_ARRR`; see `Inflater::undermine`)
#[no_mangle]
pub unsafe extern "C" fn inflateUndermine(strm: *mut z_stream, subvert: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.undermine(subvert)
    })
}

/// C: `inflateValidate`
#[no_mangle]
pub unsafe extern "C" fn inflateValidate(strm: *mut z_stream, check: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(mut st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.validate(check)
    })
}

/// C: `inflateCodesUsed`
#[no_mangle]
pub unsafe extern "C" fn inflateCodesUsed(strm: *mut z_stream) -> c_ulong {
    guard(c_ulong::MAX, || {
        let Some(mut st) = istate(strm) else {
            return c_ulong::MAX;
        };
        st.i.codes_used() as c_ulong
    })
}
