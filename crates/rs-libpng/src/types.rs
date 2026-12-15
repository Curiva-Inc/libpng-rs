//! Shared types of the port: `png_struct` ([`Png`]), `png_info` ([`Info`]), the small structs of png.h, the error
//! type and the callback types. Owned by the lead; workers add state only in their own `*State` sub-struct.
// C: pngstruct.h, pnginfo.h, png.h (struct definitions)

use crate::consts::*;
use rs_zlib::{Deflater, Inflater};
use std::fmt;

// ---------------------------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------------------------

/// What `png_error()` does in C (call `error_fn`, then `longjmp`) becomes: the error handler has already run when this
/// value is created (see [`Png::error`]); the value is propagated with `?` up to the API boundary.
///
/// `longjmp_val` is the value the C library would pass to `longjmp` (always 1 for libpng's own errors; the C-ABI crate
/// reports the value a user callback gave to `png_longjmp()`). `message` is the exact text `png_error` formatted
/// (without the `libpng error: ` prefix).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngError {
    pub message: Vec<u8>,
    pub longjmp_val: i32,
}

impl PngError {
    pub fn new(message: impl AsRef<[u8]>) -> PngError {
        PngError {
            message: message.as_ref().to_vec(),
            longjmp_val: 1,
        }
    }
}

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(&self.message))
    }
}
impl std::error::Error for PngError {}

pub type Result<T> = std::result::Result<T, PngError>;

// ---------------------------------------------------------------------------------------------------------------
// png.h value structs. `#[repr(C)]` where the C layout is part of the C ABI (the capi hands out pointers to them).
// ---------------------------------------------------------------------------------------------------------------

/// `png_color`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

/// `png_color_16`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color16 {
    pub index: u8,
    pub red: u16,
    pub green: u16,
    pub blue: u16,
    pub gray: u16,
}

/// `png_color_8`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color8 {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub gray: u8,
    pub alpha: u8,
}

/// `png_xy`: chromaticities in 1/100000 units.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Xy {
    pub redx: i32,
    pub redy: i32,
    pub greenx: i32,
    pub greeny: i32,
    pub bluex: i32,
    pub bluey: i32,
    pub whitex: i32,
    pub whitey: i32,
}

/// `png_XYZ`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Xyz {
    pub red_x: i32,
    pub red_y: i32,
    pub red_z: i32,
    pub green_x: i32,
    pub green_y: i32,
    pub green_z: i32,
    pub blue_x: i32,
    pub blue_y: i32,
    pub blue_z: i32,
}

/// `png_time`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Time {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// `png_text`. Strings are stored without the NUL terminator; `None` stands for a NULL pointer.
/// (`text_length`/`itxt_length` are kept as fields exactly like the C struct.)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub compression: i32,
    pub key: Vec<u8>,
    pub text: Option<Vec<u8>>,
    pub text_length: usize,
    pub itxt_length: usize,
    pub lang: Option<Vec<u8>>,
    pub lang_key: Option<Vec<u8>>,
}

/// `png_sPLT_entry`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SPltEntry {
    pub red: u16,
    pub green: u16,
    pub blue: u16,
    pub alpha: u16,
    pub frequency: u16,
}

/// `png_sPLT_t` (`nentries` is `entries.len()`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SPlt {
    pub name: Vec<u8>,
    pub depth: u8,
    pub entries: Vec<SPltEntry>,
}

/// `png_unknown_chunk` (`size` is `data.len()`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnknownChunk {
    pub name: [u8; 5],
    pub data: Vec<u8>,
    pub location: u8,
}

/// `png_row_info`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowInfo {
    pub width: u32,
    pub rowbytes: usize,
    pub color_type: u8,
    pub bit_depth: u8,
    pub channels: u8,
    pub pixel_depth: u8,
}

