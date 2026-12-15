//! C ABI over `rs-zlib`: exports the whole public zlib 1.3.1 API (`zlib.h`) with unprefixed symbol names, so C
//! programs that `#include <zlib.h>` (the original header, unchanged) link against this crate's `staticlib` or
//! `cdylib` instead of the C zlib.
//!
//! Design
//! * `z_stream` is a C struct owned by the C caller (`repr(C)`, the exact zlib.h layout). Its opaque `state` field
//!   points at a boxed Rust wrapper (`DState` / `IState`, first field a magic tag so a stream of the wrong kind is
//!   rejected like zlib's `deflateStateCheck` / `inflateStateCheck`) holding the `rs-zlib` `Deflater` / `Inflater`.
//! * Every call builds slices from `next_in/avail_in/next_out/avail_out`, calls the slice based `rs-zlib` API and
//!   updates `next_in/avail_in/total_in/next_out/avail_out/total_out/msg/adler/data_type` exactly like the C.
//! * Custom allocators: `zalloc`/`zfree`/`opaque` are accepted and ignored (the Rust state lives in a `Box`);
//!   when `zalloc`/`zfree` are `Z_NULL` they are set to default functions like zlib's `zcalloc`/`zcfree`, and a
//!   stream whose `zalloc` or `zfree` is `Z_NULL` is rejected by every call like zlib. Allocation failure
//!   (`Z_MEM_ERROR`) therefore never happens except as the mapping of a caught panic.
//! * Every entry point runs inside `catch_unwind`; a panic is mapped to `Z_STREAM_ERROR` (`Z_MEM_ERROR` for the
//!   init functions, 0 / NULL / -1 for functions with other result conventions). `rs-zlib` never panics on
//!   malformed input, this is a last line of defence.
//! * Symbols are plain `#[no_mangle]` (no version script): the names are exactly those of zlib 1.3.1 without
//!   `Z_PREFIX`.
//! * The gz* file API (`gz.rs`) is a line-by-line port of gzlib.c/gzread.c/gzwrite.c/gzclose.c running on this
//!   crate's own `inflate`/`deflate` entry points; only the C-variadic `gzprintf`/`gzvprintf` are a tiny C shim
//!   (`csrc/gzprintf.c`).
//!
//! Safety: every `extern "C"` function is `unsafe` with the contract of the zlib.h prototype it implements
//! (pointers valid for the lengths given, streams initialised by the matching init call); it is not repeated on
//! each function.
#![allow(
    non_camel_case_types,
    non_snake_case,
    clippy::missing_safety_doc,
    clippy::not_unsafe_ptr_arg_deref,
    // c_long / c_ulong / z_off64_t are 64 bit on this LP64 target but 32 bit elsewhere: the casts that clippy
    // sees as no-ops here are what keep the crate correct on other ABIs
    clippy::unnecessary_cast,
    // `b"..\0".as_ptr() as *const c_char` is kept (instead of c"..") so the crate builds on older toolchains
    clippy::manual_c_str_literals
)]

pub mod back;
pub mod gz;
pub mod stream;
pub mod util;

use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

pub use rs_zlib::consts::*;

/// zlib.h `alloc_func`
pub type alloc_func = Option<unsafe extern "C" fn(*mut c_void, c_uint, c_uint) -> *mut c_void>;
/// zlib.h `free_func`
pub type free_func = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;

/// zlib.h `z_stream` (field order and types are the ABI).
#[repr(C)]
pub struct z_stream {
    pub next_in: *const u8,
    pub avail_in: c_uint,
    pub total_in: c_ulong,
    pub next_out: *mut u8,
    pub avail_out: c_uint,
    pub total_out: c_ulong,
    pub msg: *const c_char,
    pub state: *mut c_void,
    pub zalloc: alloc_func,
    pub zfree: free_func,
    pub opaque: *mut c_void,
    pub data_type: c_int,
    pub adler: c_ulong,
    pub reserved: c_ulong,
}

/// zlib.h `gz_header`
#[repr(C)]
pub struct gz_header {
    pub text: c_int,
    pub time: c_ulong,
    pub xflags: c_int,
    pub os: c_int,
    pub extra: *mut u8,
    pub extra_len: c_uint,
    pub extra_max: c_uint,
    pub name: *mut u8,
    pub name_max: c_uint,
    pub comment: *mut u8,
    pub comm_max: c_uint,
    pub hcrc: c_int,
    pub done: c_int,
}

