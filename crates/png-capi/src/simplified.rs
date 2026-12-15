//! The simplified API of png.h (`png_image_*`): `png_image_begin_read_from_{file,stdio,memory}`,
//! `png_image_finish_read`, `png_image_free`, `png_image_write_to_{file,stdio,memory}`.  (`png_image_write_get_memory_size`
//! and the `PNG_IMAGE_*` size macros are header-only.)
//!
//! The implementation is [`rs_libpng::simplified`]; this file only adapts the C ABI:
//!
//! * `png_image::opaque` holds the raw pointer of a `Box<Control>` (the Rust counterpart of `png_control`).  Every call
//!   moves the C struct into a Rust [`Image`] (taking ownership of the box), runs the operation and moves the state
//!   (fields, `message`, `warning_or_error`, `opaque`) back, so the C struct always shows what the C library would.
//! * No `setjmp` is involved: errors come back in `png_image::message` / `warning_or_error` like `png_safe_execute`.
//! * A `FILE*` is read with `fread` and written with `fwrite`/`fflush` (never closed: `png_image_begin_read_from_file`
//!   opens and owns its file, the stdio variants do not).
//! * Application buffers are turned into slices of exactly the size the C library would touch for the image's format
//!   and `row_stride` (a negative stride makes the buffer pointer the lowest row address, like C); a NULL pointer is an
//!   "invalid argument" error exactly like C.  A panic inside the core is contained and reported as an image error.
use crate::ffi::{CImage, FILE};
use crate::util::cstr_bytes;
use rs_libpng::consts::{PNG_IMAGE_ERROR, PNG_IMAGE_VERSION};
use rs_libpng::simplified::{self as simp, Control, Image};
use rs_libpng::Color;
use std::io::{Read, Write};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// `png_image` -> Rust [`Image`] (taking ownership of `opaque`).
unsafe fn take_image(ci: &mut CImage) -> Image {
    // SAFETY: `opaque` is either NULL or the pointer stored by `put_image` (a leaked `Box<Control>`), per the png_image
    // contract (initialise to NULL, only the library writes it).
    let opaque = if ci.opaque.is_null() {
        None
    } else {
        Some(Box::from_raw(ci.opaque as *mut Control))
    };
    Image {
        opaque,
        version: ci.version,
        width: ci.width,
        height: ci.height,
        format: ci.format,
        flags: ci.flags,
        colormap_entries: ci.colormap_entries,
        warning_or_error: ci.warning_or_error,
        message: ci.message,
    }
}

/// Rust [`Image`] -> `png_image` (the box goes back behind `opaque`, NULL when the image was freed).
fn put_image(ci: &mut CImage, mut im: Image) {
    ci.opaque = match im.opaque.take() {
        Some(b) => Box::into_raw(b) as *mut c_void,
        None => std::ptr::null_mut(),
    };
    ci.version = im.version;
    ci.width = im.width;
    ci.height = im.height;
    ci.format = im.format;
    ci.flags = im.flags;
    ci.colormap_entries = im.colormap_entries;
    ci.warning_or_error = im.warning_or_error;
    ci.message = im.message;
}

/// Run `f` on the Rust image of `image` and write the state back.  NULL `image` returns 0 (like every C entry point).
unsafe fn with_image(image: *mut CImage, f: impl FnOnce(&mut Image) -> c_int) -> c_int {
    if image.is_null() {
        return 0;
    }
    let ci = &mut *image;
    let mut im = take_image(ci);
    let r = catch_unwind(AssertUnwindSafe(|| f(&mut im)));
    match r {
        Ok(v) => {
            put_image(ci, im);
            v
        }
        Err(_) => {
            // Contain the panic: free whatever the core held and report an image error.
            eprintln!("libpng-rs internal error: panic inside the Rust core");
            im.opaque = None;
            im.set_message(b"png_image: internal error");
            im.warning_or_error |= PNG_IMAGE_ERROR as u32;
            put_image(ci, im);
            0
        }
    }
}

/// `fread` on an application `FILE*` as an `io::Read` (a short read is the end of the data).
struct CFileReader(*mut FILE);

impl Read for CFileReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // SAFETY: the application's open `FILE*` (png_image_begin_read_from_stdio contract); fread writes at most
        // `buf.len()` bytes.
        Ok(unsafe { libc::fread(buf.as_mut_ptr() as *mut c_void, 1, buf.len(), self.0) })
    }
}

/// `fwrite` / `fflush` on an application `FILE*` as an `io::Write`; a short `fwrite` is an error (C: "Write Error").
struct CFileWriter(*mut FILE);

