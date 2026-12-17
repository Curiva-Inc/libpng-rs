//! The simplified API (`png_image_*`): the `png_image` struct ([`Image`]) and the shared helpers (format macros,
//! `png_image_free`, `png_image_error`, `png_safe_execute`, the sRGB tables) used by both the read side
//! ([`mod@read`], pngread.c) and the write side ([`mod@write`], pngwrite.c).
//! Owner: worker "simpread" (this file, `read.rs`, `tables.rs`); worker "simpwrite" owns `write.rs`.
//!
//! # Use
//!
//! Reading takes two calls on an [`Image`]: `begin_read_from_memory` / `begin_read_from_file` /
//! `begin_read_from_reader` reads the header and fills `width`, `height` and `format`; then set `format` to the
//! layout wanted (`PNG_FORMAT_RGBA`, `PNG_FORMAT_BGR`, `PNG_FORMAT_GRAY`, the 16-bit `PNG_FORMAT_LINEAR_*`, a
//! `*_COLORMAP` format) and call `finish_read` with a buffer of [`image_size`] bytes. Writing is one call:
//! fill in `width`, `height` and `format`, then `write_to_memory` or `write_to_file`.
//!
//! ```
//! use rs_libpng::simplified::{image_size, Image};
//! use rs_libpng::{PNG_FORMAT_BGRA, PNG_FORMAT_RGB};
//!
//! let rgb = [255u8, 0, 0, 0, 255, 0]; // a red and a green pixel
//! let mut image = Image::new();
//! (image.width, image.height, image.format) = (2, 1, PNG_FORMAT_RGB as u32);
//! let file = image.write_to_memory(false, &rgb, 0, None).expect("encode");
//!
//! let mut image = Image::new();
//! assert!(image.begin_read_from_memory(&file), "{}", String::from_utf8_lossy(image.message_bytes()));
//! image.format = PNG_FORMAT_BGRA as u32; // converted on the way out
//! let mut bgra = vec![0u8; image_size(&image) as usize];
//! assert!(image.finish_read(&mut bgra, 0, None));
//! assert_eq!(bgra, [0, 0, 255, 255, 0, 255, 0, 255]);
//! ```
//!
//! Every call returns `false` / `None` on failure and leaves the reason in [`Image::message_bytes`].
//!
//! # Error model
//!
//! The C code runs libpng under `png_safe_execute` (a `setjmp`); `png_safe_error` records the message in
//! `image->message` and jumps back.  Here every libpng error is an `Err(PngError)` and [`Image::safe_execute`] is the
//! catch point.  The libpng error/warning *handlers* installed on the [`Png`] are closures ([`safe_error_fn`],
//! [`safe_warning_fn`]) that record the message into a shared [`SafeLog`]; the log is the live copy of
//! `image.message` / `image.warning_or_error` while a safe context is open (it is copied in when the outermost
//! context opens and copied back when it closes), exactly like the C code that stores straight into the image.
// C: pngpriv.h:png_control, pngerror.c:png_safe_error/png_safe_warning/png_safe_execute, png.c:png_image_free

pub mod read;
pub mod tables;
pub mod write;

use crate::consts::*;
use crate::types::*;
use std::cell::RefCell;
use std::rc::Rc;

pub use tables::{SRGB_BASE, SRGB_DELTA, SRGB_TABLE};

// ---------------------------------------------------------------------------------------------------------------
// png_image
// ---------------------------------------------------------------------------------------------------------------

/// Size of `png_image::message`.
pub const IMAGE_MESSAGE_SIZE: usize = 64;

/// `png_image`.  `opaque` is `png_controlp`; every other field has its C name and meaning.
/// `message` is the fixed 64-byte buffer of the C struct (NUL terminated string; stale bytes after the NUL are kept
/// exactly like `png_safecat` leaves them, see [`Image::message_bytes`] for the logical string).
pub struct Image {
    pub opaque: Option<Box<Control>>,
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub flags: u32,
    pub colormap_entries: u32,
    pub warning_or_error: u32,
    pub message: [u8; IMAGE_MESSAGE_SIZE],
}