/// `sizeof(struct inflate_state)` / `sizeof(deflate_state)` of the C zlib 1.3.1 on LP64 (the blocks `strm->state`
/// points at are allocated through the caller's `zalloc` with exactly these sizes, so allocators that track or limit
/// memory, like infcover.c's, see the same requests as with the C library; checked by `cargo xtask
/// zlib-upstream-tests` through infcover.c).
pub(crate) const SIZEOF_INFLATE_STATE: c_uint = 7160;
pub(crate) const SIZEOF_DEFLATE_STATE: c_uint = 5952;

/// What `strm->state` points at: a block of the size of the C state structure whose first fields keep the C
/// layout (`strm` at offset 0, `mode` / `status` at offset 8; infcover.c reads and writes `state->mode`) followed
/// by a kind tag and the pointer to the boxed Rust state.
#[repr(C)]
pub(crate) struct Head {
    pub strm: *mut z_stream,
    pub mode: c_int,
    pub magic: u32,
    pub rs: *mut c_void,
}

/// C: `ZALLOC(strm, items, size)`
pub(crate) unsafe fn zalloc(strm: *mut z_stream, items: c_uint, size: c_uint) -> *mut c_void {
    match (*strm).zalloc {
        Some(f) => f((*strm).opaque, items, size),
        None => std::ptr::null_mut(),
    }
}

/// C: `ZFREE(strm, p)` (also tolerates NULL like `TRY_FREE`)
pub(crate) unsafe fn zfree(strm: *mut z_stream, p: *mut c_void) {
    if p.is_null() {
        return;
    }
    if let Some(f) = (*strm).zfree {
        f((*strm).opaque, p);
    }
}

/// The state block of `strm` if it is one of the kind `magic` (the checks of `deflateStateCheck` /
/// `inflateStateCheck`: allocator present, state present, back pointer right).
pub(crate) unsafe fn head_of(strm: *mut z_stream, magic: u32) -> Option<*mut Head> {
    if strm.is_null() {
        return None;
    }
    let s = &*strm;
    if s.zalloc.is_none() || s.zfree.is_none() || s.state.is_null() {
        return None;
    }
    let h = s.state as *mut Head;
    if (*h).magic != magic || (*h).strm != strm {
        return None;
    }
    Some(h)
}

/// Runs `f`, mapping a panic to `default` (the C ABI must never unwind).
pub(crate) fn guard<R>(default: R, f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(default)
}

// C: zutil.c:z_errmsg as NUL terminated strings (what `zError()` returns and what `strm->msg` points at).
static ERRMSG_C: [&[u8]; 10] = [
    b"need dictionary\0",
    b"stream end\0",
    b"\0",
    b"file error\0",
    b"stream error\0",
    b"data error\0",
    b"insufficient memory\0",
    b"buffer error\0",
    b"incompatible version\0",
    b"\0",
];

/// C: `ERR_MSG(err)` as a C string.
pub(crate) fn err_msg_c(err: c_int) -> *const c_char {
    let idx = (2 - err) as isize;
    let s: &'static [u8] = if (0..10).contains(&idx) {
        ERRMSG_C[idx as usize]
    } else {
        b"\0"
    };
    s.as_ptr() as *const c_char
}

/// `strm->msg` must point at a NUL terminated string that outlives the stream; `rs-zlib` reports its messages as
/// Rust strings, so the (small, fixed) set of distinct texts is interned once and leaked.
pub(crate) fn intern(s: &str) -> *const c_char {
    static TABLE: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());
    let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, p)) = t.iter().find(|(k, _)| k == s) {
        return *p as *const c_char;
    }
    let mut bytes = s.as_bytes().to_vec();
    bytes.push(0);
    let p = Box::leak(bytes.into_boxed_slice()).as_ptr() as usize;
    t.push((s.to_string(), p));
    p as *const c_char
}

/// C: zutil.c:zcalloc (the default `zalloc`)
unsafe extern "C" fn zcalloc(_opaque: *mut c_void, items: c_uint, size: c_uint) -> *mut c_void {
    // SAFETY: plain libc allocation of items*size zeroed bytes.
    unsafe { libc::calloc(items as usize, size as usize) }
}

