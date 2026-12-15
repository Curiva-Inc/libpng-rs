//! Creation and destruction of the handles: `png_create_{read,write}_struct[_2]`, `png_create_info_struct`,
//! `png_destroy_*`, `png_info_init_3`, `png_set_mem_fn`, `png_get_mem_ptr`.
//!
//! Like C, the `png_struct` and `png_info` objects themselves are allocated through the user's `malloc_fn` when one
//! is given (the memory those callbacks see is counted by the application), with a throw-away `png_struct` standing
//! in for C's `create_struct` / `dummy_struct` so `png_get_mem_ptr()` works inside the callbacks.
use crate::callbacks::*;
use crate::ffi::*;
use crate::handles::*;
use crate::io::{default_flush_closure, default_read_closure, default_write_closure};
use crate::util::*;
use rs_libpng::{Info, Png, PNG_FREE_ROWS, PNG_INFO_IDAT};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

unsafe fn ver_string(v: *const c_char) -> String {
    String::from_utf8_lossy(cstr_bytes(v)).into_owned()
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_struct(
    is_read: bool,
    user_png_ver: *const c_char,
    error_ptr: *mut c_void,
    error_fn: png_error_ptr,
    warn_fn: png_error_ptr,
    mem_ptr: *mut c_void,
    malloc_fn: png_malloc_ptr,
    free_fn: png_free_ptr,
) -> png_structp {
    let dummy = Box::into_raw(make_dummy(
        is_read,
        mem_ptr as usize,
        error_ptr as usize,
        malloc_fn,
        free_fn,
    ));
    let mut jv = 0;
    let raw = user_malloc(dummy, std::mem::size_of::<PngS>(), &mut jv) as png_structp;
    if raw.is_null() {
        drop(Box::from_raw(dummy));
        return ptr::null_mut();
    }
    // The state a freshly created png_struct has before png_create_png_struct() finishes: user callbacks that run
    // during creation (version-check warnings) see a struct with the right error_ptr / mem_ptr.
    let mut png0 = Png::new_raw(is_read);
    png0.mem_ptr = mem_ptr as usize;
    png0.error_ptr = error_ptr as usize;
    ptr::write(
        raw,
        PngS {
            png: png0,
            c: new_cstate(is_read, malloc_fn, free_fn, false),
        },
    );
    let ef = error_fn.map(|f| error_closure(f, raw));
    let wf = warn_fn.map(|f| warning_closure(f, raw));
    let ver = ver_string(user_png_ver);
    let made = catch_unwind(AssertUnwindSafe(|| {
        if is_read {
            Png::create_read_struct_2(&ver, error_ptr as usize, ef, wf, mem_ptr as usize)
        } else {
            Png::create_write_struct_2(&ver, error_ptr as usize, ef, wf, mem_ptr as usize)
        }
    }));
    drop(ver);
    match made {
        Ok(Some(png)) => {
            let old = std::mem::replace(&mut (*raw).png, *png);
            drop(old);
            // png_set_read_fn(png_ptr, NULL, NULL) / png_set_write_fn(png_ptr, NULL, NULL, NULL): FILE* defaults.
            if is_read {
                (*raw).png.set_read_fn(0, Some(default_read_closure()));
            } else {
                (*raw).png.set_write_fn(
                    0,
                    Some(default_write_closure()),
                    Some(default_flush_closure()),
                );
            }
            drop(Box::from_raw(dummy));
            raw
        }
        _ => {
            ptr::drop_in_place(raw);
            user_free(dummy, raw as *mut c_void);
            drop(Box::from_raw(dummy));
            ptr::null_mut()
        }
    }
}

// C: pngread.c:png_create_read_struct
#[no_mangle]
pub unsafe extern "C" fn png_create_read_struct(
    user_png_ver: *const c_char,
    error_ptr: *mut c_void,
    error_fn: png_error_ptr,
    warn_fn: png_error_ptr,
) -> png_structp {
    create_struct(
        true,
        user_png_ver,
        error_ptr,
        error_fn,
        warn_fn,
        ptr::null_mut(),
        None,
        None,
    )
}

// C: pngread.c:png_create_read_struct_2
#[no_mangle]
pub unsafe extern "C" fn png_create_read_struct_2(
    user_png_ver: *const c_char,
    error_ptr: *mut c_void,
    error_fn: png_error_ptr,
    warn_fn: png_error_ptr,
    mem_ptr: *mut c_void,
    malloc_fn: png_malloc_ptr,
    free_fn: png_free_ptr,
) -> png_structp {
    create_struct(
        true,
        user_png_ver,
        error_ptr,
        error_fn,
        warn_fn,
        mem_ptr,
        malloc_fn,
        free_fn,
    )
}

// C: pngwrite.c:png_create_write_struct
#[no_mangle]
pub unsafe extern "C" fn png_create_write_struct(
    user_png_ver: *const c_char,
    error_ptr: *mut c_void,
    error_fn: png_error_ptr,
    warn_fn: png_error_ptr,
) -> png_structp {
    create_struct(
        false,
        user_png_ver,
        error_ptr,
        error_fn,
        warn_fn,
        ptr::null_mut(),
        None,
        None,
    )
}

// C: pngwrite.c:png_create_write_struct_2
#[no_mangle]
pub unsafe extern "C" fn png_create_write_struct_2(
    user_png_ver: *const c_char,
    error_ptr: *mut c_void,
    error_fn: png_error_ptr,
    warn_fn: png_error_ptr,
    mem_ptr: *mut c_void,
    malloc_fn: png_malloc_ptr,
    free_fn: png_free_ptr,
) -> png_structp {
    create_struct(
        false,
        user_png_ver,
        error_ptr,
        error_fn,
        warn_fn,
        mem_ptr,
        malloc_fn,
        free_fn,
    )
}

// C: png.c:png_create_info_struct
#[no_mangle]
pub unsafe extern "C" fn png_create_info_struct(png_ptr: png_structp) -> png_infop {
    if png_ptr.is_null() {
        return ptr::null_mut();
    }
    alloc_value(png_ptr, new_info_s())
}

// C: png.c:png_info_init_3
#[no_mangle]
pub unsafe extern "C" fn png_info_init_3(ptr_ptr: *mut png_infop, _png_info_struct_size: usize) {
    if ptr_ptr.is_null() || (*ptr_ptr).is_null() {
        return;
    }
    let ip = *ptr_ptr;
    rs_libpng::png::info_init(&mut (*ip).info);
    (*ip).touch();
}

/// Free the user-owned row table of an info if the application asked libpng to (`png_data_freer(...FREE_ROWS)`).
pub unsafe fn free_user_rows(png: png_structp, ip: png_infop, mask: u32) {
    let i = &mut *ip;
    if (mask & PNG_FREE_ROWS & i.info.free_me) != 0 && !i.user_rows.is_null() {
        for r in 0..i.info.height as usize {
            user_free(png, *i.user_rows.add(r) as *mut c_void);
        }
        user_free(png, i.user_rows as *mut c_void);
        i.user_rows = ptr::null_mut();
        i.info.valid &= !PNG_INFO_IDAT;
    }
}

/// Destroy an `InfoS` allocated by `png_create_info_struct`: C's `png_info_destroy` + `png_free`. Returns the core
/// `Info` (so the caller can hand it to the core destroy functions) and frees the memory.
unsafe fn take_info(dummy: png_structp, ip: png_infop) -> Info {
    free_user_rows(dummy, ip, rs_libpng::PNG_FREE_ALL);
    let info = std::mem::take(&mut (*ip).info);
    ptr::drop_in_place(ip);
    user_free(dummy, ip as *mut c_void);
    info
}

// C: png.c:png_destroy_info_struct
#[no_mangle]
pub unsafe extern "C" fn png_destroy_info_struct(
    png_ptr: png_structp,
    info_ptr_ptr: *mut png_infop,
) {
    if png_ptr.is_null() || info_ptr_ptr.is_null() {
        return;
    }
    let ip = *info_ptr_ptr;
    if !ip.is_null() {
        *info_ptr_ptr = ptr::null_mut();
        drop(take_info(png_ptr, ip));
    }
}

/// Move the core `Png` out of the wrapper and release the wrapper memory (`png_destroy_png_struct`).
unsafe fn take_png(p: png_structp, dummy: png_structp) -> Png {
    let png = ptr::read(&(*p).png);
    ptr::drop_in_place(&mut (*p).c);
    user_free(dummy, p as *mut c_void);
    png
}

unsafe fn dummy_for(p: png_structp) -> Box<PngS> {
    make_dummy(
        (*p).c.is_read,
        (*p).png.mem_ptr,
        (*p).png.error_ptr,
        (*p).c.malloc_fn,
        (*p).c.free_fn,
    )
}

// C: pngread.c:png_destroy_read_struct
#[no_mangle]
pub unsafe extern "C" fn png_destroy_read_struct(
    png_ptr_ptr: *mut png_structp,
    info_ptr_ptr: *mut png_infop,
    end_info_ptr_ptr: *mut png_infop,
) {
    if png_ptr_ptr.is_null() {
        return;
    }
    let p = *png_ptr_ptr;
    if p.is_null() {
        return;
    }
    let dummy = Box::into_raw(dummy_for(p));
    let end_ip = if end_info_ptr_ptr.is_null() {
        ptr::null_mut()
    } else {
        *end_info_ptr_ptr
    };
    let ip = if info_ptr_ptr.is_null() {
        ptr::null_mut()
    } else {
        *info_ptr_ptr
    };
    if !end_ip.is_null() {
        *end_info_ptr_ptr = ptr::null_mut();
    }
    if !ip.is_null() {
        *info_ptr_ptr = ptr::null_mut();
    }
    *png_ptr_ptr = ptr::null_mut();
    let end_info = if end_ip.is_null() {
        None
    } else {
        Some(take_info(dummy, end_ip))
    };
    let info = if ip.is_null() {
        None
    } else {
        Some(take_info(dummy, ip))
    };
    let png = take_png(p, dummy);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        Png::destroy_read_struct(Box::new(png), info.map(Box::new), end_info.map(Box::new))
    }));
    drop(Box::from_raw(dummy));
}