impl Default for Image {
    /// All zero (`memset(image, 0, sizeof *image)`): the caller still has to set `version = PNG_IMAGE_VERSION`.
    fn default() -> Image {
        Image {
            opaque: None,
            version: 0,
            width: 0,
            height: 0,
            format: 0,
            flags: 0,
            colormap_entries: 0,
            warning_or_error: 0,
            message: [0; IMAGE_MESSAGE_SIZE],
        }
    }
}

/// The live copy of the image's message / flags while a safe context is open (see the module comment).
#[derive(Clone, Debug)]
pub struct SafeLog {
    pub message: [u8; IMAGE_MESSAGE_SIZE],
    pub warning_or_error: u32,
}

impl Default for SafeLog {
    fn default() -> SafeLog {
        SafeLog {
            message: [0; IMAGE_MESSAGE_SIZE],
            warning_or_error: 0,
        }
    }
}

/// `png_control`: the library state behind `png_image::opaque`.  `safe_depth != 0` is the C `error_buf != NULL`
/// (inside `png_safe_execute`).  The memory source / owned `FILE` of the C struct live inside the read callback closure
/// installed on `png` (it is dropped, which closes a file, when `png` is dropped by [`Image::free`]).
pub struct Control {
    pub png: Png,
    pub info: Info,
    /// `for_write`
    pub for_write: bool,
    /// `owned_file`
    pub owned_file: bool,
    /// Nesting depth of `png_safe_execute` (`error_buf != NULL` when non-zero).
    pub safe_depth: u32,
    pub log: Rc<RefCell<SafeLog>>,
}

/// `png_safecat` into a fixed buffer, in place (the bytes after the new NUL are left untouched like C).
// C: pngerror.c:png_safecat
pub fn safecat_buf(buffer: &mut [u8], pos: usize, string: &[u8]) -> usize {
    let bufsize = buffer.len();
    let mut pos = pos;
    if pos < bufsize {
        for &c in string {
            if c == 0 || pos >= bufsize - 1 {
                break;
            }
            buffer[pos] = c;
            pos += 1;
        }
        buffer[pos] = 0;
    }
    pos
}

/// `png_safe_error` as an error handler for a [`Png`] whose `error_ptr` is the image: records the message in the
/// log (overwriting anything there) and reports "longjmped" (`Some(1)`) so the default handler does not run.
// C: pngerror.c:png_safe_error
pub fn safe_error_fn(log: Rc<RefCell<SafeLog>>) -> ErrorFn {
    Box::new(move |_png: &mut Png, msg: &[u8]| {
        let mut l = log.borrow_mut();
        safecat_buf(&mut l.message, 0, msg);
        l.warning_or_error |= PNG_IMAGE_ERROR as u32;
        Some(1)
    })
}

/// `png_safe_warning`: only the first warning is logged and only when nothing is logged yet.
// C: pngerror.c:png_safe_warning
pub fn safe_warning_fn(log: Rc<RefCell<SafeLog>>) -> WarnFn {
    Box::new(move |_png: &mut Png, msg: &[u8]| {
        let mut l = log.borrow_mut();
        if l.warning_or_error == 0 {
            safecat_buf(&mut l.message, 0, msg);
            l.warning_or_error |= PNG_IMAGE_WARNING as u32;
        }
        None
    })
}

impl Image {
    /// A fresh image ready for a `begin_read_*` / `begin_write_*` call (`memset 0`, `version = PNG_IMAGE_VERSION`).
    pub fn new() -> Image {
        Image {
            version: PNG_IMAGE_VERSION as u32,
            ..Image::default()
        }
    }

    /// The logical `message` string (up to the first NUL).
    pub fn message_bytes(&self) -> &[u8] {
        let n = self
            .message
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(IMAGE_MESSAGE_SIZE);
        &self.message[..n]
    }

    /// `PNG_IMAGE_FAILED(image)`
    pub fn failed(&self) -> bool {
        (self.warning_or_error & 0x03) > 1
    }

    /// `png_safecat(image->message, sizeof image->message, 0, msg)` (used by `png_image_error`).
    // C: pngerror.c:png_safecat
    pub fn set_message(&mut self, msg: &[u8]) {
        safecat_buf(&mut self.message, 0, msg);
    }