impl Write for CFileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // SAFETY: the application's open `FILE*`; fwrite reads `buf.len()` bytes.
        let n = unsafe { libc::fwrite(buf.as_ptr() as *const c_void, 1, buf.len(), self.0) };
        if n != buf.len() {
            return Err(std::io::Error::other("Write Error"));
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        // SAFETY: the application's open `FILE*`.  (The C library ignores the result of this fflush as well.)
        unsafe { libc::fflush(self.0) };
        Ok(())
    }
}

/// Bytes of the pixel buffer the C library touches: `(height-1)*|stride|*component + width*pixel_size` (stride
/// defaulted from the width when 0, in component units).  Saturates to `isize::MAX`.
fn pixel_buffer_len(width: u32, height: u32, format: u32, row_stride: i32, linear: bool) -> usize {
    if width == 0 || height == 0 {
        return 0;
    }
    let channels = simp::image_pixel_channels(format) as u64;
    let comp: u64 = if linear { 2 } else { 1 };
    let stride: u64 = if row_stride == 0 {
        (width.wrapping_mul(channels as u32)) as u64
    } else {
        (row_stride as i64).unsigned_abs()
    };
    let n = (height as u64 - 1)
        .saturating_mul(stride)
        .saturating_add(width as u64 * channels)
        .saturating_mul(comp);
    n.min(isize::MAX as u64) as usize
}

/// Slice over an application buffer (`None` for NULL).
unsafe fn buf_ref<'a>(p: *const c_void, len: usize) -> Option<&'a [u8]> {
    if p.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts(p as *const u8, len))
    }
}

unsafe fn buf_mut<'a>(p: *mut c_void, len: usize) -> Option<&'a mut [u8]> {
    if p.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts_mut(p as *mut u8, len))
    }
}

/// Size of a colour-map the writer reads: `min(entries, 256)` entries of the sample size of the format.
fn write_colormap_len(im: &Image) -> usize {
    (im.colormap_entries.min(256) as usize) * simp::image_sample_size(im.format) as usize
}

fn path_of(name: &[u8]) -> &std::path::Path {
    use std::os::unix::ffi::OsStrExt;
    std::path::Path::new(std::ffi::OsStr::from_bytes(name))
}

// ---------------------------------------------------------------------------------------------------------------
// Read
// ---------------------------------------------------------------------------------------------------------------

// C: pngread.c:png_image_begin_read_from_file
#[no_mangle]
pub unsafe extern "C" fn png_image_begin_read_from_file(
    image: *mut CImage,
    file_name: *const c_char,
) -> c_int {
    with_image(image, |im| {
        if im.version == PNG_IMAGE_VERSION as u32 && file_name.is_null() {
            return im.error("png_image_begin_read_from_file: invalid argument") as c_int;
        }
        let name = cstr_bytes(file_name);
        im.begin_read_from_file(path_of(name)) as c_int
    })
}

// C: pngread.c:png_image_begin_read_from_stdio
#[no_mangle]
pub unsafe extern "C" fn png_image_begin_read_from_stdio(
    image: *mut CImage,
    file: *mut FILE,
) -> c_int {
    with_image(image, |im| {
        if im.version == PNG_IMAGE_VERSION as u32 && file.is_null() {
            return im.error("png_image_begin_read_from_stdio: invalid argument") as c_int;
        }
        im.begin_read_from_reader(CFileReader(file)) as c_int
    })
}

// C: pngread.c:png_image_begin_read_from_memory
#[no_mangle]
pub unsafe extern "C" fn png_image_begin_read_from_memory(
    image: *mut CImage,
    memory: *const c_void,
    size: usize,
) -> c_int {
    with_image(image, |im| {
        let data: &[u8] = if memory.is_null() || size == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(memory as *const u8, size)
        };
        im.begin_read_from_memory(data) as c_int
    })
}

// C: pngread.c:png_image_finish_read
#[no_mangle]
pub unsafe extern "C" fn png_image_finish_read(
    image: *mut CImage,
    background: *const Color,
    buffer: *mut c_void,
    row_stride: i32,
    colormap: *mut c_void,
) -> c_int {
    with_image(image, |im| {
        let bg = if background.is_null() {
            None
        } else {
            Some(*background)
        };
        let linear = im.format & simp::FORMAT_FLAG_LINEAR != 0
            && im.format & simp::FORMAT_FLAG_COLORMAP == 0;
        let blen = pixel_buffer_len(im.width, im.height, im.format, row_stride, linear);
        if buffer.is_null() && blen == 0 && im.version == PNG_IMAGE_VERSION as u32 {
            // A zero-sized image: an empty slice cannot be told from NULL, which C rejects.
            return im.error("png_image_finish_read: invalid argument") as c_int;
        }
        let cm_len = simp::image_colormap_size(im) as usize;
        let buf: &mut [u8] = match buf_mut(buffer, blen) {
            Some(b) => b,
            None => &mut [],
        };
        let cm = buf_mut(colormap, cm_len);
        im.finish_read_with_background(bg, buf, row_stride, cm) as c_int
    })
}

