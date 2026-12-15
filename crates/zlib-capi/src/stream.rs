//! deflate*/inflate* entry points over `rs_zlib::{Deflater, Inflater}` (C: deflate.c / inflate.c public API).
//!
//! All functions here are `unsafe extern "C"` with the contract of their zlib.h prototype; the bodies run in an
//! implicit unsafe context whose only operations are reads/writes of the caller's `z_stream` / `gz_header` and
//! slices built from the caller's `next_in/avail_in/next_out/avail_out` (valid by the zlib API contract).

use crate::{
    default_alloc, err_msg_c, gz_header, guard, intern, version_ok, z_stream,
};
use rs_zlib::{consts::*, Deflater, GzHeader, Inflater};
use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr::null;

pub(crate) const DEFLATE_MAGIC: u32 = 0x5a44_4546;
pub(crate) const INFLATE_MAGIC: u32 = 0x5a49_4e46;
pub(crate) const BACK_MAGIC: u32 = 0x5a42_4143;

/// `strm->state` of a deflate stream. `magic` must stay the first field (read through a `*mut u32` to tell the
/// stream kinds apart).
#[repr(C)]
pub(crate) struct DState {
    magic: u32,
    strm: *mut z_stream,
    d: Deflater,
}

/// `strm->state` of an inflate stream.
#[repr(C)]
pub(crate) struct IState {
    magic: u32,
    strm: *mut z_stream,
    i: Inflater,
    /// the caller's `gz_header` registered by `inflateGetHeader` (C: `state->head`)
    head: *mut gz_header,
    /// the caller's original buffers (C nulls `head->extra/name/comment` when the field is absent)
    h_extra: *mut u8,
    h_name: *mut u8,
    h_comment: *mut u8,
    /// header complete and copied back: stop touching the caller's struct
    head_done: bool,
}

// C: deflate.c:deflateStateCheck
unsafe fn dstate<'a>(strm: *mut z_stream) -> Option<&'a mut DState> {
    if strm.is_null() {
        return None;
    }
    let s = &*strm;
    if s.zalloc.is_none() || s.zfree.is_none() || s.state.is_null() {
        return None;
    }
    let st = s.state as *mut DState;
    if (*(st as *const u32)) != DEFLATE_MAGIC || (*st).strm != strm {
        return None;
    }
    Some(&mut *st)
}

// C: inflate.c:inflateStateCheck
unsafe fn istate<'a>(strm: *mut z_stream) -> Option<&'a mut IState> {
    if strm.is_null() {
        return None;
    }
    let s = &*strm;
    if s.zalloc.is_none() || s.zfree.is_none() || s.state.is_null() {
        return None;
    }
    let st = s.state as *mut IState;
    if (*(st as *const u32)) != INFLATE_MAGIC || (*st).strm != strm {
        return None;
    }
    Some(&mut *st)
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
        let st = Box::new(DState { magic: DEFLATE_MAGIC, strm, d });
        // deflateReset() of the C init: counters, adler and data_type start from the fresh Rust state
        sync_d(strm, &st.d, &None);
        (*strm).state = Box::into_raw(st) as *mut c_void;
        Z_OK
    })
}

/// C: `deflateInit_` (`deflateInit` macro)
#[no_mangle]
pub unsafe extern "C" fn deflateInit_(strm: *mut z_stream, level: c_int, version: *const c_char, stream_size: c_int) -> c_int {
    deflateInit2_(strm, level, Z_DEFLATED, MAX_WBITS, DEF_MEM_LEVEL, Z_DEFAULT_STRATEGY, version, stream_size)
}

/// C: `deflateEnd`
#[no_mangle]
pub unsafe extern "C" fn deflateEnd(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        let st: *mut DState = st;
        (*strm).state = std::ptr::null_mut();
        let b = Box::from_raw(st);
        b.d.end()
    })
}