    /// `png_image_free()`: free the library state, but only when not inside a safe context (inside one the free
    /// happens when the outermost `png_safe_execute` returns).
    // C: png.c:png_image_free, png_image_free_function
    pub fn free(&mut self) {
        let safe = match self.opaque.as_ref() {
            Some(c) => c.safe_depth == 0,
            None => return,
        };
        if safe {
            // png_image_free_function: close an owned file (the read closure owns it), then destroy the structs;
            // dropping the control drops the `Png` (and with it the closure and any file) and the `Info`.
            if let Some(mut c) = self.opaque.take() {
                c.owned_file = false;
                drop(c);
            }
        }
    }

    /// `png_image_error()`: log `error_message`, flag `PNG_IMAGE_ERROR`, free the image and return 0 (`false`).
    // C: png.c:png_image_error
    pub fn error(&mut self, error_message: &str) -> bool {
        self.set_message(error_message.as_bytes());
        self.warning_or_error |= PNG_IMAGE_ERROR as u32;
        self.free();
        false
    }

    /// `png_safe_execute()`: run `f` with libpng errors caught.  Returns true on success; on failure the message and
    /// the `PNG_IMAGE_ERROR` flag are in the image and, if this is the outermost safe context, the image is freed.
    /// `f` returns `Ok(true)` (the C function returned 1), `Ok(false)` (it returned 0) or `Err` (it called
    /// `png_error`, which already logged the message through [`safe_error_fn`]).
    // C: pngerror.c:png_safe_execute
    pub fn safe_execute<F>(&mut self, f: F) -> bool
    where
        F: FnOnce(&mut Image) -> Result<bool>,
    {
        let saved_depth = match self.opaque.as_mut() {
            Some(c) => c.safe_depth,
            None => return false,
        };
        if saved_depth == 0 {
            self.log_in();
        }
        if let Some(c) = self.opaque.as_mut() {
            c.safe_depth = saved_depth + 1;
        }
        let r = f(self);
        if let Some(c) = self.opaque.as_mut() {
            c.safe_depth = saved_depth;
        }
        if saved_depth == 0 {
            self.log_out();
        }
        if let Ok(true) = r {
            return true;
        }
        // Failure: free only when about to return to the caller.
        if saved_depth == 0 {
            self.free();
        }
        false
    }

    /// Copy the image's message/flags into the shared log (outermost safe context opens).
    fn log_in(&mut self) {
        if let Some(c) = self.opaque.as_ref() {
            let mut l = c.log.borrow_mut();
            l.message = self.message;
            l.warning_or_error = self.warning_or_error;
        }
    }