// C: png.c:png_image_free
#[no_mangle]
pub unsafe extern "C" fn png_image_free(image: *mut CImage) {
    with_image(image, |im| {
        im.free();
        0
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Write
// ---------------------------------------------------------------------------------------------------------------

/// Pixel buffer and colour-map slices for a write call.
unsafe fn write_inputs<'a>(
    im: &Image,
    buffer: *const c_void,
    row_stride: i32,
    colormap: *const c_void,
) -> (Option<&'a [u8]>, Option<&'a [u8]>) {
    let linear =
        im.format & simp::FORMAT_FLAG_LINEAR != 0 && im.format & simp::FORMAT_FLAG_COLORMAP == 0;
    let blen = pixel_buffer_len(im.width, im.height, im.format, row_stride, linear);
    (
        buf_ref(buffer, blen),
        buf_ref(colormap, write_colormap_len(im)),
    )
}

// C: pngwrite.c:png_image_write_to_file
#[no_mangle]
pub unsafe extern "C" fn png_image_write_to_file(
    image: *mut CImage,
    file: *const c_char,
    convert_to_8bit: c_int,
    buffer: *const c_void,
    row_stride: i32,
    colormap: *const c_void,
) -> c_int {
    with_image(image, |im| {
        let (buf, cm) = write_inputs(im, buffer, row_stride, colormap);
        let name = if file.is_null() {
            None
        } else {
            Some(path_of(cstr_bytes(file)))
        };
        im.write_to_file_c(name, convert_to_8bit, buf, row_stride, cm)
    })
}

// C: pngwrite.c:png_image_write_to_stdio
#[no_mangle]
pub unsafe extern "C" fn png_image_write_to_stdio(
    image: *mut CImage,
    file: *mut FILE,
    convert_to_8bit: c_int,
    buffer: *const c_void,
    row_stride: i32,
    colormap: *const c_void,
) -> c_int {
    with_image(image, |im| {
        let (buf, cm) = write_inputs(im, buffer, row_stride, colormap);
        let mut w = CFileWriter(file);
        let dst: Option<&mut dyn Write> = if file.is_null() { None } else { Some(&mut w) };
        im.write_to_stdio_c(dst, convert_to_8bit, buf, row_stride, cm)
    })
}

// C: pngwrite.c:png_image_write_to_memory
#[no_mangle]
pub unsafe extern "C" fn png_image_write_to_memory(
    image: *mut CImage,
    memory: *mut c_void,
    memory_bytes: *mut usize,
    convert_to_8bit: c_int,
    buffer: *const c_void,
    row_stride: i32,
    colormap: *const c_void,
) -> c_int {
    with_image(image, |im| {
        let (buf, cm) = write_inputs(im, buffer, row_stride, colormap);
        // The size of `memory` is `*memory_bytes` on entry (only read when `memory` is not NULL, like C).
        let mem: Option<&mut [u8]> = if memory.is_null() || memory_bytes.is_null() {
            None
        } else {
            buf_mut(memory, (*memory_bytes).min(isize::MAX as usize))
        };
        let mb: Option<&mut usize> = if memory_bytes.is_null() {
            None
        } else {
            Some(&mut *memory_bytes)
        };
        im.write_to_memory_c(mem, mb, convert_to_8bit, buf, row_stride, cm)
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Orphan exports found by `cargo xtask capi-symbols` that no other capi module owned: the deprecated
// write-filter-heuristics setters, which are empty functions in libpng 1.6 (pngwrite.c).  (Move next to the other
// png_set_filter* setters if the owner of write.rs prefers; the symbols must exist exactly once.)
// ---------------------------------------------------------------------------------------------------------------

// C: pngwrite.c:png_set_filter_heuristics
#[no_mangle]
pub extern "C" fn png_set_filter_heuristics(
    _png_ptr: *mut c_void,
    _heuristic_method: c_int,
    _num_weights: c_int,
    _filter_weights: *const f64,
    _filter_costs: *const f64,
) {
}

// C: pngwrite.c:png_set_filter_heuristics_fixed
#[no_mangle]
pub extern "C" fn png_set_filter_heuristics_fixed(
    _png_ptr: *mut c_void,
    _heuristic_method: c_int,
    _num_weights: c_int,
    _filter_weights: *const i32,
    _filter_costs: *const i32,
) {
}
