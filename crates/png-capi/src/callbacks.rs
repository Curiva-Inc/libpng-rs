//! Adapters from C callback function pointers to the core's boxed closures. Every call goes through the shim's
//! `png_rs_call_*` guard wrappers: a callback that longjmps (directly or through `png_error`) comes back here as a
//! `longjmp` value, which becomes an `Err(PngError)` that propagates through the core up to the API boundary.
use crate::ffi::*;
use crate::shim::*;
use crate::util::nul_terminated;
use rs_libpng::{
    ErrorFn, FlushFn, Info, Png, PngError, ProgInfoFn, ProgRowFn, ReadFn, Result, RowInfo,
    StatusFn, UnknownChunk, UserChunkFn, UserTransformFn, WarnFn, WriteFn,
};
use std::os::raw::c_char;

/// The pointer handed to the application's callback. When `png` is the core struct embedded in the `PngS` that `p`
/// designates (always, except for warnings raised while `png_create_*_struct` is still building the core), pass the
/// pointer derived from the live `&mut Png` so the optimiser must assume the callback can read and modify the core
/// through it (applications call `png_get_*`/`png_set_*` from callbacks). `PngS` is `repr(C)` with `png` first.
fn derive(png: &mut Png, p: png_structp) -> png_structp {
    if std::ptr::eq(png as *mut Png as *const u8, p as *const u8) {
        png as *mut Png as png_structp
    } else {
        p
    }
}

fn jumped(jv: i32) -> PngError {
    PngError {
        message: b"longjmp from user callback".to_vec(),
        longjmp_val: jv,
    }
}

pub fn error_closure(
    f: unsafe extern "C" fn(png_structp, *const c_char),
    p: png_structp,
) -> ErrorFn {
    Box::new(move |png: &mut Png, msg: &[u8]| -> Option<i32> {
        let cmsg = nul_terminated(msg);
        let pp = derive(png, p);
        let mut jv = 0;
        // SAFETY: `f` is the application's handler, `p` the live handle, `cmsg` a NUL-terminated buffer.
        let j = unsafe { png_rs_call_error(pp, f, cmsg.as_ptr() as *const c_char, &mut jv) };
        if j != 0 {
            Some(jv)
        } else {
            None
        }
    })
}

pub fn warning_closure(
    f: unsafe extern "C" fn(png_structp, *const c_char),
    p: png_structp,
) -> WarnFn {
    error_closure(f, p)
}

pub fn read_closure(
    f: unsafe extern "C" fn(png_structp, *mut u8, usize),
    p: png_structp,
) -> ReadFn {
    Box::new(move |png: &mut Png, buf: &mut [u8]| -> Result<()> {
        let pp = derive(png, p);
        let mut jv = 0;
        // SAFETY: the callback gets a buffer of exactly `buf.len()` writable bytes.
        let j = unsafe { png_rs_call_rw(pp, f, buf.as_mut_ptr(), buf.len(), &mut jv) };
        if j != 0 {
            Err(jumped(jv))
        } else {
            Ok(())
        }
    })
}

pub fn write_closure(
    f: unsafe extern "C" fn(png_structp, *mut u8, usize),
    p: png_structp,
) -> WriteFn {
    Box::new(move |png: &mut Png, buf: &[u8]| -> Result<()> {
        let pp = derive(png, p);
        let mut jv = 0;
        // SAFETY: C's png_rw_ptr takes a non-const buffer but a write callback must not modify it.
        let j = unsafe { png_rs_call_rw(pp, f, buf.as_ptr() as *mut u8, buf.len(), &mut jv) };
        if j != 0 {
            Err(jumped(jv))
        } else {
            Ok(())
        }
    })
}

pub fn flush_closure(f: unsafe extern "C" fn(png_structp), p: png_structp) -> FlushFn {
    Box::new(move |png: &mut Png| -> Result<()> {
        let pp = derive(png, p);
        let mut jv = 0;
        // SAFETY: application flush callback with the live handle.
        let j = unsafe { png_rs_call_flush(pp, f, &mut jv) };
        if j != 0 {
            Err(jumped(jv))
        } else {
            Ok(())
        }
    })
}