    /// Copy the log back into the image (outermost safe context closes).
    fn log_out(&mut self) {
        if let Some(c) = self.opaque.as_ref() {
            let l = c.log.borrow();
            self.message = l.message;
            self.warning_or_error = l.warning_or_error;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// png.h format macros (`PNG_IMAGE_*`); arithmetic is `unsigned int` like C.
// ---------------------------------------------------------------------------------------------------------------

pub const FORMAT_FLAG_ALPHA: u32 = PNG_FORMAT_FLAG_ALPHA as u32;
pub const FORMAT_FLAG_COLOR: u32 = PNG_FORMAT_FLAG_COLOR as u32;
pub const FORMAT_FLAG_LINEAR: u32 = PNG_FORMAT_FLAG_LINEAR as u32;
pub const FORMAT_FLAG_COLORMAP: u32 = PNG_FORMAT_FLAG_COLORMAP as u32;
pub const FORMAT_FLAG_BGR: u32 = PNG_FORMAT_FLAG_BGR as u32;
pub const FORMAT_FLAG_AFIRST: u32 = PNG_FORMAT_FLAG_AFIRST as u32;
pub const FORMAT_FLAG_ASSOCIATED_ALPHA: u32 = PNG_FORMAT_FLAG_ASSOCIATED_ALPHA as u32;

/// `PNG_IMAGE_SAMPLE_CHANNELS(fmt)`: 1..4
pub fn image_sample_channels(fmt: u32) -> u32 {
    (fmt & (FORMAT_FLAG_COLOR | FORMAT_FLAG_ALPHA)) + 1
}
/// `PNG_IMAGE_SAMPLE_COMPONENT_SIZE(fmt)`: 1 or 2
pub fn image_sample_component_size(fmt: u32) -> u32 {
    ((fmt & FORMAT_FLAG_LINEAR) >> 2) + 1
}
/// `PNG_IMAGE_SAMPLE_SIZE(fmt)`
pub fn image_sample_size(fmt: u32) -> u32 {
    image_sample_channels(fmt) * image_sample_component_size(fmt)
}
/// `PNG_IMAGE_MAXIMUM_COLORMAP_COMPONENTS(fmt)`
pub fn image_maximum_colormap_components(fmt: u32) -> u32 {
    image_sample_channels(fmt) * 256
}
/// `PNG_IMAGE_PIXEL_CHANNELS(fmt)` (1 for a colour-mapped image)
pub fn image_pixel_channels(fmt: u32) -> u32 {
    if fmt & FORMAT_FLAG_COLORMAP != 0 {
        1
    } else {
        image_sample_channels(fmt)
    }
}
/// `PNG_IMAGE_PIXEL_COMPONENT_SIZE(fmt)` (1 for a colour-mapped image)
pub fn image_pixel_component_size(fmt: u32) -> u32 {
    if fmt & FORMAT_FLAG_COLORMAP != 0 {
        1
    } else {
        image_sample_component_size(fmt)
    }
}
/// `PNG_IMAGE_PIXEL_SIZE(fmt)` (1 for a colour-mapped image)
pub fn image_pixel_size(fmt: u32) -> u32 {
    if fmt & FORMAT_FLAG_COLORMAP != 0 {
        1
    } else {
        image_sample_size(fmt)
    }
}
/// `PNG_IMAGE_ROW_STRIDE(image)` (wrapping `unsigned int` product like C)
pub fn image_row_stride(image: &Image) -> u32 {
    image_pixel_channels(image.format).wrapping_mul(image.width)
}
/// `PNG_IMAGE_BUFFER_SIZE(image, row_stride)` (wrapping `unsigned int` arithmetic)
pub fn image_buffer_size(image: &Image, row_stride: u32) -> u32 {
    image_pixel_component_size(image.format)
        .wrapping_mul(image.height)
        .wrapping_mul(row_stride)
}
/// `PNG_IMAGE_SIZE(image)`
pub fn image_size(image: &Image) -> u32 {
    image_buffer_size(image, image_row_stride(image))
}
/// `PNG_IMAGE_COLORMAP_SIZE(image)`
pub fn image_colormap_size(image: &Image) -> u32 {
    image_sample_size(image.format).wrapping_mul(image.colormap_entries)
}
/// `PNG_IMAGE_DATA_SIZE(image)`
pub fn image_data_size(image: &Image) -> u32 {
    image_size(image).wrapping_add(image.height)
}

// ---------------------------------------------------------------------------------------------------------------
// Conversion macros of pngpriv.h
// ---------------------------------------------------------------------------------------------------------------

/// `PNG_sRGB_FROM_LINEAR(linear)`: `linear` is 0..255*65535 (a 16-bit linear value scaled by 255).
/// (An out-of-range argument, which C would turn into an out-of-bounds read, is clamped to the last table entry.)
// C: pngpriv.h:PNG_sRGB_FROM_LINEAR
#[inline]
pub fn srgb_from_linear(linear: u32) -> u8 {
    let idx = ((linear >> 15) as usize).min(511);
    (0xff & ((SRGB_BASE[idx] as u32 + (((linear & 0x7fff) * SRGB_DELTA[idx] as u32) >> 12)) >> 8))
        as u8
}

/// `PNG_DIV65535(v24)`
// C: pngpriv.h:PNG_DIV65535
#[inline]
pub fn div65535(v24: u32) -> u32 {
    v24.wrapping_add(32895) >> 16
}

/// `PNG_DIV257(v16)`
// C: pngpriv.h:PNG_DIV257
#[inline]
pub fn div257(v16: u32) -> u32 {
    div65535(v16.wrapping_mul(255))
}

/// `PNG_OUT_OF_RANGE(value, ideal, delta)`
// C: pngpriv.h:PNG_OUT_OF_RANGE
#[inline]
pub fn out_of_range(value: i32, ideal: i32, delta: i32) -> bool {
    value < ideal - delta || value > ideal + delta
}