/// `png_info`. Owned data replaces the C pointers; `valid`, `free_me` etc. keep their C meaning.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub valid: u32,
    pub rowbytes: usize,
    pub palette: Vec<Color>,
    pub num_palette: u16,
    pub num_trans: u16,
    pub bit_depth: u8,
    pub color_type: u8,
    pub compression_type: u8,
    pub filter_type: u8,
    pub interlace_type: u8,
    pub channels: u8,
    pub pixel_depth: u8,
    pub spare_byte: u8,
    pub signature: [u8; 8],
    pub cicp_colour_primaries: u8,
    pub cicp_transfer_function: u8,
    pub cicp_matrix_coefficients: u8,
    pub cicp_video_full_range_flag: u8,
    pub iccp_name: Vec<u8>,
    pub iccp_profile: Vec<u8>,
    pub iccp_proflen: u32,
    pub max_cll: u32,
    pub max_fall: u32,
    pub mastering_red_x: u16,
    pub mastering_red_y: u16,
    pub mastering_green_x: u16,
    pub mastering_green_y: u16,
    pub mastering_blue_x: u16,
    pub mastering_blue_y: u16,
    pub mastering_white_x: u16,
    pub mastering_white_y: u16,
    pub mastering_max_dl: u32,
    pub mastering_min_dl: u32,
    /// `text` (`num_text` is `text.len()`).
    pub text: Vec<Text>,
    pub mod_time: Time,
    pub sig_bit: Color8,
    pub trans_alpha: Vec<u8>,
    pub trans_color: Color16,
    pub background: Color16,
    pub x_offset: i32,
    pub y_offset: i32,
    pub offset_unit_type: u8,
    pub x_pixels_per_unit: u32,
    pub y_pixels_per_unit: u32,
    pub phys_unit_type: u8,
    pub num_exif: u32,
    pub exif: Vec<u8>,
    pub hist: Vec<u16>,
    pub pcal_purpose: Vec<u8>,
    pub pcal_x0: i32,
    pub pcal_x1: i32,
    pub pcal_units: Vec<u8>,
    pub pcal_params: Vec<Vec<u8>>,
    pub pcal_type: u8,
    pub pcal_nparams: u8,
    pub free_me: u32,
    pub unknown_chunks: Vec<UnknownChunk>,
    pub splt_palettes: Vec<SPlt>,
    pub scal_unit: u8,
    pub scal_s_width: Vec<u8>,
    pub scal_s_height: Vec<u8>,
    /// `row_pointers` for pure-Rust callers (`png_set_rows`/`png_get_rows`): one owned buffer per row, `None` = NULL.
    /// The C-ABI crate keeps the user's real pointers on its own side.
    pub row_pointers: Option<Vec<Vec<u8>>>,
    pub chrm: Xy,
    pub gamma: i32,
    pub rendering_intent: i32,
}