/// C: `deflate`
#[no_mangle]
pub unsafe extern "C" fn deflate(strm: *mut z_stream, flush: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = dstate(strm) else {
            return Z_STREAM_ERROR;
        };
        if flush > Z_BLOCK || flush < 0 {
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
pub unsafe extern "C" fn deflateSetDictionary(strm: *mut z_stream, dictionary: *const u8, dict_length: c_uint) -> c_int {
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
pub unsafe extern "C" fn deflateGetDictionary(strm: *mut z_stream, dictionary: *mut u8, dict_length: *mut c_uint) -> c_int {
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
        let st = Box::new(DState { magic: DEFLATE_MAGIC, strm: dest, d: copy });
        (*dest).state = Box::into_raw(st) as *mut c_void;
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
pub unsafe extern "C" fn deflateParams(strm: *mut z_stream, level: c_int, strategy: c_int) -> c_int {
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
pub unsafe extern "C" fn deflateTune(strm: *mut z_stream, good_length: c_int, max_lazy: c_int, nice_length: c_int, max_chain: c_int) -> c_int {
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
                let fixedlen = source_len + (source_len >> 3) + (source_len >> 8) + (source_len >> 9) + 4;
                let storelen = source_len + (source_len >> 5) + (source_len >> 7) + (source_len >> 11) + 7;
                (fixedlen.max(storelen) + 6) as c_ulong
            }
        }
    })
}

/// C: `deflatePending`
#[no_mangle]
pub unsafe extern "C" fn deflatePending(strm: *mut z_stream, pending: *mut c_uint, bits: *mut c_int) -> c_int {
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
            // can only be "no header" if none was set; the state check below mirrors C (wrap != 2 is an error)
            return st.d.set_header_none_check();
        }
        let c = &*head;
        let cstr = |p: *mut u8| -> Option<Vec<u8>> {
            if p.is_null() {
                None
            } else {
                Some(std::ffi::CStr::from_ptr(p as *const c_char).to_bytes().to_vec())
            }
        };
        let h = GzHeader {
            text: c.text,
            time: c.time as u64,
            xflags: c.xflags,
            os: c.os,
            extra: if c.extra.is_null() { None } else { Some(in_slice(c.extra, c.extra_len).to_vec()) },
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
pub unsafe extern "C" fn inflateInit2_(strm: *mut z_stream, window_bits: c_int, version: *const c_char, stream_size: c_int) -> c_int {
    guard(Z_MEM_ERROR, || {
        if !version_ok(version, stream_size) {
            return Z_VERSION_ERROR;
        }
        if strm.is_null() {
            return Z_STREAM_ERROR;
        }
        (*strm).msg = null();
        default_alloc(strm);
        let i = match Inflater::new(window_bits) {
            Ok(i) => i,
            Err(e) => return e,
        };
        let st = Box::new(IState {
            magic: INFLATE_MAGIC,
            strm,
            i,
            head: std::ptr::null_mut(),
            h_extra: std::ptr::null_mut(),
            h_name: std::ptr::null_mut(),
            h_comment: std::ptr::null_mut(),
            head_done: false,
        });
        sync_i(strm, &st.i, &None);
        (*strm).state = Box::into_raw(st) as *mut c_void;
        Z_OK
    })
}

/// C: `inflateInit_` (`inflateInit` macro)
#[no_mangle]
pub unsafe extern "C" fn inflateInit_(strm: *mut z_stream, version: *const c_char, stream_size: c_int) -> c_int {
    inflateInit2_(strm, MAX_WBITS, version, stream_size)
}

/// C: `inflateEnd`
#[no_mangle]
pub unsafe extern "C" fn inflateEnd(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let st: *mut IState = st;
        (*strm).state = std::ptr::null_mut();
        drop(Box::from_raw(st));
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
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        if (*strm).next_out.is_null() || ((*strm).next_in.is_null() && (*strm).avail_in != 0) {
            return Z_STREAM_ERROR;
        }
        let before = st.i.msg();
        let input = in_slice((*strm).next_in, (*strm).avail_in);
        let output = out_slice((*strm).next_out, (*strm).avail_out);
        let (ret, ci, co) = st.i.inflate(input, output, flush);
        advance(strm, ci, co);
        sync_i(strm, &st.i, &before);
        sync_head(st);
        ret
    })
}

/// C: `inflateSetDictionary`
#[no_mangle]
pub unsafe extern "C" fn inflateSetDictionary(strm: *mut z_stream, dictionary: *const u8, dict_length: c_uint) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let before = st.i.msg();
        let r = st.i.set_dictionary(in_slice(dictionary, dict_length));
        sync_i(strm, &st.i, &before);
        r
    })
}