/// C: zutil.c:zcfree (the default `zfree`)
unsafe extern "C" fn zcfree(_opaque: *mut c_void, ptr: *mut c_void) {
    // SAFETY: `ptr` came from `zcalloc` (or is NULL).
    unsafe { libc::free(ptr) }
}

/// The default allocator pair installed into a stream whose `zalloc`/`zfree` are `Z_NULL`.
pub(crate) unsafe fn default_alloc(strm: *mut z_stream) {
    // SAFETY: caller passes a valid `z_stream`.
    unsafe {
        if (*strm).zalloc.is_none() {
            (*strm).zalloc = Some(zcalloc);
            (*strm).opaque = std::ptr::null_mut();
        }
        if (*strm).zfree.is_none() {
            (*strm).zfree = Some(zcfree);
        }
    }
}

/// C: `ZLIB_VERSION` check of the `*Init_` functions: `version[0]` must match and the caller's `sizeof(z_stream)`
/// must be ours.
pub(crate) unsafe fn version_ok(version: *const c_char, stream_size: c_int) -> bool {
    // SAFETY: `version` is NULL or a C string.
    !version.is_null()
        && unsafe { *version } == b'1' as c_char
        && stream_size == std::mem::size_of::<z_stream>() as c_int
}

/// C: `zlibVersion`
#[no_mangle]
pub unsafe extern "C" fn zlibVersion() -> *const c_char {
    b"1.3.1\0".as_ptr() as *const c_char
}

/// C: `zlibCompileFlags` (computed like zlib.c for this ABI: sizes of uInt, uLong, voidpf and z_off_t; no
/// ZLIB_DEBUG, no assembler, none of the NO_* / FASTEST options).
#[no_mangle]
pub unsafe extern "C" fn zlibCompileFlags() -> c_ulong {
    let f = |sz: usize| -> c_ulong {
        match sz {
            2 => 0,
            4 => 1,
            8 => 2,
            _ => 3,
        }
    };
    f(std::mem::size_of::<c_uint>())
        | (f(std::mem::size_of::<c_ulong>()) << 2)
        | (f(std::mem::size_of::<*mut c_void>()) << 4)
        | (f(std::mem::size_of::<std::os::raw::c_long>()) << 6)
}

/// C: `zError`
#[no_mangle]
pub unsafe extern "C" fn zError(err: c_int) -> *const c_char {
    err_msg_c(err)
}

/// inftrees.h `code` (4 bytes)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct code {
    pub op: u8,
    pub bits: u8,
    pub val: u16,
}

/// C: inftrees.c:`inflate_table`, an internal function that is a global symbol of the static `libz.a`;
/// infcover.c calls it directly to reach the "ENOUGH isn't enough" result. `type_` is `CODES`/`LENS`/`DISTS`
/// (0/1/2); like in C the caller provides the table (`ENOUGH_LENS` entries for `CODES`/`LENS`, `ENOUGH_DISTS` for
/// `DISTS`) and `work` scratch space.
#[no_mangle]
pub unsafe extern "C" fn inflate_table(
    type_: c_int,
    lens: *mut u16,
    codes: c_uint,
    table: *mut *mut code,
    bits: *mut c_uint,
    work: *mut u16,
) -> c_int {
    use rs_zlib::inftrees::{Code, CodeType, ENOUGH_DISTS, ENOUGH_LENS};
    let _ = work;
    guard(-1, || {
        let ty = match type_ {
            0 => CodeType::Codes,
            1 => CodeType::Lens,
            _ => CodeType::Dists,
        };
        let cap = if matches!(ty, CodeType::Dists) {
            ENOUGH_DISTS
        } else {
            ENOUGH_LENS
        } as usize;
        let l = std::slice::from_raw_parts(lens, codes as usize);
        let mut t = vec![Code::default(); cap];
        let mut w = vec![0u16; (codes as usize).max(288)];
        let mut off = 0usize;
        let mut b = *bits;
        let r = rs_zlib::inftrees::inflate_table(
            ty,
            l,
            codes as usize,
            &mut t,
            &mut off,
            &mut b,
            &mut w,
        );
        *bits = b;
        if r == 0 || off > 0 {
            let dst = *table;
            for (k, c) in t[..off].iter().enumerate() {
                dst.add(k).write(code {
                    op: c.op,
                    bits: c.bits,
                    val: c.val,
                });
            }
            *table = dst.add(off);
        }
        r
    })
}
