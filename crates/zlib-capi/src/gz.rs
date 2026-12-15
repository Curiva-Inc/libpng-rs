//! gz* file API: a line-by-line port of gzlib.c, gzread.c, gzwrite.c and gzclose.c on top of this crate's own
//! `inflate`/`deflate` entry points, with libc file descriptors (`open`/`read`/`write`/`lseek64`/`close`).
//!
//! `gzFile` is a pointer to a `malloc`ed `gz_state` whose first member is the C `struct gzFile_s`
//! (`have`, `next`, `pos`), so the `gzgetc()` macro of the original zlib.h works on it. The buffers (`in`/`out`),
//! the path and the error message are libc allocations exactly like the C, and the embedded `z_stream` is driven
//! with raw pointers like the C does (`next_in`, `avail_out`, ...).
//!
//! Every function body is an implicit unsafe context over the caller's `gzFile` / buffers (valid by the zlib API
//! contract) and the state's own allocations.
//!
//! The variadic `gzprintf` / `gzvprintf` live in `csrc/gzprintf.c`; this file provides the two helpers it calls
//! (`zcapi_gzprintf_begin/end`), which are the rest of gzwrite.c:gzvprintf().

use crate::stream::*;
use crate::{guard, z_stream};
use rs_zlib::consts::*;
use std::os::raw::{c_char, c_int, c_long, c_uint, c_void};
use std::ptr::{null, null_mut};

const GZBUFSIZE: c_uint = 8192;
const GZ_NONE: c_int = 0;
const GZ_READ: c_int = 7247;
const GZ_WRITE: c_int = 31153;
const GZ_APPEND: c_int = 1;
const LOOK: c_int = 0;
const COPY: c_int = 1;
const GZIP: c_int = 2;
const MEMLEVEL: c_int = DEF_MEM_LEVEL;

/// C: `struct gzFile_s` of zlib.h
#[repr(C)]
pub struct gzFile_s {
    pub have: c_uint,
    pub next: *mut u8,
    pub pos: i64,
}

/// C: gzguts.h:gz_state
#[repr(C)]
pub struct gz_state {
    x: gzFile_s,
    mode: c_int,
    fd: c_int,
    path: *mut c_char,
    size: c_uint,
    want: c_uint,
    in_: *mut u8,
    out: *mut u8,
    direct: c_int,
    how: c_int,
    start: i64,
    eof: c_int,
    past: c_int,
    level: c_int,
    strategy: c_int,
    reset: c_int,
    skip: i64,
    seek: c_int,
    err: c_int,
    msg: *mut c_char,
    strm: z_stream,
}

pub type gzFile = *mut gzFile_s;

type St = *mut gz_state;

// --- small helpers -------------------------------------------------------------------------------------------

unsafe fn zstrerror() -> *const c_char {
    libc::strerror(*libc::__errno_location())
}

unsafe fn cstrlen(p: *const c_char) -> usize {
    libc::strlen(p)
}

unsafe fn lseek(fd: c_int, off: i64, whence: c_int) -> i64 {
    libc::lseek64(fd, off, whence)
}

// GT_OFF(x): sizeof(int) == sizeof(z_off64_t) is false here, so the comparison is always false
fn gt_off(_x: c_uint) -> bool {
    false
}

// --- gzlib.c --------------------------------------------------------------------------------------------------

// C: gzlib.c:gz_reset
unsafe fn gz_reset(state: St) {
    (*state).x.have = 0;
    if (*state).mode == GZ_READ {
        (*state).eof = 0;
        (*state).past = 0;
        (*state).how = LOOK;
    } else {
        (*state).reset = 0;
    }
    (*state).seek = 0;
    gz_error(state, Z_OK, null());
    (*state).x.pos = 0;
    (*state).strm.avail_in = 0;
}

// C: gzlib.c:gz_open
unsafe fn gz_open(path: *const c_char, fd: c_int, mode: *const c_char) -> gzFile {
    if path.is_null() {
        return null_mut();
    }
    let state = libc::malloc(std::mem::size_of::<gz_state>()) as St;
    if state.is_null() {
        return null_mut();
    }
    // the C leaves the rest uninitialised and fills it in below; zero everything so no field is ever garbage
    std::ptr::write_bytes(state as *mut u8, 0, std::mem::size_of::<gz_state>());
    (*state).size = 0;
    (*state).want = GZBUFSIZE;
    (*state).msg = null_mut();

    (*state).mode = GZ_NONE;
    (*state).level = Z_DEFAULT_COMPRESSION;
    (*state).strategy = Z_DEFAULT_STRATEGY;
    (*state).direct = 0;
    let mut cloexec = false;
    let mut exclusive = false;
    let mut m = mode;
    while *m != 0 {
        let ch = *m as u8;
        if ch.is_ascii_digit() {
            (*state).level = (ch - b'0') as c_int;
        } else {
            match ch {
                b'r' => (*state).mode = GZ_READ,
                b'w' => (*state).mode = GZ_WRITE,
                b'a' => (*state).mode = GZ_APPEND,
                b'+' => {
                    // can't read and write at the same time
                    libc::free(state as *mut c_void);
                    return null_mut();
                }
                b'b' => {}
                b'e' => cloexec = true,
                b'x' => exclusive = true,
                b'f' => (*state).strategy = Z_FILTERED,
                b'h' => (*state).strategy = Z_HUFFMAN_ONLY,
                b'R' => (*state).strategy = Z_RLE,
                b'F' => (*state).strategy = Z_FIXED,
                b'T' => (*state).direct = 1,
                _ => {}
            }
        }
        m = m.add(1);
    }

    // must provide an "r", "w", or "a"
    if (*state).mode == GZ_NONE {
        libc::free(state as *mut c_void);
        return null_mut();
    }
    // can't force transparent read
    if (*state).mode == GZ_READ {
        if (*state).direct != 0 {
            libc::free(state as *mut c_void);
            return null_mut();
        }
        (*state).direct = 1; // for empty file
    }

    // save the path name for error messages
    let len = cstrlen(path);
    (*state).path = libc::malloc(len + 1) as *mut c_char;
    if (*state).path.is_null() {
        libc::free(state as *mut c_void);
        return null_mut();
    }
    std::ptr::copy_nonoverlapping(path, (*state).path, len + 1);

    // compute the flags for open()
    let oflag = libc::O_LARGEFILE
        | (if cloexec { libc::O_CLOEXEC } else { 0 })
        | (if (*state).mode == GZ_READ {
            libc::O_RDONLY
        } else {
            libc::O_WRONLY
                | libc::O_CREAT
                | (if exclusive { libc::O_EXCL } else { 0 })
                | (if (*state).mode == GZ_WRITE {
                    libc::O_TRUNC
                } else {
                    libc::O_APPEND
                })
        });

    // open the file with the appropriate flags (or just use fd)
    (*state).fd = if fd > -1 {
        fd
    } else {
        libc::open(path, oflag, 0o666 as libc::c_uint)
    };
    if (*state).fd == -1 {
        libc::free((*state).path as *mut c_void);
        libc::free(state as *mut c_void);
        return null_mut();
    }
    if (*state).mode == GZ_APPEND {
        lseek((*state).fd, 0, libc::SEEK_END); // so gzoffset() is correct
        (*state).mode = GZ_WRITE; // simplify later checks
    }

    // save the current position for rewinding (only if reading)
    if (*state).mode == GZ_READ {
        (*state).start = lseek((*state).fd, 0, libc::SEEK_CUR);
        if (*state).start == -1 {
            (*state).start = 0;
        }
    }

    // initialize stream
    gz_reset(state);
    state as gzFile
}

