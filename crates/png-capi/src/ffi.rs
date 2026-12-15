//! C type aliases and `#[repr(C)]` mirrors of the png.h structs that the core keeps in Rust form.
use crate::handles::{InfoS, PngS};
use std::os::raw::{c_char, c_int, c_void};

pub type png_structp = *mut PngS;
pub type png_infop = *mut InfoS;
pub type png_voidp = *mut c_void;
pub type png_bytep = *mut u8;
pub type png_alloc_size_t = usize;

pub type png_error_ptr = Option<unsafe extern "C" fn(png_structp, *const c_char)>;
pub type png_rw_ptr = Option<unsafe extern "C" fn(png_structp, *mut u8, usize)>;
pub type png_flush_ptr = Option<unsafe extern "C" fn(png_structp)>;
pub type png_status_ptr = Option<unsafe extern "C" fn(png_structp, u32, c_int)>;
pub type png_user_transform_ptr = Option<unsafe extern "C" fn(png_structp, *mut CRowInfo, *mut u8)>;
pub type png_user_chunk_ptr =
    Option<unsafe extern "C" fn(png_structp, *mut CUnknownChunk) -> c_int>;
pub type png_progressive_info_ptr = Option<unsafe extern "C" fn(png_structp, png_infop)>;
pub type png_progressive_row_ptr = Option<unsafe extern "C" fn(png_structp, *mut u8, u32, c_int)>;
pub type png_malloc_ptr = Option<unsafe extern "C" fn(png_structp, usize) -> *mut c_void>;
pub type png_free_ptr = Option<unsafe extern "C" fn(png_structp, *mut c_void)>;
pub type png_longjmp_ptr = Option<unsafe extern "C" fn(*mut c_void, c_int)>;

/// `png_row_info`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CRowInfo {
    pub width: u32,
    pub rowbytes: usize,
    pub color_type: u8,
    pub bit_depth: u8,
    pub channels: u8,
    pub pixel_depth: u8,
}

/// `png_unknown_chunk`
#[repr(C)]
pub struct CUnknownChunk {
    pub name: [u8; 5],
    pub data: *mut u8,
    pub size: usize,
    pub location: u8,
}

/// `png_text`
#[repr(C)]
pub struct CText {
    pub compression: c_int,
    pub key: *mut c_char,
    pub text: *mut c_char,
    pub text_length: usize,
    pub itxt_length: usize,
    pub lang: *mut c_char,
    pub lang_key: *mut c_char,
}

/// `png_sPLT_t`
#[repr(C)]
pub struct CSplt {
    pub name: *mut c_char,
    pub depth: u8,
    pub entries: *mut rs_libpng::SPltEntry,
    pub nentries: i32,
}

/// `png_image`
#[repr(C)]
pub struct CImage {
    pub opaque: *mut c_void,
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub flags: u32,
    pub colormap_entries: u32,
    pub warning_or_error: u32,
    pub message: [u8; 64],
}

pub type FILE = libc::FILE;