impl Info {
    /// `png_create_info_struct()`: all zero.
    pub fn new() -> Info {
        Info::default()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Callbacks. Every callback receives the `Png` it belongs to (the C passes `png_ptr`) so the C-ABI adapter can hand
// the pointer to C code. A callback that fails (the C callback called `png_error()`/`png_longjmp()`) returns `Err`.
// The slot holding the callback is emptied while it runs (`Option::take`), so a callback cannot call itself.
// ---------------------------------------------------------------------------------------------------------------

/// `png_error_ptr` for errors: gets the final message; returns `Some(v)` when the handler "longjmped" (the C-ABI
/// adapter reports a user `png_longjmp(v)`), `None` when it returned (the default handler then runs).
pub type ErrorFn = Box<dyn FnMut(&mut Png, &[u8]) -> Option<i32>>;
/// `png_error_ptr` for warnings. `Some(v)`: the user handler longjmped; recorded in [`Png::pending_jump`].
pub type WarnFn = Box<dyn FnMut(&mut Png, &[u8]) -> Option<i32>>;
/// `png_rw_ptr` for reading: fill `buf` completely or fail.
pub type ReadFn = Box<dyn FnMut(&mut Png, &mut [u8]) -> Result<()>>;
/// `png_rw_ptr` for writing.
pub type WriteFn = Box<dyn FnMut(&mut Png, &[u8]) -> Result<()>>;
/// `png_flush_ptr`
pub type FlushFn = Box<dyn FnMut(&mut Png) -> Result<()>>;
/// `png_read_status_ptr` / `png_write_status_ptr`: (row number, pass)
pub type StatusFn = Box<dyn FnMut(&mut Png, u32, i32) -> Result<()>>;
/// `png_user_transform_ptr`
pub type UserTransformFn = Box<dyn FnMut(&mut Png, &mut RowInfo, &mut [u8]) -> Result<()>>;
/// `png_user_chunk_ptr`: returns <0 error, 0 not handled, >0 handled.
pub type UserChunkFn = Box<dyn FnMut(&mut Png, &mut UnknownChunk) -> Result<i32>>;
/// `png_progressive_info_ptr` / `png_progressive_end_ptr`
pub type ProgInfoFn = Box<dyn FnMut(&mut Png, &mut Info) -> Result<()>>;
/// `png_progressive_row_ptr`: (new row or `None` for NULL, row number, pass)
pub type ProgRowFn = Box<dyn FnMut(&mut Png, Option<&mut [u8]>, u32, i32) -> Result<()>>;

// ---------------------------------------------------------------------------------------------------------------
// z_stream
// ---------------------------------------------------------------------------------------------------------------

/// The `z_stream` embedded in `png_struct`. rs-zlib's API takes slices, so `next_in/avail_in` become
/// `input[in_pos..]`; output buffers are passed per call. Methods live in `zstream.rs` (read) and `wutil.rs` (write).
#[derive(Default)]
pub struct ZStream {
    pub inf: Option<Inflater>,
    pub def: Option<Deflater>,
    /// `zstream.msg`
    pub msg: Option<String>,
    pub input: Vec<u8>,
    pub in_pos: usize,
    /// `png_ptr->zstream_start`
    pub start: bool,
    /// `zstream.total_in` / `total_out` bookkeeping that the C reads (`png_ptr->zstream.total_out` ...).
    pub total_in: u64,
    pub total_out: u64,
}

// ---------------------------------------------------------------------------------------------------------------
// png_struct
// ---------------------------------------------------------------------------------------------------------------

/// Offset of `row_buf[0]` (the filter byte) inside `big_row_buf` / `big_prev_row` (C: `big_row_buf + 31`, no
/// `PNG_ALIGNED_MEMORY`), kept so the row layout (and therefore filter code) mirrors the C.
pub const ROW_OFF: usize = 31;

/// `png_struct`. One struct for read and write like the C (`mode & PNG_IS_READ_STRUCT`).
/// Fields follow pngstruct.h order. Worker sub-states (`rd`, `pr`, `rt`, `wr`, `tr`, `simd`) are defined in the
/// worker's own module and may be extended freely by that worker.
pub struct Png {
    // --- error / io -------------------------------------------------------------------------------------------
    pub error_fn: Option<ErrorFn>,
    pub warning_fn: Option<WarnFn>,
    /// `error_ptr` (opaque user token; the C-ABI crate stores the `void*` here).
    pub error_ptr: usize,
    pub write_data_fn: Option<WriteFn>,
    pub read_data_fn: Option<ReadFn>,
    /// `io_ptr` (opaque user token).
    pub io_ptr: usize,
    pub read_user_transform_fn: Option<UserTransformFn>,
    pub write_user_transform_fn: Option<UserTransformFn>,
    pub user_transform_ptr: usize,
    pub user_transform_depth: u8,
    pub user_transform_channels: u8,
    /// A longjmp requested by a user *warning* callback, to be raised at the API boundary (DEVIATION).
    pub pending_jump: Option<i32>,

    pub mode: u32,
    pub flags: u32,
    pub transformations: u32,
    pub zowner: u32,
    pub zstream: ZStream,

    // --- write compression settings (pngstruct.h WRITE_SUPPORTED) -------------------------------------------------
    pub zlib_level: i32,
    pub zlib_method: i32,
    pub zlib_window_bits: i32,
    pub zlib_mem_level: i32,
    pub zlib_strategy: i32,
    pub zlib_text_level: i32,
    pub zlib_text_method: i32,
    pub zlib_text_window_bits: i32,
    pub zlib_text_mem_level: i32,
    pub zlib_text_strategy: i32,
    pub zlib_set_level: i32,
    pub zlib_set_method: i32,
    pub zlib_set_window_bits: i32,
    pub zlib_set_mem_level: i32,
    pub zlib_set_strategy: i32,
    /// `zbuffer_size` (bytes of each compression buffer)
    pub zbuffer_size: usize,

    pub chunks: u32,
    pub width: u32,
    pub height: u32,
    pub num_rows: u32,
    pub usr_width: u32,
    pub rowbytes: usize,
    pub iwidth: u32,
    pub row_number: u32,
    pub chunk_name: u32,
    /// `big_row_buf` / `big_prev_row`; `row_buf` is `big_row_buf[ROW_OFF..]`, `prev_row` is `big_prev_row[ROW_OFF..]`.
    pub big_row_buf: Vec<u8>,
    pub big_prev_row: Vec<u8>,
    /// `try_row` / `tst_row` (write filter selection buffers; C pointers into a shared allocation).
    pub try_row: Vec<u8>,
    pub tst_row: Vec<u8>,
    pub info_rowbytes: usize,
    pub idat_size: u32,
    pub crc: u32,
    pub palette: Vec<Color>,
    pub num_palette: u16,
    pub num_palette_max: i32,
    pub num_trans: u16,
    pub compression: u8,
    pub filter: u8,
    pub interlaced: u8,
    pub pass: u8,
    pub do_filter: u8,
    pub color_type: u8,
    pub bit_depth: u8,
    pub usr_bit_depth: u8,
    pub pixel_depth: u8,
    pub channels: u8,
    pub usr_channels: u8,
    pub sig_bytes: u8,
    pub maximum_pixel_depth: u8,
    pub transformed_pixel_depth: u8,
    pub zstream_start: u8,
    pub filler: u16,
    pub background_gamma_type: u8,
    pub background_gamma: i32,
    pub background: Color16,
    pub background_1: Color16,
    pub output_flush_fn: Option<FlushFn>,
    pub flush_dist: u32,
    pub flush_rows: u32,
    pub chromaticities: Xy,
    pub gamma_shift: i32,
    pub screen_gamma: i32,
    pub file_gamma: i32,
    pub chunk_gamma: i32,
    pub default_gamma: i32,
    pub gamma_table: Option<Vec<u8>>,
    pub gamma_16_table: Option<Vec<Vec<u16>>>,
    pub gamma_from_1: Option<Vec<u8>>,
    pub gamma_to_1: Option<Vec<u8>>,
    pub gamma_16_from_1: Option<Vec<Vec<u16>>>,
    pub gamma_16_to_1: Option<Vec<Vec<u16>>>,
    pub sig_bit: Color8,
    pub shift: Color8,
    pub trans_alpha: Vec<u8>,
    pub trans_color: Color16,
    pub read_row_fn: Option<StatusFn>,
    pub write_row_fn: Option<StatusFn>,
    pub info_fn: Option<ProgInfoFn>,
    pub row_fn: Option<ProgRowFn>,
    pub end_fn: Option<ProgInfoFn>,
    pub palette_lookup: Vec<u8>,
    pub quantize_index: Vec<u8>,
    pub options: u32,
    pub free_me: u32,
    pub user_chunk_ptr: usize,
    pub read_user_chunk_fn: Option<UserChunkFn>,
    /// `unknown_default`, `num_chunk_list`/`chunk_list` (5 bytes per entry: name + keep value).
    pub unknown_default: i32,
    pub chunk_list: Vec<[u8; 5]>,
    pub rgb_to_gray_status: u8,
    pub rgb_to_gray_coefficients_set: u8,
    pub rgb_to_gray_red_coeff: u16,
    pub rgb_to_gray_green_coeff: u16,
    pub riffled_palette: Vec<u8>,
    pub mng_features_permitted: u32,
    pub filter_type: u8,
    /// `mem_ptr` (opaque user token for the memory callbacks, kept by the C-ABI crate).
    pub mem_ptr: usize,
    pub index_to_palette: Vec<u8>,
    pub palette_to_index: Vec<u8>,
    pub compression_type: u8,
    pub user_width_max: u32,
    pub user_height_max: u32,
    pub user_chunk_cache_max: u32,
    pub user_chunk_malloc_max: usize,
    pub unknown_chunk: UnknownChunk,
    pub old_big_row_buf_size: usize,
    pub read_buffer: Option<Vec<u8>>,
    pub read_buffer_size: usize,
    pub idat_read_size: usize,
    pub io_state: u32,
    /// Largest single allocation the "allocator" accepts (`png_malloc` failing above it); `usize::MAX` = no limit.
    pub alloc_limit: usize,
    /// Sum of all live "png allocations" is not tracked; `png_malloc_max` style limits use this per-call limit only.
    // --- worker sub-states (defined in the owning module) -----------------------------------------------------------
    pub rd: crate::rutil::ReadState,
    pub rr: crate::rrow::RrowState,
    pub pr: crate::pread::ProgState,
    pub rt: crate::rtran::RtranState,
    pub wr: crate::wutil::WriteState,
    pub tr: crate::trans::TransState,
    pub simd: crate::simd::SimdState,
}

impl Png {
    /// The state `png_create_png_struct()` leaves (png.c): zero everywhere except the documented defaults; `mode`
    /// carries `PNG_IS_READ_STRUCT` for a read struct. Callers: `Png::create_read_struct`, `create_write_struct`.
    // C: png.c:png_create_png_struct
    pub fn new_raw(is_read: bool) -> Png {
        Png {
            error_fn: None,
            warning_fn: None,
            error_ptr: 0,
            write_data_fn: None,
            read_data_fn: None,
            io_ptr: 0,
            read_user_transform_fn: None,
            write_user_transform_fn: None,
            user_transform_ptr: 0,
            user_transform_depth: 0,
            user_transform_channels: 0,
            pending_jump: None,
            mode: if is_read { PNG_IS_READ_STRUCT } else { 0 },
            flags: 0,
            transformations: 0,
            zowner: 0,
            zstream: ZStream::default(),
            zlib_level: 0,
            zlib_method: 0,
            zlib_window_bits: 0,
            zlib_mem_level: 0,
            zlib_strategy: 0,
            zlib_text_level: 0,
            zlib_text_method: 0,
            zlib_text_window_bits: 0,
            zlib_text_mem_level: 0,
            zlib_text_strategy: 0,
            zlib_set_level: 0,
            zlib_set_method: 0,
            zlib_set_window_bits: 0,
            zlib_set_mem_level: 0,
            zlib_set_strategy: 0,
            zbuffer_size: 0,
            chunks: 0,
            width: 0,
            height: 0,
            num_rows: 0,
            usr_width: 0,
            rowbytes: 0,
            iwidth: 0,
            row_number: 0,
            chunk_name: 0,
            big_row_buf: Vec::new(),
            big_prev_row: Vec::new(),
            try_row: Vec::new(),
            tst_row: Vec::new(),
            info_rowbytes: 0,
            idat_size: 0,
            crc: 0,
            palette: Vec::new(),
            num_palette: 0,
            num_palette_max: 0,
            num_trans: 0,
            compression: 0,
            filter: 0,
            interlaced: 0,
            pass: 0,
            do_filter: 0,
            color_type: 0,
            bit_depth: 0,
            usr_bit_depth: 0,
            pixel_depth: 0,
            channels: 0,
            usr_channels: 0,
            sig_bytes: 0,
            maximum_pixel_depth: 0,
            transformed_pixel_depth: 0,
            zstream_start: 0,
            filler: 0,
            background_gamma_type: 0,
            background_gamma: 0,
            background: Color16::default(),
            background_1: Color16::default(),
            output_flush_fn: None,
            flush_dist: 0,
            flush_rows: 0,
            chromaticities: Xy::default(),
            gamma_shift: 0,
            screen_gamma: 0,
            file_gamma: 0,
            chunk_gamma: 0,
            default_gamma: 0,
            gamma_table: None,
            gamma_16_table: None,
            gamma_from_1: None,
            gamma_to_1: None,
            gamma_16_from_1: None,
            gamma_16_to_1: None,
            sig_bit: Color8::default(),
            shift: Color8::default(),
            trans_alpha: Vec::new(),
            trans_color: Color16::default(),
            read_row_fn: None,
            write_row_fn: None,
            info_fn: None,
            row_fn: None,
            end_fn: None,
            palette_lookup: Vec::new(),
            quantize_index: Vec::new(),
            options: 0,
            free_me: 0,
            user_chunk_ptr: 0,
            read_user_chunk_fn: None,
            unknown_default: PNG_HANDLE_CHUNK_AS_DEFAULT,
            chunk_list: Vec::new(),
            rgb_to_gray_status: 0,
            rgb_to_gray_coefficients_set: 0,
            rgb_to_gray_red_coeff: 0,
            rgb_to_gray_green_coeff: 0,
            riffled_palette: Vec::new(),
            mng_features_permitted: 0,
            filter_type: 0,
            mem_ptr: 0,
            index_to_palette: Vec::new(),
            palette_to_index: Vec::new(),
            compression_type: 0,
            user_width_max: PNG_USER_WIDTH_MAX,
            user_height_max: PNG_USER_HEIGHT_MAX,
            user_chunk_cache_max: PNG_USER_CHUNK_CACHE_MAX,
            user_chunk_malloc_max: PNG_USER_CHUNK_MALLOC_MAX,
            unknown_chunk: UnknownChunk::default(),
            old_big_row_buf_size: 0,
            read_buffer: None,
            read_buffer_size: 0,
            idat_read_size: PNG_IDAT_READ_SIZE,
            io_state: 0,
            alloc_limit: usize::MAX,
            rd: Default::default(),
            rr: Default::default(),
            pr: Default::default(),
            rt: Default::default(),
            wr: Default::default(),
            tr: Default::default(),
            simd: Default::default(),
        }
    }

    /// `PNG_IS_READ_STRUCT` test.
    pub fn is_read(&self) -> bool {
        self.mode & PNG_IS_READ_STRUCT != 0
    }

    /// `png_file_has_chunk` / `png_file_add_chunk`
    pub fn file_has_chunk(&self, index: u32) -> bool {
        self.chunks & png_chunk_flag_from_index(index) != 0
    }
    pub fn file_add_chunk(&mut self, index: u32) {
        self.chunks |= png_chunk_flag_from_index(index);
    }
}