/// C: gzlib.c:gzopen
#[no_mangle]
pub unsafe extern "C" fn gzopen(path: *const c_char, mode: *const c_char) -> gzFile {
    guard(null_mut(), || gz_open(path, -1, mode))
}

/// C: gzlib.c:gzopen64
#[no_mangle]
pub unsafe extern "C" fn gzopen64(path: *const c_char, mode: *const c_char) -> gzFile {
    guard(null_mut(), || gz_open(path, -1, mode))
}

/// C: gzlib.c:gzdopen
#[no_mangle]
pub unsafe extern "C" fn gzdopen(fd: c_int, mode: *const c_char) -> gzFile {
    guard(null_mut(), || {
        if fd == -1 {
            return null_mut();
        }
        let path = format!("<fd:{}>\0", fd);
        gz_open(path.as_ptr() as *const c_char, fd, mode)
    })
}

/// C: gzlib.c:gzbuffer
#[no_mangle]
pub unsafe extern "C" fn gzbuffer(file: gzFile, mut size: c_uint) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
            return -1;
        }
        // make sure we haven't already allocated memory
        if (*state).size != 0 {
            return -1;
        }
        // check and set requested size
        if (size << 1) < size {
            return -1; // need to be able to double it
        }
        if size < 8 {
            size = 8; // needed to behave well with flushing
        }
        (*state).want = size;
        0
    })
}

/// C: gzlib.c:gzrewind
#[no_mangle]
pub unsafe extern "C" fn gzrewind(file: gzFile) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        // check that we're reading and that there's no error
        if (*state).mode != GZ_READ || ((*state).err != Z_OK && (*state).err != Z_BUF_ERROR) {
            return -1;
        }
        // back up and start over
        if lseek((*state).fd, (*state).start, libc::SEEK_SET) == -1 {
            return -1;
        }
        gz_reset(state);
        0
    })
}

/// C: gzlib.c:gzseek64
#[no_mangle]
pub unsafe extern "C" fn gzseek64(file: gzFile, mut offset: i64, whence: c_int) -> i64 {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
            return -1;
        }
        // check that there's no error
        if (*state).err != Z_OK && (*state).err != Z_BUF_ERROR {
            return -1;
        }
        // can only seek from start or relative to current position
        if whence != libc::SEEK_SET && whence != libc::SEEK_CUR {
            return -1;
        }
        // normalize offset to a SEEK_CUR specification
        if whence == libc::SEEK_SET {
            offset -= (*state).x.pos;
        } else if (*state).seek != 0 {
            offset += (*state).skip;
        }
        (*state).seek = 0;

        // if within raw area while reading, just go there
        if (*state).mode == GZ_READ && (*state).how == COPY && (*state).x.pos + offset >= 0 {
            let ret = lseek((*state).fd, offset - (*state).x.have as i64, libc::SEEK_CUR);
            if ret == -1 {
                return -1;
            }
            (*state).x.have = 0;
            (*state).eof = 0;
            (*state).past = 0;
            (*state).seek = 0;
            gz_error(state, Z_OK, null());
            (*state).strm.avail_in = 0;
            (*state).x.pos += offset;
            return (*state).x.pos;
        }

        // calculate skip amount, rewinding if needed for back seek when reading
        if offset < 0 {
            if (*state).mode != GZ_READ {
                return -1; // writing -- can't go backwards
            }
            offset += (*state).x.pos;
            if offset < 0 {
                return -1; // before start of file!
            }
            if gzrewind(file) == -1 {
                return -1; // rewind, then skip to offset
            }
        }

        // if reading, skip what's in output buffer (one less gzgetc() check)
        if (*state).mode == GZ_READ {
            let n = if gt_off((*state).x.have) || (*state).x.have as i64 > offset {
                offset as c_uint
            } else {
                (*state).x.have
            };
            (*state).x.have -= n;
            (*state).x.next = (*state).x.next.add(n as usize);
            (*state).x.pos += n as i64;
            offset -= n as i64;
        }

        // request skip (if not zero)
        if offset != 0 {
            (*state).seek = 1;
            (*state).skip = offset;
        }
        (*state).x.pos + offset
    })
}

/// C: gzlib.c:gzseek
#[no_mangle]
pub unsafe extern "C" fn gzseek(file: gzFile, offset: c_long, whence: c_int) -> c_long {
    let ret = gzseek64(file, offset as i64, whence);
    if ret == ret as c_long as i64 {
        ret as c_long
    } else {
        -1
    }
}

/// C: gzlib.c:gztell64
#[no_mangle]
pub unsafe extern "C" fn gztell64(file: gzFile) -> i64 {
    if file.is_null() {
        return -1;
    }
    let state = file as St;
    if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
        return -1;
    }
    (*state).x.pos + if (*state).seek != 0 { (*state).skip } else { 0 }
}

/// C: gzlib.c:gztell
#[no_mangle]
pub unsafe extern "C" fn gztell(file: gzFile) -> c_long {
    let ret = gztell64(file);
    if ret == ret as c_long as i64 {
        ret as c_long
    } else {
        -1
    }
}

/// C: gzlib.c:gzoffset64
#[no_mangle]
pub unsafe extern "C" fn gzoffset64(file: gzFile) -> i64 {
    if file.is_null() {
        return -1;
    }
    let state = file as St;
    if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
        return -1;
    }
    // compute and return effective offset in file
    let mut offset = lseek((*state).fd, 0, libc::SEEK_CUR);
    if offset == -1 {
        return -1;
    }
    if (*state).mode == GZ_READ {
        offset -= (*state).strm.avail_in as i64; // don't count buffered input
    }
    offset
}

/// C: gzlib.c:gzoffset
#[no_mangle]
pub unsafe extern "C" fn gzoffset(file: gzFile) -> c_long {
    let ret = gzoffset64(file);
    if ret == ret as c_long as i64 {
        ret as c_long
    } else {
        -1
    }
}