pub fn status_closure(f: unsafe extern "C" fn(png_structp, u32, i32), p: png_structp) -> StatusFn {
    Box::new(move |png: &mut Png, row: u32, pass: i32| -> Result<()> {
        let pp = derive(png, p);
        let mut jv = 0;
        // SAFETY: application status callback with the live handle.
        let j = unsafe { png_rs_call_status(pp, f, row, pass, &mut jv) };
        if j != 0 {
            Err(jumped(jv))
        } else {
            Ok(())
        }
    })
}

pub fn transform_closure(
    f: unsafe extern "C" fn(png_structp, *mut CRowInfo, *mut u8),
    p: png_structp,
) -> UserTransformFn {
    Box::new(
        move |png: &mut Png, ri: &mut RowInfo, row: &mut [u8]| -> Result<()> {
            let mut c = CRowInfo {
                width: ri.width,
                rowbytes: ri.rowbytes,
                color_type: ri.color_type,
                bit_depth: ri.bit_depth,
                channels: ri.channels,
                pixel_depth: ri.pixel_depth,
            };
            let pp = derive(png, p);
            let mut jv = 0;
            // SAFETY: the callback gets the row info and the (writable) row buffer.
            let j = unsafe { png_rs_call_transform(pp, f, &mut c, row.as_mut_ptr(), &mut jv) };
            if j != 0 {
                return Err(jumped(jv));
            }
            ri.width = c.width;
            ri.rowbytes = c.rowbytes;
            ri.color_type = c.color_type;
            ri.bit_depth = c.bit_depth;
            ri.channels = c.channels;
            ri.pixel_depth = c.pixel_depth;
            Ok(())
        },
    )
}

pub fn user_chunk_closure(
    f: unsafe extern "C" fn(png_structp, *mut CUnknownChunk) -> i32,
    p: png_structp,
) -> UserChunkFn {
    Box::new(
        move |png: &mut Png, chunk: &mut UnknownChunk| -> Result<i32> {
            let mut c = CUnknownChunk {
                name: chunk.name,
                data: chunk.data.as_mut_ptr(),
                size: chunk.data.len(),
                location: chunk.location,
            };
            let mut ret = 0;
            let pp = derive(png, p);
            let mut jv = 0;
            // SAFETY: the callback gets a C view of the chunk that stays valid for the duration of the call.
            let j = unsafe { png_rs_call_chunk(pp, f, &mut c, &mut ret, &mut jv) };
            if j != 0 {
                return Err(jumped(jv));
            }
            chunk.location = c.location;
            Ok(ret)
        },
    )
}

pub fn info_closure(f: unsafe extern "C" fn(png_structp, png_infop), p: png_structp) -> ProgInfoFn {
    Box::new(move |png: &mut Png, info: &mut Info| -> Result<()> {
        let pp = derive(png, p);
        let mut jv = 0;
        // The core passes the `Info` that lives inside an `InfoS` (first field), so the cast is the handle.
        let ip = info as *mut Info as png_infop;
        // SAFETY: see above; the callback may read the info and call png_set_*/png_get_* on it.
        unsafe { (*ip).touch() };
        let j = unsafe { png_rs_call_info(pp, f, ip, &mut jv) };
        if j != 0 {
            Err(jumped(jv))
        } else {
            Ok(())
        }
    })
}

pub fn row_closure(
    f: unsafe extern "C" fn(png_structp, *mut u8, u32, i32),
    p: png_structp,
) -> ProgRowFn {
    Box::new(
        move |png: &mut Png, row: Option<&mut [u8]>, num: u32, pass: i32| -> Result<()> {
            let rp = match row {
                Some(r) => r.as_mut_ptr(),
                None => std::ptr::null_mut(),
            };
            let pp = derive(png, p);
            let mut jv = 0;
            // SAFETY: application row callback; `rp` is NULL or the new row.
            let j = unsafe { png_rs_call_row(pp, f, rp, num, pass, &mut jv) };
            if j != 0 {
                Err(jumped(jv))
            } else {
                Ok(())
            }
        },
    )
}