/// C: `inflateGetDictionary`
#[no_mangle]
pub unsafe extern "C" fn inflateGetDictionary(strm: *mut z_stream, dictionary: *mut u8, dict_length: *mut c_uint) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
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
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        let before = st.i.msg();
        let input = in_slice((*strm).next_in, (*strm).avail_in);
        let (r, used) = st.i.sync(input);
        (*strm).next_in = (*strm).next_in.add(used);
        (*strm).avail_in -= used as c_uint;
        // inflateReset() inside a successful sync clears msg
        if r == Z_OK {
            (*strm).msg = null();
        }
        sync_i(strm, &st.i, &before);
        r
    })
}

/// C: `inflateSyncPoint`
#[no_mangle]
pub unsafe extern "C" fn inflateSyncPoint(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.sync_point()
    })
}

/// C: `inflateCopy`
#[no_mangle]
pub unsafe extern "C" fn inflateCopy(dest: *mut z_stream, source: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(ss) = istate(source) else {
            return Z_STREAM_ERROR;
        };
        if dest.is_null() {
            return Z_STREAM_ERROR;
        }
        let copy = match ss.i.copy() {
            Ok(c) => c,
            Err(e) => return e,
        };
        std::ptr::copy_nonoverlapping(source as *const z_stream, dest, 1);
        let st = Box::new(IState {
            magic: INFLATE_MAGIC,
            strm: dest,
            i: copy,
            head: ss.head,
            h_extra: ss.h_extra,
            h_name: ss.h_name,
            h_comment: ss.h_comment,
            head_done: ss.head_done,
        });
        (*dest).state = Box::into_raw(st) as *mut c_void;
        Z_OK
    })
}

/// C: `inflateResetKeep`
#[no_mangle]
pub unsafe extern "C" fn inflateResetKeep(strm: *mut z_stream) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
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
        let Some(st) = istate(strm) else {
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
        let Some(st) = istate(strm) else {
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
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.prime(bits, value)
    })
}

/// C: `inflateMark`
#[no_mangle]
pub unsafe extern "C" fn inflateMark(strm: *mut z_stream) -> c_long {
    guard(-(1 << 16), || {
        let Some(st) = istate(strm) else {
            return -(1 << 16);
        };
        st.i.mark() as c_long
    })
}

/// C: `inflateGetHeader`
#[no_mangle]
pub unsafe extern "C" fn inflateGetHeader(strm: *mut z_stream, head: *mut gz_header) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        if head.is_null() {
            // C: `state->head = head` with NULL just disables header collection (after the wrap check)
            let r = st.i.get_header(GzHeader::default());
            if r == Z_OK {
                let _ = st.i.take_header();
                st.head = std::ptr::null_mut();
            }
            return r;
        }
        let c = &mut *head;
        let h = GzHeader {
            extra: if c.extra.is_null() { None } else { Some(Vec::new()) },
            extra_max: c.extra_max,
            name: if c.name.is_null() { None } else { Some(Vec::new()) },
            name_max: c.name_max,
            comment: if c.comment.is_null() { None } else { Some(Vec::new()) },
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

/// C: `inflateUndermine`. zlib 1.3.1 is built without `INFLATE_ALLOW_INVALID_DISTANCE_TOOFAR_ARRR`, in which case
/// it only resets `sane` and reports `Z_DATA_ERROR`.
#[no_mangle]
pub unsafe extern "C" fn inflateUndermine(strm: *mut z_stream, _subvert: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        if istate(strm).is_none() {
            return Z_STREAM_ERROR;
        }
        Z_DATA_ERROR
    })
}

/// C: `inflateValidate`
#[no_mangle]
pub unsafe extern "C" fn inflateValidate(strm: *mut z_stream, check: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let Some(st) = istate(strm) else {
            return Z_STREAM_ERROR;
        };
        st.i.validate(check)
    })
}

/// C: `inflateCodesUsed`
#[no_mangle]
pub unsafe extern "C" fn inflateCodesUsed(strm: *mut z_stream) -> c_ulong {
    guard(c_ulong::MAX, || {
        let Some(st) = istate(strm) else {
            return c_ulong::MAX;
        };
        st.i.codes_used() as c_ulong
    })
}