/// C: gzlib.c:gzeof
#[no_mangle]
pub unsafe extern "C" fn gzeof(file: gzFile) -> c_int {
    if file.is_null() {
        return 0;
    }
    let state = file as St;
    if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
        return 0;
    }
    if (*state).mode == GZ_READ {
        (*state).past
    } else {
        0
    }
}

/// C: gzlib.c:gzerror
#[no_mangle]
pub unsafe extern "C" fn gzerror(file: gzFile, errnum: *mut c_int) -> *const c_char {
    if file.is_null() {
        return null();
    }
    let state = file as St;
    if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
        return null();
    }
    // return error information
    if !errnum.is_null() {
        *errnum = (*state).err;
    }
    if (*state).err == Z_MEM_ERROR {
        b"out of memory\0".as_ptr() as *const c_char
    } else if (*state).msg.is_null() {
        b"\0".as_ptr() as *const c_char
    } else {
        (*state).msg
    }
}

/// C: gzlib.c:gzclearerr
#[no_mangle]
pub unsafe extern "C" fn gzclearerr(file: gzFile) {
    if file.is_null() {
        return;
    }
    let state = file as St;
    if (*state).mode != GZ_READ && (*state).mode != GZ_WRITE {
        return;
    }
    // clear error and end-of-file
    if (*state).mode == GZ_READ {
        (*state).eof = 0;
        (*state).past = 0;
    }
    gz_error(state, Z_OK, null());
}

// C: gzlib.c:gz_error (state->msg is "<path>: <msg>" in malloc'ed memory; Z_MEM_ERROR keeps the static text)
unsafe fn gz_error(state: St, err: c_int, msg: *const c_char) {
    // free previously allocated message and clear
    if !(*state).msg.is_null() {
        if (*state).err != Z_MEM_ERROR {
            libc::free((*state).msg as *mut c_void);
        }
        (*state).msg = null_mut();
    }
    // if fatal, set state->x.have to 0 so that the gzgetc() macro fails
    if err != Z_OK && err != Z_BUF_ERROR {
        (*state).x.have = 0;
    }
    // set error code, and if no message, then done
    (*state).err = err;
    if msg.is_null() {
        return;
    }
    // for an out of memory error, return literal string when requested
    if err == Z_MEM_ERROR {
        return;
    }
    // construct error message with path
    let pl = cstrlen((*state).path);
    let ml = cstrlen(msg);
    (*state).msg = libc::malloc(pl + ml + 3) as *mut c_char;
    if (*state).msg.is_null() {
        (*state).err = Z_MEM_ERROR;
        return;
    }
    std::ptr::copy_nonoverlapping((*state).path, (*state).msg, pl);
    std::ptr::copy_nonoverlapping(b": ".as_ptr() as *const c_char, (*state).msg.add(pl), 2);
    std::ptr::copy_nonoverlapping(msg, (*state).msg.add(pl + 2), ml + 1);
}

// --- gzread.c -------------------------------------------------------------------------------------------------

// C: gzread.c:gz_load
unsafe fn gz_load(state: St, buf: *mut u8, len: c_uint, have: *mut c_uint) -> c_int {
    let max: c_uint = (c_uint::MAX >> 2) + 1;
    let mut ret: c_int;
    *have = 0;
    loop {
        let mut get = len - *have;
        if get > max {
            get = max;
        }
        ret = libc::read(
            (*state).fd,
            buf.add(*have as usize) as *mut c_void,
            get as usize,
        ) as c_int;
        if ret <= 0 {
            break;
        }
        *have += ret as c_uint;
        if *have >= len {
            break;
        }
    }
    if ret < 0 {
        gz_error(state, Z_ERRNO, zstrerror());
        return -1;
    }
    if ret == 0 {
        (*state).eof = 1;
    }
    0
}

// C: gzread.c:gz_avail
unsafe fn gz_avail(state: St) -> c_int {
    let strm = &raw mut (*state).strm;
    if (*state).err != Z_OK && (*state).err != Z_BUF_ERROR {
        return -1;
    }
    if (*state).eof == 0 {
        if (*strm).avail_in != 0 {
            // copy what's there to the start
            std::ptr::copy((*strm).next_in, (*state).in_, (*strm).avail_in as usize);
        }
        let mut got: c_uint = 0;
        if gz_load(
            state,
            (*state).in_.add((*strm).avail_in as usize),
            (*state).size - (*strm).avail_in,
            &mut got,
        ) == -1
        {
            return -1;
        }
        (*strm).avail_in += got;
        (*strm).next_in = (*state).in_;
    }
    0
}