// C: pngwrite.c:png_destroy_write_struct
#[no_mangle]
pub unsafe extern "C" fn png_destroy_write_struct(
    png_ptr_ptr: *mut png_structp,
    info_ptr_ptr: *mut png_infop,
) {
    if png_ptr_ptr.is_null() {
        return;
    }
    let p = *png_ptr_ptr;
    if p.is_null() {
        return;
    }
    let dummy = Box::into_raw(dummy_for(p));
    let ip = if info_ptr_ptr.is_null() {
        ptr::null_mut()
    } else {
        *info_ptr_ptr
    };
    if !ip.is_null() {
        *info_ptr_ptr = ptr::null_mut();
    }
    *png_ptr_ptr = ptr::null_mut();
    let mut info = if ip.is_null() {
        None
    } else {
        Some(take_info(dummy, ip))
    };
    let png = take_png(p, dummy);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        Box::new(png).destroy_write_struct(info.as_mut())
    }));
    drop(info);
    drop(Box::from_raw(dummy));
}

// C: pngmem.c:png_set_mem_fn
#[no_mangle]
pub unsafe extern "C" fn png_set_mem_fn(
    png_ptr: png_structp,
    mem_ptr: *mut c_void,
    malloc_fn: png_malloc_ptr,
    free_fn: png_free_ptr,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_mem_fn(mem_ptr as usize);
    (*png_ptr).c.malloc_fn = malloc_fn;
    (*png_ptr).c.free_fn = free_fn;
}

// C: pngmem.c:png_get_mem_ptr
#[no_mangle]
pub unsafe extern "C" fn png_get_mem_ptr(png_ptr: png_structp) -> *mut c_void {
    if png_ptr.is_null() {
        return ptr::null_mut();
    }
    (*png_ptr).png.get_mem_ptr() as *mut c_void
}

#[allow(dead_code)]
fn _unused(_: c_int) {}
