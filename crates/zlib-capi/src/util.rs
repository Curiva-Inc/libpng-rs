//! compress.c / uncompr.c / adler32.c / crc32.c public API (C: the functions of the same names).

use crate::stream::{deflate, deflateEnd, deflateInit_, inflate, inflateEnd, inflateInit_};
use crate::z_stream;
use rs_zlib::{adler32 as radler, consts::*, crc32 as rcrc};
use std::os::raw::{c_int, c_long, c_uint, c_ulong};

const MAX: c_uint = c_uint::MAX;

fn zeroed_stream() -> z_stream {
    // SAFETY: every field of z_stream is an integer, a raw pointer or an `Option<fn>`: all-zero is a valid value
    // (Z_NULL pointers, no allocator, zero counters).
    unsafe { std::mem::zeroed() }
}

const VERSION: &[u8] = b"1.3.1\0";

/// C: compress.c:compress2
#[no_mangle]
pub unsafe extern "C" fn compress2(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    mut source_len: c_ulong,
    level: c_int,
) -> c_int {
    crate::guard(Z_STREAM_ERROR, || {
        let mut stream = zeroed_stream();
        let mut left = *dest_len;
        *dest_len = 0;
        let err = deflateInit_(
            &mut stream,
            level,
            VERSION.as_ptr() as *const _,
            std::mem::size_of::<z_stream>() as c_int,
        );
        if err != Z_OK {
            return err;
        }
        stream.next_out = dest;
        stream.avail_out = 0;
        stream.next_in = source;
        stream.avail_in = 0;
        let mut err;
        loop {
            if stream.avail_out == 0 {
                stream.avail_out = if left > MAX as c_ulong {
                    MAX
                } else {
                    left as c_uint
                };
                left -= stream.avail_out as c_ulong;
            }
            if stream.avail_in == 0 {
                stream.avail_in = if source_len > MAX as c_ulong {
                    MAX
                } else {
                    source_len as c_uint
                };
                source_len -= stream.avail_in as c_ulong;
            }
            err = deflate(
                &mut stream,
                if source_len != 0 {
                    Z_NO_FLUSH
                } else {
                    Z_FINISH
                },
            );
            if err != Z_OK {
                break;
            }
        }
        *dest_len = stream.total_out;
        deflateEnd(&mut stream);
        if err == Z_STREAM_END {
            Z_OK
        } else {
            err
        }
    })
}

/// C: compress.c:compress
#[no_mangle]
pub unsafe extern "C" fn compress(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    source_len: c_ulong,
) -> c_int {
    compress2(dest, dest_len, source, source_len, Z_DEFAULT_COMPRESSION)
}

/// C: compress.c:compressBound
#[no_mangle]
pub unsafe extern "C" fn compressBound(source_len: c_ulong) -> c_ulong {
    rs_zlib::compress_bound(source_len as u64) as c_ulong
}

/// C: uncompr.c:uncompress2
#[no_mangle]
pub unsafe extern "C" fn uncompress2(
    mut dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    source_len: *mut c_ulong,
) -> c_int {
    crate::guard(Z_STREAM_ERROR, || {
        let mut buf = [0u8; 1]; // for detection of incomplete stream when *destLen == 0
        let mut len = *source_len;
        let mut left;
        if *dest_len != 0 {
            left = *dest_len;
            *dest_len = 0;
        } else {
            left = 1;
            dest = buf.as_mut_ptr();
        }
        let use_buf = dest == buf.as_mut_ptr();
        let mut stream = zeroed_stream();
        stream.next_in = source;
        stream.avail_in = 0;
        let err = inflateInit_(
            &mut stream,
            VERSION.as_ptr() as *const _,
            std::mem::size_of::<z_stream>() as c_int,
        );
        if err != Z_OK {
            return err;
        }
        stream.next_out = dest;
        stream.avail_out = 0;
        let mut err;
        loop {
            if stream.avail_out == 0 {
                stream.avail_out = if left > MAX as c_ulong {
                    MAX
                } else {
                    left as c_uint
                };
                left -= stream.avail_out as c_ulong;
            }
            if stream.avail_in == 0 {
                stream.avail_in = if len > MAX as c_ulong {
                    MAX
                } else {
                    len as c_uint
                };
                len -= stream.avail_in as c_ulong;
            }
            err = inflate(&mut stream, Z_NO_FLUSH);
            if err != Z_OK {
                break;
            }
        }
        *source_len -= len + stream.avail_in as c_ulong;
        if !use_buf {
            *dest_len = stream.total_out;
        } else if stream.total_out != 0 && err == Z_BUF_ERROR {
            left = 1;
        }
        inflateEnd(&mut stream);
        if err == Z_STREAM_END {
            Z_OK
        } else if err == Z_NEED_DICT
            || (err == Z_BUF_ERROR && left + stream.avail_out as c_ulong != 0)
        {
            Z_DATA_ERROR
        } else {
            err
        }
    })
}