// C: gzread.c:gz_look
unsafe fn gz_look(state: St) -> c_int {
    let strm = &raw mut (*state).strm;

    // allocate read buffers and inflate memory
    if (*state).size == 0 {
        // allocate buffers
        (*state).in_ = libc::malloc((*state).want as usize) as *mut u8;
        (*state).out = libc::malloc(((*state).want as usize) << 1) as *mut u8;
        if (*state).in_.is_null() || (*state).out.is_null() {
            libc::free((*state).out as *mut c_void);
            libc::free((*state).in_ as *mut c_void);
            gz_error(
                state,
                Z_MEM_ERROR,
                b"out of memory\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        (*state).size = (*state).want;

        // allocate inflate memory
        (*strm).zalloc = None;
        (*strm).zfree = None;
        (*strm).opaque = null_mut();
        (*strm).avail_in = 0;
        (*strm).next_in = null();
        if inflateInit2_(
            strm,
            15 + 16,
            b"1.3.1\0".as_ptr() as *const c_char,
            std::mem::size_of::<z_stream>() as c_int,
        ) != Z_OK
        {
            // gunzip
            libc::free((*state).out as *mut c_void);
            libc::free((*state).in_ as *mut c_void);
            (*state).size = 0;
            gz_error(
                state,
                Z_MEM_ERROR,
                b"out of memory\0".as_ptr() as *const c_char,
            );
            return -1;
        }
    }

    // get at least the magic bytes in the input buffer
    if (*strm).avail_in < 2 {
        if gz_avail(state) == -1 {
            return -1;
        }
        if (*strm).avail_in == 0 {
            return 0;
        }
    }

    // look for gzip magic bytes -- if there, do gzip decoding
    if (*strm).avail_in > 1 && *(*strm).next_in == 31 && *(*strm).next_in.add(1) == 139 {
        inflateReset(strm);
        (*state).how = GZIP;
        (*state).direct = 0;
        return 0;
    }

    // no gzip header -- if we were decoding gzip before, then this is trailing garbage. Ignore it and finish.
    if (*state).direct == 0 {
        (*strm).avail_in = 0;
        (*state).eof = 1;
        (*state).x.have = 0;
        return 0;
    }

    // doing raw i/o, copy any leftover input to output
    (*state).x.next = (*state).out;
    std::ptr::copy_nonoverlapping((*strm).next_in, (*state).x.next, (*strm).avail_in as usize);
    (*state).x.have = (*strm).avail_in;
    (*strm).avail_in = 0;
    (*state).how = COPY;
    (*state).direct = 1;
    0
}

// C: gzread.c:gz_decomp
unsafe fn gz_decomp(state: St) -> c_int {
    let mut ret = Z_OK;
    let strm = &raw mut (*state).strm;

    // fill output buffer up to end of deflate stream
    let had = (*strm).avail_out;
    loop {
        // get more input for inflate()
        if (*strm).avail_in == 0 && gz_avail(state) == -1 {
            return -1;
        }
        if (*strm).avail_in == 0 {
            gz_error(
                state,
                Z_BUF_ERROR,
                b"unexpected end of file\0".as_ptr() as *const c_char,
            );
            break;
        }

        // decompress and handle errors
        ret = inflate(strm, Z_NO_FLUSH);
        if ret == Z_STREAM_ERROR || ret == Z_NEED_DICT {
            gz_error(
                state,
                Z_STREAM_ERROR,
                b"internal error: inflate stream corrupt\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        if ret == Z_MEM_ERROR {
            gz_error(
                state,
                Z_MEM_ERROR,
                b"out of memory\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        if ret == Z_DATA_ERROR {
            // deflate stream invalid
            gz_error(
                state,
                Z_DATA_ERROR,
                if (*strm).msg.is_null() {
                    b"compressed data error\0".as_ptr() as *const c_char
                } else {
                    (*strm).msg
                },
            );
            return -1;
        }
        if !((*strm).avail_out != 0 && ret != Z_STREAM_END) {
            break;
        }
    }

    // update available output
    (*state).x.have = had - (*strm).avail_out;
    (*state).x.next = (*strm).next_out.sub((*state).x.have as usize);

    // if the gzip stream completed successfully, look for another
    if ret == Z_STREAM_END {
        (*state).how = LOOK;
    }
    // good decompression
    0
}

// C: gzread.c:gz_fetch
unsafe fn gz_fetch(state: St) -> c_int {
    let strm = &raw mut (*state).strm;
    loop {
        match (*state).how {
            LOOK => {
                // -> LOOK, COPY (only if never GZIP), or GZIP
                if gz_look(state) == -1 {
                    return -1;
                }
                if (*state).how == LOOK {
                    return 0;
                }
            }
            COPY => {
                // -> COPY
                let sz2 = (*state).size << 1;
                if gz_load(state, (*state).out, sz2, &raw mut (*state).x.have) == -1 {
                    return -1;
                }
                (*state).x.next = (*state).out;
                return 0;
            }
            _ => {
                // GZIP: -> GZIP or LOOK (if end of gzip stream)
                (*strm).avail_out = (*state).size << 1;
                (*strm).next_out = (*state).out;
                if gz_decomp(state) == -1 {
                    return -1;
                }
            }
        }
        if !((*state).x.have == 0 && ((*state).eof == 0 || (*strm).avail_in != 0)) {
            break;
        }
    }
    0
}

// C: gzread.c:gz_skip
unsafe fn gz_skip(state: St, mut len: i64) -> c_int {
    // skip over len bytes or reach end-of-file, whichever comes first
    while len != 0 {
        if (*state).x.have != 0 {
            // skip over whatever is in output buffer
            let n = if gt_off((*state).x.have) || (*state).x.have as i64 > len {
                len as c_uint
            } else {
                (*state).x.have
            };
            (*state).x.have -= n;
            (*state).x.next = (*state).x.next.add(n as usize);
            (*state).x.pos += n as i64;
            len -= n as i64;
        } else if (*state).eof != 0 && (*state).strm.avail_in == 0 {
            // output buffer empty -- return if we're at the end of the input
            break;
        } else {
            // need more data to skip -- load up output buffer; get more output, looking for header if required
            if gz_fetch(state) == -1 {
                return -1;
            }
        }
    }
    0
}

// C: gzread.c:gz_read
unsafe fn gz_read(state: St, mut buf: *mut u8, mut len: usize) -> usize {
    // if len is zero, avoid unnecessary operations
    if len == 0 {
        return 0;
    }
    // process a skip request
    if (*state).seek != 0 {
        (*state).seek = 0;
        if gz_skip(state, (*state).skip) == -1 {
            return 0;
        }
    }
    // get len bytes to buf, or less than len if at the end
    let mut got: usize = 0;
    loop {
        // set n to the maximum amount of len that fits in an unsigned int
        let mut n: c_uint = c_uint::MAX;
        if n as usize > len {
            n = len as c_uint;
        }
        if (*state).x.have != 0 {
            // first just try copying data from the output buffer
            if (*state).x.have < n {
                n = (*state).x.have;
            }
            std::ptr::copy_nonoverlapping((*state).x.next, buf, n as usize);
            (*state).x.next = (*state).x.next.add(n as usize);
            (*state).x.have -= n;
        } else if (*state).eof != 0 && (*state).strm.avail_in == 0 {
            // output buffer empty -- return if we're at the end of the input
            (*state).past = 1; // tried to read past end
            break;
        } else if (*state).how == LOOK || n < ((*state).size << 1) {
            // need output data -- for small len or new stream load up our output buffer
            if gz_fetch(state) == -1 {
                return 0;
            }
            continue; // no progress yet -- go back to copy above
        } else if (*state).how == COPY {
            // large len -- read directly into user buffer
            if gz_load(state, buf, n, &mut n) == -1 {
                return 0;
            }
        } else {
            // large len -- decompress directly into user buffer (state->how == GZIP)
            (*state).strm.avail_out = n;
            (*state).strm.next_out = buf;
            if gz_decomp(state) == -1 {
                return 0;
            }
            n = (*state).x.have;
            (*state).x.have = 0;
        }

        // update progress
        len -= n as usize;
        buf = buf.add(n as usize);
        got += n as usize;
        (*state).x.pos += n as i64;
        if len == 0 {
            break;
        }
    }
    // return number of bytes read into user buffer
    got
}

/// C: gzread.c:gzread
#[no_mangle]
pub unsafe extern "C" fn gzread(file: gzFile, buf: *mut c_void, len: c_uint) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        // check that we're reading and that there's no (serious) error
        if (*state).mode != GZ_READ || ((*state).err != Z_OK && (*state).err != Z_BUF_ERROR) {
            return -1;
        }
        // since an int is returned, make sure len fits in one, otherwise return with an error
        if (len as c_int) < 0 {
            gz_error(
                state,
                Z_STREAM_ERROR,
                b"request does not fit in an int\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        // read len or fewer bytes to buf
        let len = gz_read(state, buf as *mut u8, len as usize) as c_uint;
        // check for an error
        if len == 0 && (*state).err != Z_OK && (*state).err != Z_BUF_ERROR {
            return -1;
        }
        // return the number of bytes read (this is assured to fit in an int)
        len as c_int
    })
}

/// C: gzread.c:gzfread
#[no_mangle]
pub unsafe extern "C" fn gzfread(
    buf: *mut c_void,
    size: usize,
    nitems: usize,
    file: gzFile,
) -> usize {
    guard(0, || {
        if file.is_null() {
            return 0;
        }
        let state = file as St;
        if (*state).mode != GZ_READ || ((*state).err != Z_OK && (*state).err != Z_BUF_ERROR) {
            return 0;
        }
        // compute bytes to read -- error on overflow
        let len = nitems.wrapping_mul(size);
        if size != 0 && len / size != nitems {
            gz_error(
                state,
                Z_STREAM_ERROR,
                b"request does not fit in a size_t\0".as_ptr() as *const c_char,
            );
            return 0;
        }
        // read len or fewer bytes to buf, return the number of full items read
        if len != 0 {
            gz_read(state, buf as *mut u8, len) / size
        } else {
            0
        }
    })
}

/// C: gzread.c:gzgetc
#[no_mangle]
pub unsafe extern "C" fn gzgetc(file: gzFile) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        if (*state).mode != GZ_READ || ((*state).err != Z_OK && (*state).err != Z_BUF_ERROR) {
            return -1;
        }
        // try output buffer (no need to check for skip request)
        if (*state).x.have != 0 {
            (*state).x.have -= 1;
            (*state).x.pos += 1;
            let c = *(*state).x.next;
            (*state).x.next = (*state).x.next.add(1);
            return c as c_int;
        }
        // nothing there -- try gz_read()
        let mut buf = [0u8; 1];
        if gz_read(state, buf.as_mut_ptr(), 1) < 1 {
            -1
        } else {
            buf[0] as c_int
        }
    })
}

