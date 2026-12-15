//! The C handles: `png_struct` ([`PngS`]) and `png_info` ([`InfoS`]) wrappers, their creation and destruction through
//! the user's memory callbacks, and the lazily built C-layout views of the info.
use crate::ffi::*;
use rs_libpng::{Info, Png};
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;

/// Capi-side state of a `png_struct` (everything the Rust core does not model).
pub struct CState {
    /// `png_ptr->longjmp_fn`
    pub jmp_fn: png_longjmp_ptr,
    /// `png_ptr->jmp_buf_ptr` storage (16-byte aligned, `jmp_size` bytes); empty = no jmp_buf installed.
    pub jmp_buf: Vec<u128>,
    /// `png_ptr->jmp_buf_size`
    pub jmp_size: usize,
    /// `png_ptr->malloc_fn` / `free_fn` (`png_set_mem_fn`)
    pub malloc_fn: png_malloc_ptr,
    pub free_fn: png_free_ptr,
    /// `png_ptr->time_buffer` of `png_convert_to_rfc1123`
    pub time_buf: [u8; 32],
    /// `true` for a read struct.
    pub is_read: bool,
    /// The structure was created by `png_create_*_struct` (as opposed to the dummy used for malloc/free).
    pub dummy: bool,
}

/// `png_struct`: the first field is the Rust core struct, so a `*mut Png` obtained from a callback is also a valid
/// `png_structp` (the core always lives inside one of these).
#[repr(C)]
pub struct PngS {
    pub png: Png,
    pub c: CState,
}

/// C-layout data derived from an [`Info`] for the getters that return pointers into the info.
#[derive(Default)]
pub struct View {
    pub text: Vec<CText>,
    pub text_strings: Vec<Vec<u8>>,
    pub splt: Vec<CSplt>,
    pub splt_names: Vec<Vec<u8>>,
    pub unknown: Vec<CUnknownView>,
    pub pcal_purpose: Vec<u8>,
    pub pcal_units: Vec<u8>,
    pub pcal_params: Vec<*mut c_char>,
    pub pcal_param_strings: Vec<Vec<u8>>,
    pub iccp_name: Vec<u8>,
    pub scal_w: Vec<u8>,
    pub scal_h: Vec<u8>,
    pub rows: Vec<*mut u8>,
}

/// One `png_unknown_chunk` as handed out by `png_get_unknown_chunks`.
pub type CUnknownView = CUnknownChunk;

/// `png_info`: the first field is the Rust core struct.
#[repr(C)]
pub struct InfoS {
    pub info: Info,
    /// Bumped on every modification made through the C API.
    pub gen: u64,
    /// Generation `view` was built for.
    pub view_gen: u64,
    pub view: Option<Box<View>>,
    /// Row pointer table installed with `png_set_rows` (user memory), height entries.
    pub user_rows: *mut *mut u8,
    /// `png_info` was allocated with the user's malloc (`png_create_info_struct`).
    pub magic: u32,
}

pub const INFO_MAGIC: u32 = 0x504e_4749;

impl InfoS {
    pub fn touch(&mut self) {
        self.gen = self.gen.wrapping_add(1);
    }
}

// -------------------------------------------------------------------------------------------------------------
// Memory
// -------------------------------------------------------------------------------------------------------------

/// A throw-away `png_struct` standing in for C's `create_struct` / `dummy_struct`: carries the memory callbacks and
/// `mem_ptr` so user malloc/free callbacks can call `png_get_mem_ptr()` on the pointer they receive.
pub fn make_dummy(
    is_read: bool,
    mem_ptr: usize,
    error_ptr: usize,
    malloc_fn: png_malloc_ptr,
    free_fn: png_free_ptr,
) -> Box<PngS> {
    let mut png = Png::new_raw(is_read);
    png.mem_ptr = mem_ptr;
    png.error_ptr = error_ptr;
    Box::new(PngS {
        png,
        c: new_cstate(is_read, malloc_fn, free_fn, true),
    })
}

pub fn new_cstate(
    is_read: bool,
    malloc_fn: png_malloc_ptr,
    free_fn: png_free_ptr,
    dummy: bool,
) -> CState {
    CState {
        jmp_fn: None,
        jmp_buf: Vec::new(),
        jmp_size: 0,
        malloc_fn,
        free_fn,
        time_buf: [0; 32],
        is_read,
        dummy,
    }
}

/// `png_malloc_base(png_ptr, size)`: the user's malloc callback (called with `png`) or `malloc`. NULL on failure or
/// when the callback longjmps (the jump value is returned in `jump`).
pub unsafe fn user_malloc(png: png_structp, size: usize, jump: &mut c_int) -> *mut c_void {
    *jump = 0;
    if size == 0 {
        return ptr::null_mut();
    }
    let f = if png.is_null() {
        None
    } else {
        (*png).c.malloc_fn
    };
    match f {
        Some(f) => {
            let mut ret: *mut c_void = ptr::null_mut();
            let jumped = crate::shim::png_rs_call_malloc(png, f, size, &mut ret, jump);
            if jumped != 0 {
                return ptr::null_mut();
            }
            ret
        }
        None => libc::malloc(size),
    }
}

/// `png_free(png_ptr, p)`
pub unsafe fn user_free(png: png_structp, p: *mut c_void) -> c_int {
    if p.is_null() {
        return 0;
    }
    let f = if png.is_null() {
        None
    } else {
        (*png).c.free_fn
    };
    match f {
        Some(f) => {
            let mut jv: c_int = 0;
            crate::shim::png_rs_call_free(png, f, p, &mut jv);
            jv
        }
        None => {
            libc::free(p);
            0
        }
    }
}

/// Allocate a zero-initialised `T` through the user's malloc (as `png_malloc_warn(png_ptr, sizeof)` does) and move
/// `value` into it. Returns NULL on failure (the value is dropped).
pub unsafe fn alloc_value<T>(png: png_structp, value: T) -> *mut T {
    let mut jv = 0;
    let raw = user_malloc(png, std::mem::size_of::<T>(), &mut jv) as *mut T;
    if raw.is_null() {
        return ptr::null_mut();
    }
    ptr::write(raw, value);
    raw
}

pub fn new_info_s() -> InfoS {
    InfoS {
        info: Info::new(),
        gen: 0,
        view_gen: u64::MAX,
        view: None,
        user_rows: ptr::null_mut(),
        magic: INFO_MAGIC,
    }
}