/// C: uncompr.c:uncompress
#[no_mangle]
pub unsafe extern "C" fn uncompress(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    mut source_len: c_ulong,
) -> c_int {
    uncompress2(dest, dest_len, source, &mut source_len)
}

unsafe fn opt_slice<'a>(p: *const u8, n: usize) -> Option<&'a [u8]> {
    if p.is_null() {
        None
    } else if n == 0 {
        Some(&[])
    } else {
        // SAFETY: the zlib API contract: `p` is valid for `n` bytes.
        Some(unsafe { std::slice::from_raw_parts(p, n) })
    }
}

/// C: adler32.c:adler32_z
#[no_mangle]
pub unsafe extern "C" fn adler32_z(adler: c_ulong, buf: *const u8, len: usize) -> c_ulong {
    crate::guard(1, || {
        radler::adler32_z(adler as u32, opt_slice(buf, len)) as c_ulong
    })
}

/// C: adler32.c:adler32
#[no_mangle]
pub unsafe extern "C" fn adler32(adler: c_ulong, buf: *const u8, len: c_uint) -> c_ulong {
    adler32_z(adler, buf, len as usize)
}

/// C: adler32.c:adler32_combine64
#[no_mangle]
pub unsafe extern "C" fn adler32_combine64(adler1: c_ulong, adler2: c_ulong, len2: i64) -> c_ulong {
    radler::adler32_combine(adler1 as u32, adler2 as u32, len2) as c_ulong
}

/// C: adler32.c:adler32_combine
#[no_mangle]
pub unsafe extern "C" fn adler32_combine(
    adler1: c_ulong,
    adler2: c_ulong,
    len2: c_long,
) -> c_ulong {
    adler32_combine64(adler1, adler2, len2 as i64)
}

/// C: crc32.c:crc32_z
#[no_mangle]
pub unsafe extern "C" fn crc32_z(crc: c_ulong, buf: *const u8, len: usize) -> c_ulong {
    crate::guard(0, || {
        rcrc::crc32_z(crc as u32, opt_slice(buf, len)) as c_ulong
    })
}

/// C: crc32.c:crc32
#[no_mangle]
pub unsafe extern "C" fn crc32(crc: c_ulong, buf: *const u8, len: c_uint) -> c_ulong {
    crc32_z(crc, buf, len as usize)
}

/// C: crc32.c:crc32_combine64
#[no_mangle]
pub unsafe extern "C" fn crc32_combine64(crc1: c_ulong, crc2: c_ulong, len2: i64) -> c_ulong {
    rcrc::crc32_combine(crc1 as u32, crc2 as u32, len2) as c_ulong
}

/// C: crc32.c:crc32_combine
#[no_mangle]
pub unsafe extern "C" fn crc32_combine(crc1: c_ulong, crc2: c_ulong, len2: c_long) -> c_ulong {
    crc32_combine64(crc1, crc2, len2 as i64)
}

/// C: crc32.c:crc32_combine_gen64
#[no_mangle]
pub unsafe extern "C" fn crc32_combine_gen64(len2: i64) -> c_ulong {
    rcrc::crc32_combine_gen(len2) as c_ulong
}

/// C: crc32.c:crc32_combine_gen
#[no_mangle]
pub unsafe extern "C" fn crc32_combine_gen(len2: c_long) -> c_ulong {
    crc32_combine_gen64(len2 as i64)
}

/// C: crc32.c:crc32_combine_op
#[no_mangle]
pub unsafe extern "C" fn crc32_combine_op(crc1: c_ulong, crc2: c_ulong, op: c_ulong) -> c_ulong {
    rcrc::crc32_combine_op(crc1 as u32, crc2 as u32, op as u32) as c_ulong
}

/// C: crc32.c:get_crc_table
#[no_mangle]
pub unsafe extern "C" fn get_crc_table() -> *const u32 {
    rcrc::get_crc_table().as_ptr()
}