/// C: gzread.c:gzgetc_
#[no_mangle]
pub unsafe extern "C" fn gzgetc_(file: gzFile) -> c_int {
    gzgetc(file)
}

/// C: gzread.c:gzungetc
#[no_mangle]
pub unsafe extern "C" fn gzungetc(c: c_int, file: gzFile) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        // in case this was just opened, set up the input buffer
        if (*state).mode == GZ_READ && (*state).how == LOOK && (*state).x.have == 0 {
            let _ = gz_look(state);
        }
        // check that we're reading and that there's no (serious) error
        if (*state).mode != GZ_READ || ((*state).err != Z_OK && (*state).err != Z_BUF_ERROR) {
            return -1;
        }
        // process a skip request
        if (*state).seek != 0 {
            (*state).seek = 0;
            if gz_skip(state, (*state).skip) == -1 {
                return -1;
            }
        }
        // can't push EOF
        if c < 0 {
            return -1;
        }
        // if output buffer empty, put byte at end (allows more pushing)
        if (*state).x.have == 0 {
            (*state).x.have = 1;
            (*state).x.next = (*state).out.add(((*state).size << 1) as usize - 1);
            *(*state).x.next = c as u8;
            (*state).x.pos -= 1;
            (*state).past = 0;
            return c;
        }
        // if no room, give up (must have already done a gzungetc())
        if (*state).x.have == ((*state).size << 1) {
            gz_error(
                state,
                Z_DATA_ERROR,
                b"out of room to push characters\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        // slide output data if needed and insert byte before existing data
        if (*state).x.next == (*state).out {
            let mut src = (*state).out.add((*state).x.have as usize);
            let mut dest = (*state).out.add(((*state).size << 1) as usize);
            while src > (*state).out {
                dest = dest.sub(1);
                src = src.sub(1);
                *dest = *src;
            }
            (*state).x.next = dest;
        }
        (*state).x.have += 1;
        (*state).x.next = (*state).x.next.sub(1);
        *(*state).x.next = c as u8;
        (*state).x.pos -= 1;
        (*state).past = 0;
        c
    })
}

/// C: gzread.c:gzgets
#[no_mangle]
pub unsafe extern "C" fn gzgets(file: gzFile, buf: *mut c_char, len: c_int) -> *mut c_char {
    guard(null_mut(), || {
        // check parameters and get internal structure
        if file.is_null() || buf.is_null() || len < 1 {
            return null_mut();
        }
        let state = file as St;
        if (*state).mode != GZ_READ || ((*state).err != Z_OK && (*state).err != Z_BUF_ERROR) {
            return null_mut();
        }
        // process a skip request
        if (*state).seek != 0 {
            (*state).seek = 0;
            if gz_skip(state, (*state).skip) == -1 {
                return null_mut();
            }
        }
        // copy output bytes up to new line or len - 1, whichever comes first
        let str_ = buf;
        let mut buf = buf;
        let mut left = (len as c_uint) - 1;
        let mut eol: *const c_void;
        if left != 0 {
            loop {
                // assure that something is in the output buffer
                if (*state).x.have == 0 && gz_fetch(state) == -1 {
                    return null_mut(); // error
                }
                if (*state).x.have == 0 {
                    // end of file
                    (*state).past = 1; // read past end
                    break; // return what we have
                }
                // look for end-of-line in current output buffer
                let mut n = if (*state).x.have > left {
                    left
                } else {
                    (*state).x.have
                };
                eol = libc::memchr((*state).x.next as *const c_void, b'\n' as c_int, n as usize);
                if !eol.is_null() {
                    n = (eol as usize - (*state).x.next as usize) as c_uint + 1;
                }
                // copy through end-of-line, or remainder if not found
                std::ptr::copy_nonoverlapping((*state).x.next, buf as *mut u8, n as usize);
                (*state).x.have -= n;
                (*state).x.next = (*state).x.next.add(n as usize);
                (*state).x.pos += n as i64;
                left -= n;
                buf = buf.add(n as usize);
                if !(left != 0 && eol.is_null()) {
                    break;
                }
            }
        }
        // return terminated string, or if nothing, end of file
        if buf == str_ {
            return null_mut();
        }
        *buf = 0;
        str_
    })
}

/// C: gzread.c:gzdirect
#[no_mangle]
pub unsafe extern "C" fn gzdirect(file: gzFile) -> c_int {
    guard(0, || {
        if file.is_null() {
            return 0;
        }
        let state = file as St;
        // if the state is not known, but we can find out, then do so
        if (*state).mode == GZ_READ && (*state).how == LOOK && (*state).x.have == 0 {
            let _ = gz_look(state);
        }
        // return 1 if transparent, 0 if processing a gzip stream
        (*state).direct
    })
}

/// C: gzread.c:gzclose_r
#[no_mangle]
pub unsafe extern "C" fn gzclose_r(file: gzFile) -> c_int {
    guard(Z_STREAM_ERROR, || {
        if file.is_null() {
            return Z_STREAM_ERROR;
        }
        let state = file as St;
        // check that we're reading
        if (*state).mode != GZ_READ {
            return Z_STREAM_ERROR;
        }
        // free memory and close file
        if (*state).size != 0 {
            inflateEnd(&raw mut (*state).strm);
            libc::free((*state).out as *mut c_void);
            libc::free((*state).in_ as *mut c_void);
        }
        let err = if (*state).err == Z_BUF_ERROR {
            Z_BUF_ERROR
        } else {
            Z_OK
        };
        gz_error(state, Z_OK, null());
        libc::free((*state).path as *mut c_void);
        let ret = libc::close((*state).fd);
        libc::free(state as *mut c_void);
        if ret != 0 {
            Z_ERRNO
        } else {
            err
        }
    })
}

// --- gzwrite.c ------------------------------------------------------------------------------------------------

// C: gzwrite.c:gz_init
unsafe fn gz_init(state: St) -> c_int {
    let strm = &raw mut (*state).strm;

    // allocate input buffer (double size for gzprintf)
    (*state).in_ = libc::malloc(((*state).want as usize) << 1) as *mut u8;
    if (*state).in_.is_null() {
        gz_error(
            state,
            Z_MEM_ERROR,
            b"out of memory\0".as_ptr() as *const c_char,
        );
        return -1;
    }

    // only need output buffer and deflate state if compressing
    if (*state).direct == 0 {
        // allocate output buffer
        (*state).out = libc::malloc((*state).want as usize) as *mut u8;
        if (*state).out.is_null() {
            libc::free((*state).in_ as *mut c_void);
            gz_error(
                state,
                Z_MEM_ERROR,
                b"out of memory\0".as_ptr() as *const c_char,
            );
            return -1;
        }

        // allocate deflate memory, set up for gzip compression
        (*strm).zalloc = None;
        (*strm).zfree = None;
        (*strm).opaque = null_mut();
        let ret = deflateInit2_(
            strm,
            (*state).level,
            Z_DEFLATED,
            MAX_WBITS + 16,
            MEMLEVEL,
            (*state).strategy,
            b"1.3.1\0".as_ptr() as *const c_char,
            std::mem::size_of::<z_stream>() as c_int,
        );
        if ret != Z_OK {
            libc::free((*state).out as *mut c_void);
            libc::free((*state).in_ as *mut c_void);
            gz_error(
                state,
                Z_MEM_ERROR,
                b"out of memory\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        (*strm).next_in = null();
    }

    // mark state as initialized
    (*state).size = (*state).want;

    // initialize write buffer if compressing
    if (*state).direct == 0 {
        (*strm).avail_out = (*state).size;
        (*strm).next_out = (*state).out;
        (*state).x.next = (*strm).next_out;
    }
    0
}

// C: gzwrite.c:gz_comp
unsafe fn gz_comp(state: St, flush: c_int) -> c_int {
    let max: c_uint = (c_uint::MAX >> 2) + 1;
    let strm = &raw mut (*state).strm;

    // allocate memory if this is the first time through
    if (*state).size == 0 && gz_init(state) == -1 {
        return -1;
    }

    // write directly if requested
    if (*state).direct != 0 {
        while (*strm).avail_in != 0 {
            let put = if (*strm).avail_in > max {
                max
            } else {
                (*strm).avail_in
            };
            let writ =
                libc::write((*state).fd, (*strm).next_in as *const c_void, put as usize) as c_int;
            if writ < 0 {
                gz_error(state, Z_ERRNO, zstrerror());
                return -1;
            }
            (*strm).avail_in -= writ as c_uint;
            (*strm).next_in = (*strm).next_in.add(writ as usize);
        }
        return 0;
    }

    // check for a pending reset
    if (*state).reset != 0 {
        // don't start a new gzip member unless there is data to write
        if (*strm).avail_in == 0 {
            return 0;
        }
        deflateReset(strm);
        (*state).reset = 0;
    }

    // run deflate() on provided input until it produces no more output
    let mut ret = Z_OK;
    loop {
        // write out current buffer contents if full, or if flushing, but if doing Z_FINISH then don't write until
        // we get to Z_STREAM_END
        if (*strm).avail_out == 0
            || (flush != Z_NO_FLUSH && (flush != Z_FINISH || ret == Z_STREAM_END))
        {
            while (*strm).next_out > (*state).x.next {
                let pending = (*strm).next_out as usize - (*state).x.next as usize;
                let put = if pending as i64 > max as i64 {
                    max
                } else {
                    pending as c_uint
                };
                let writ = libc::write((*state).fd, (*state).x.next as *const c_void, put as usize)
                    as c_int;
                if writ < 0 {
                    gz_error(state, Z_ERRNO, zstrerror());
                    return -1;
                }
                (*state).x.next = (*state).x.next.add(writ as usize);
            }
            if (*strm).avail_out == 0 {
                (*strm).avail_out = (*state).size;
                (*strm).next_out = (*state).out;
                (*state).x.next = (*state).out;
            }
        }

        // compress
        let mut have = (*strm).avail_out;
        ret = deflate(strm, flush);
        if ret == Z_STREAM_ERROR {
            gz_error(
                state,
                Z_STREAM_ERROR,
                b"internal error: deflate stream corrupt\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        have -= (*strm).avail_out;
        if have == 0 {
            break;
        }
    }

    // if that completed a deflate stream, allow another to start
    if flush == Z_FINISH {
        (*state).reset = 1;
    }
    // all done, no errors
    0
}

// C: gzwrite.c:gz_zero
unsafe fn gz_zero(state: St, mut len: i64) -> c_int {
    let strm = &raw mut (*state).strm;

    // consume whatever's left in the input buffer
    if (*strm).avail_in != 0 && gz_comp(state, Z_NO_FLUSH) == -1 {
        return -1;
    }

    // compress len zeros (len guaranteed > 0)
    let mut first = true;
    while len != 0 {
        let n = if gt_off((*state).size) || (*state).size as i64 > len {
            len as c_uint
        } else {
            (*state).size
        };
        if first {
            std::ptr::write_bytes((*state).in_, 0, n as usize);
            first = false;
        }
        (*strm).avail_in = n;
        (*strm).next_in = (*state).in_;
        (*state).x.pos += n as i64;
        if gz_comp(state, Z_NO_FLUSH) == -1 {
            return -1;
        }
        len -= n as i64;
    }
    0
}

// C: gzwrite.c:gz_write
unsafe fn gz_write(state: St, mut buf: *const u8, mut len: usize) -> usize {
    let put = len;

    // if len is zero, avoid unnecessary operations
    if len == 0 {
        return 0;
    }
    // allocate memory if this is the first time through
    if (*state).size == 0 && gz_init(state) == -1 {
        return 0;
    }
    // check for seek request
    if (*state).seek != 0 {
        (*state).seek = 0;
        if gz_zero(state, (*state).skip) == -1 {
            return 0;
        }
    }

    // for small len, copy to input buffer, otherwise compress directly
    if len < (*state).size as usize {
        // copy to input buffer, compress when full
        loop {
            if (*state).strm.avail_in == 0 {
                (*state).strm.next_in = (*state).in_;
            }
            let have = ((*state).strm.next_in as usize + (*state).strm.avail_in as usize
                - (*state).in_ as usize) as c_uint;
            let mut copy = (*state).size - have;
            if copy as usize > len {
                copy = len as c_uint;
            }
            std::ptr::copy_nonoverlapping(buf, (*state).in_.add(have as usize), copy as usize);
            (*state).strm.avail_in += copy;
            (*state).x.pos += copy as i64;
            buf = buf.add(copy as usize);
            len -= copy as usize;
            if len != 0 && gz_comp(state, Z_NO_FLUSH) == -1 {
                return 0;
            }
            if len == 0 {
                break;
            }
        }
    } else {
        // consume whatever's left in the input buffer
        if (*state).strm.avail_in != 0 && gz_comp(state, Z_NO_FLUSH) == -1 {
            return 0;
        }
        // directly compress user buffer to file
        (*state).strm.next_in = buf;
        loop {
            let mut n: c_uint = c_uint::MAX;
            if n as usize > len {
                n = len as c_uint;
            }
            (*state).strm.avail_in = n;
            (*state).x.pos += n as i64;
            if gz_comp(state, Z_NO_FLUSH) == -1 {
                return 0;
            }
            len -= n as usize;
            if len == 0 {
                break;
            }
        }
    }
    // input was all buffered or compressed
    put
}

/// C: gzwrite.c:gzwrite
#[no_mangle]
pub unsafe extern "C" fn gzwrite(file: gzFile, buf: *const c_void, len: c_uint) -> c_int {
    guard(0, || {
        if file.is_null() {
            return 0;
        }
        let state = file as St;
        // check that we're writing and that there's no error
        if (*state).mode != GZ_WRITE || (*state).err != Z_OK {
            return 0;
        }
        // since an int is returned, make sure len fits in one, otherwise return with an error
        if (len as c_int) < 0 {
            gz_error(
                state,
                Z_DATA_ERROR,
                b"requested length does not fit in int\0".as_ptr() as *const c_char,
            );
            return 0;
        }
        // write len bytes from buf (the return value will fit in an int)
        gz_write(state, buf as *const u8, len as usize) as c_int
    })
}

/// C: gzwrite.c:gzfwrite
#[no_mangle]
pub unsafe extern "C" fn gzfwrite(
    buf: *const c_void,
    size: usize,
    nitems: usize,
    file: gzFile,
) -> usize {
    guard(0, || {
        if file.is_null() {
            return 0;
        }
        let state = file as St;
        if (*state).mode != GZ_WRITE || (*state).err != Z_OK {
            return 0;
        }
        // compute bytes to read -- error on overflow
        let len = nitems.wrapping_mul(size);
        if size != 0 && len / size != nitems {
            gz_error(
                state,
                Z_STREAM_ERROR,
                b"request does not fit in a size_t\0".as_ptr() as *const c_char,
            );
            return 0;
        }
        // write len bytes to buf, return the number of full items written
        if len != 0 {
            gz_write(state, buf as *const u8, len) / size
        } else {
            0
        }
    })
}

/// C: gzwrite.c:gzputc
#[no_mangle]
pub unsafe extern "C" fn gzputc(file: gzFile, c: c_int) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        let strm = &raw mut (*state).strm;
        // check that we're writing and that there's no error
        if (*state).mode != GZ_WRITE || (*state).err != Z_OK {
            return -1;
        }
        // check for seek request
        if (*state).seek != 0 {
            (*state).seek = 0;
            if gz_zero(state, (*state).skip) == -1 {
                return -1;
            }
        }
        // try writing to input buffer for speed (state->size == 0 if buffer not initialized)
        if (*state).size != 0 {
            if (*strm).avail_in == 0 {
                (*strm).next_in = (*state).in_;
            }
            let have = ((*strm).next_in as usize + (*strm).avail_in as usize
                - (*state).in_ as usize) as c_uint;
            if have < (*state).size {
                *(*state).in_.add(have as usize) = c as u8;
                (*strm).avail_in += 1;
                (*state).x.pos += 1;
                return c & 0xff;
            }
        }
        // no room in buffer or not initialized, use gz_write()
        let buf = [c as u8];
        if gz_write(state, buf.as_ptr(), 1) != 1 {
            return -1;
        }
        c & 0xff
    })
}

/// C: gzwrite.c:gzputs
#[no_mangle]
pub unsafe extern "C" fn gzputs(file: gzFile, s: *const c_char) -> c_int {
    guard(-1, || {
        if file.is_null() {
            return -1;
        }
        let state = file as St;
        // check that we're writing and that there's no error
        if (*state).mode != GZ_WRITE || (*state).err != Z_OK {
            return -1;
        }
        // write string
        let len = cstrlen(s);
        if (len as c_int) < 0 || (len as c_uint) as usize != len {
            gz_error(
                state,
                Z_STREAM_ERROR,
                b"string length does not fit in int\0".as_ptr() as *const c_char,
            );
            return -1;
        }
        let put = gz_write(state, s as *const u8, len);
        if put < len {
            -1
        } else {
            len as c_int
        }
    })
}

// The C shim (csrc/gzprintf.c) defines the C-variadic functions; `gzprintf` / `gzvprintf` are exported from Rust as
// naked tail-call trampolines so that they appear in the cdylib's export list and the call (argument registers,
// stack arguments, %al on x86_64, the va_list) reaches the shim unchanged.
extern "C" {
    fn zcapi_gzprintf();
    fn zcapi_gzvprintf();
}

/// C: gzwrite.c:gzprintf (C-variadic; implemented by the C shim)
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn gzprintf() {
    #[cfg(target_arch = "aarch64")]
    core::arch::naked_asm!("b {f}", f = sym zcapi_gzprintf);
    #[cfg(target_arch = "x86_64")]
    core::arch::naked_asm!("jmp {f}@PLT", f = sym zcapi_gzprintf);
}

/// C: gzwrite.c:gzvprintf (takes a `va_list`; implemented by the C shim)
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn gzvprintf() {
    #[cfg(target_arch = "aarch64")]
    core::arch::naked_asm!("b {f}", f = sym zcapi_gzvprintf);
    #[cfg(target_arch = "x86_64")]
    core::arch::naked_asm!("jmp {f}@PLT", f = sym zcapi_gzvprintf);
}

/// First half of gzwrite.c:gzvprintf() (everything before the `vsnprintf` into the input buffer). Returns 1 to
/// proceed (`*next`/`*size` describe the free space, `next[size - 1]` is zeroed), else 0 with the result in `*ret`.
#[no_mangle]
pub unsafe extern "C" fn zcapi_gzprintf_begin(
    file: gzFile,
    next: *mut *mut c_char,
    size: *mut c_uint,
    ret: *mut c_int,
) -> c_int {
    guard(
        {
            *ret = Z_STREAM_ERROR;
            0
        },
        || {
            // get internal structure
            if file.is_null() {
                *ret = Z_STREAM_ERROR;
                return 0;
            }
            let state = file as St;
            let strm = &raw mut (*state).strm;
            // check that we're writing and that there's no error
            if (*state).mode != GZ_WRITE || (*state).err != Z_OK {
                *ret = Z_STREAM_ERROR;
                return 0;
            }
            // make sure we have some buffer space
            if (*state).size == 0 && gz_init(state) == -1 {
                *ret = (*state).err;
                return 0;
            }
            // check for seek request
            if (*state).seek != 0 {
                (*state).seek = 0;
                if gz_zero(state, (*state).skip) == -1 {
                    *ret = (*state).err;
                    return 0;
                }
            }
            // the input buffer is double-sized just for this function, so there is guaranteed to be state->size
            // bytes available after the current contents
            if (*strm).avail_in == 0 {
                (*strm).next_in = (*state).in_;
            }
            let n = (*state)
                .in_
                .add((*strm).next_in as usize - (*state).in_ as usize + (*strm).avail_in as usize)
                as *mut c_char;
            *n.add((*state).size as usize - 1) = 0;
            *next = n;
            *size = (*state).size;
            1
        },
    )
}

/// Second half of gzwrite.c:gzvprintf(): `len` is the vsnprintf() result for the buffer handed out by `begin`.
#[no_mangle]
pub unsafe extern "C" fn zcapi_gzprintf_end(
    file: gzFile,
    next: *mut c_char,
    _size: c_uint,
    len: c_int,
) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let state = file as St;
        let strm = &raw mut (*state).strm;
        // check that printf() results fit in buffer
        if len == 0 || len as c_uint >= (*state).size || *next.add((*state).size as usize - 1) != 0
        {
            return 0;
        }
        // update buffer and position, compress first half if past that
        (*strm).avail_in += len as c_uint;
        (*state).x.pos += len as i64;
        if (*strm).avail_in >= (*state).size {
            let left = (*strm).avail_in - (*state).size;
            (*strm).avail_in = (*state).size;
            if gz_comp(state, Z_NO_FLUSH) == -1 {
                return (*state).err;
            }
            std::ptr::copy(
                (*state).in_.add((*state).size as usize),
                (*state).in_,
                left as usize,
            );
            (*strm).next_in = (*state).in_;
            (*strm).avail_in = left;
        }
        len
    })
}

/// C: gzwrite.c:gzflush
#[no_mangle]
pub unsafe extern "C" fn gzflush(file: gzFile, flush: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        if file.is_null() {
            return Z_STREAM_ERROR;
        }
        let state = file as St;
        // check that we're writing and that there's no error
        if (*state).mode != GZ_WRITE || (*state).err != Z_OK {
            return Z_STREAM_ERROR;
        }
        // check flush parameter
        if !(0..=Z_FINISH).contains(&flush) {
            return Z_STREAM_ERROR;
        }
        // check for seek request
        if (*state).seek != 0 {
            (*state).seek = 0;
            if gz_zero(state, (*state).skip) == -1 {
                return (*state).err;
            }
        }
        // compress remaining data with requested flush
        let _ = gz_comp(state, flush);
        (*state).err
    })
}

/// C: gzwrite.c:gzsetparams
#[no_mangle]
pub unsafe extern "C" fn gzsetparams(file: gzFile, level: c_int, strategy: c_int) -> c_int {
    guard(Z_STREAM_ERROR, || {
        if file.is_null() {
            return Z_STREAM_ERROR;
        }
        let state = file as St;
        let strm = &raw mut (*state).strm;
        // check that we're writing and that there's no error
        if (*state).mode != GZ_WRITE || (*state).err != Z_OK || (*state).direct != 0 {
            return Z_STREAM_ERROR;
        }
        // if no change is requested, then do nothing
        if level == (*state).level && strategy == (*state).strategy {
            return Z_OK;
        }
        // check for seek request
        if (*state).seek != 0 {
            (*state).seek = 0;
            if gz_zero(state, (*state).skip) == -1 {
                return (*state).err;
            }
        }
        // change compression parameters for subsequent input
        if (*state).size != 0 {
            // flush previous input with previous parameters before changing
            if (*strm).avail_in != 0 && gz_comp(state, Z_BLOCK) == -1 {
                return (*state).err;
            }
            deflateParams(strm, level, strategy);
        }
        (*state).level = level;
        (*state).strategy = strategy;
        Z_OK
    })
}

/// C: gzwrite.c:gzclose_w
#[no_mangle]
pub unsafe extern "C" fn gzclose_w(file: gzFile) -> c_int {
    guard(Z_STREAM_ERROR, || {
        let mut ret = Z_OK;
        if file.is_null() {
            return Z_STREAM_ERROR;
        }
        let state = file as St;
        // check that we're writing
        if (*state).mode != GZ_WRITE {
            return Z_STREAM_ERROR;
        }
        // check for seek request
        if (*state).seek != 0 {
            (*state).seek = 0;
            if gz_zero(state, (*state).skip) == -1 {
                ret = (*state).err;
            }
        }
        // flush, free memory, and close file
        if gz_comp(state, Z_FINISH) == -1 {
            ret = (*state).err;
        }
        if (*state).size != 0 {
            if (*state).direct == 0 {
                let _ = deflateEnd(&raw mut (*state).strm);
                libc::free((*state).out as *mut c_void);
            }
            libc::free((*state).in_ as *mut c_void);
        }
        gz_error(state, Z_OK, null());
        libc::free((*state).path as *mut c_void);
        if libc::close((*state).fd) == -1 {
            ret = Z_ERRNO;
        }
        libc::free(state as *mut c_void);
        ret
    })
}

/// C: gzclose.c:gzclose
#[no_mangle]
pub unsafe extern "C" fn gzclose(file: gzFile) -> c_int {
    if file.is_null() {
        return Z_STREAM_ERROR;
    }
    let state = file as St;
    if (*state).mode == GZ_READ {
        gzclose_r(file)
    } else {
        gzclose_w(file)
    }
}
