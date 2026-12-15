//! Rust port of `contrib/libtests/pngstest.c`: the test of the simplified API (`png_image_*`).  Every file is read in
//! the formats requested, written back (to memory, a stdio stream or a file name) in the same and, for linear data,
//! 8-bit form, read again, and the pixels are compared with the values calculated by this program's own model of the
//! conversions, within the error tables of `pngstest-errors.h`.  Same options, output text and exit codes as the C
//! program.
//!
//! DEVIATIONS: (1) the Rust simplified API takes buffer slices where C takes pointers; the guard bytes before and
//! after the image buffer are kept and checked, the whole tail of the allocation is handed to the library.
//! (2) `tmpfile()` is an unlinked file in the temp directory.  (3) For the fast comparison path the C code reads
//! `psa[4]` (one sample past a pixel) for an 'absent alpha'; the same bytes are read here from the surrounding buffer
//! (guard bytes past the end).
// C: contrib/libtests/pngstest.c
#![forbid(unsafe_code)]
// A faithful port of the C control flow: index loops, many-argument helpers and late initialisation mirror the source.
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::needless_late_init
)]

mod errors;

use png_progs::common::{self, err_bytes, flush_stdout, out_bytes};
use png_progs::cstd::{cat, strerror, strtoul};
use png_progs::{err, out};
use rs_libpng::png::PNG_HEADER_VERSION_STRING;
use rs_libpng::simplified::{self, Image as PngImage};
use rs_libpng::*;
use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------------------------
// Global state of the C program (statics)
// ---------------------------------------------------------------------------------------------------------------

struct Globals {
    /// `tmpf`
    tmpf: Vec<u8>,
    /// `color_seed`
    color_seed: [u32; 2],
    /// `sRGB_to_d`, `g22_to_d`
    srgb_to_d: [f64; 256],
    g22_to_d: [f64; 256],
    /// `gpc_error`, `gpc_error_via_linear`, `gpc_error_to_colormap`
    gpc_error: [[[u16; 4]; 16]; 16],
    gpc_error_via_linear: [[[u16; 4]; 4]; 16],
    gpc_error_to_colormap: [[[u16; 4]; 8]; 8],
    /// `write_one_file`'s `static unsigned int counter`
    counter: u32,
}

thread_local! {
    static G: RefCell<Globals> = RefCell::new(Globals {
        tmpf: b"TMP".to_vec(),
        color_seed: [0; 2],
        srgb_to_d: [0.0; 256],
        g22_to_d: [0.0; 256],
        gpc_error: errors::GPC_ERROR,
        gpc_error_via_linear: errors::GPC_ERROR_VIA_LINEAR,
        gpc_error_to_colormap: errors::GPC_ERROR_TO_COLORMAP,
        counter: 0,
    });
}

fn with_g<R>(f: impl FnOnce(&mut Globals) -> R) -> R {
    G.with(|g| f(&mut g.borrow_mut()))
}

fn srgb_to_d(i: i32) -> f64 {
    with_g(|g| g.srgb_to_d[i as usize])
}

fn g22_to_d(i: i32) -> f64 {
    with_g(|g| g.g22_to_d[i as usize])
}

/// `exit(code)` (flushes the C-style stdout buffer).
fn exit(code: i32) -> ! {
    common::exit(code)
}

/// `make_random_bytes`: "a linear congruential generator ... from the 'feedback taps' table in Horowitz and Hill".
// C: pngstest.c:make_random_bytes
fn make_random_bytes(seed: &mut [u32; 2], bytes: &mut [u8]) {
    let (mut u0, mut u1) = (seed[0], seed[1]);
    for b in bytes.iter_mut() {
        // There are thirty three bits, the next bit in the sequence is bit-33 XOR bit-20.  The top 1 bit is in u1,
        // the bottom 32 are in u0.  First generate 8 new bits then shift them in at the end.
        let u = ((u0 >> (20 - 8)) ^ ((u1 << 7) | (u0 >> (32 - 7)))) & 0xff;
        u1 <<= 8;
        u1 |= u0 >> 24;
        u0 <<= 8;
        u0 |= u;
        *b = u as u8;
    }
    seed[0] = u0;
    seed[1] = u1;
}

// C: pngstest.c:reseed
fn reseed() {
    with_g(|g| {
        g.color_seed[0] = 0x12345678;
        g.color_seed[1] = 0x9abcdef;
    });
}

// C: pngstest.c:random_color
fn random_color() -> Color {
    let mut b = [0u8; 3];
    with_g(|g| make_random_bytes(&mut g.color_seed, &mut b));
    Color {
        red: b[0],
        green: b[1],
        blue: b[2],
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Math support (contrib/tools/sRGB.h and the helpers of pngstest.c)
// ---------------------------------------------------------------------------------------------------------------

// C: pngstest.c:closestinteger
fn closestinteger(x: f64) -> f64 {
    (x + 0.5).floor()
}

// C: pngstest.c:u8d
fn u8d(d: f64) -> u8 {
    closestinteger(d) as u8
}

// C: pngstest.c:u16d
fn u16d(d: f64) -> u16 {
    closestinteger(d) as u16
}

// C: tools/sRGB.h:sRGB_from_linear
fn srgb_from_linear_d(l: f64) -> f64 {
    if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

// C: tools/sRGB.h:linear_from_sRGB
fn linear_from_srgb(s: f64) -> f64 {
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

// C: tools/sRGB.h:YfromRGB
fn y_from_rgb(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

// C: pngstest.c:init_sRGB_to_d
fn init_srgb_to_d() {
    with_g(|g| {
        g.srgb_to_d[0] = 0.0;
        for i in 1..255 {
            g.srgb_to_d[i] = linear_from_srgb(i as f64 / 255.0);
        }
        g.srgb_to_d[255] = 1.0;

        g.g22_to_d[0] = 0.0;
        for i in 1..255 {
            g.g22_to_d[i] = (i as f64 / 255.0).powf(1.0 / 0.45455);
        }
        g.g22_to_d[255] = 1.0;
    });
}

// C: pngstest.c:sRGB
fn srgb(linear: f64) -> i32 {
    u8d(255.0 * srgb_from_linear_d(linear)) as i32
}

// C: pngstest.c:isRGB
fn isrgb(fixed_linear: i32) -> i32 {
    srgb(fixed_linear as f64 / 65535.0)
}

// C: pngstest.c:ilinear
fn ilinear(fixed_srgb: i32) -> i32 {
    u16d(65535.0 * srgb_to_d(fixed_srgb)) as i32
}

// C: pngstest.c:ilineara
fn ilineara(fixed_srgb: i32, alpha: i32) -> i32 {
    u16d((257 * alpha) as f64 * srgb_to_d(fixed_srgb)) as i32
}

// C: pngstest.c:ilinear_g22
fn ilinear_g22(fixed_srgb: i32) -> i32 {
    u16d(65535.0 * g22_to_d(fixed_srgb)) as i32
}

// C: pngstest.c:YfromRGBint
fn y_from_rgb_int(ir: i32, ig: i32, ib: i32) -> f64 {
    y_from_rgb(ir as f64, ig as f64, ib as f64)
}

// ---------------------------------------------------------------------------------------------------------------
// Options and format names
// ---------------------------------------------------------------------------------------------------------------

const USE_FILE: u32 = 1; // else memory
const USE_STDIO: u32 = 2; // else use file name
const STRICT: u32 = 4; // fail on warnings too
const VERBOSE: u32 = 8;
const KEEP_TMPFILES: u32 = 16; // else delete temporary files
const KEEP_GOING: u32 = 32;
const ACCUMULATE: u32 = 64;
const FAST_WRITE: u32 = 128;
const SRGB_16BIT: u32 = 256;
const NO_RESEED: u32 = 512; // do not reseed on each new file
const GBG_ERROR: u32 = 1024; // do not ignore the gamma+background_rgb_to_gray warning.
const NEGATIVE_STRIDE: u32 = 2048; // negate row stride for bottom-up layout

// C: pngstest.c:print_opts
fn print_opts(opts: u32) {
    if opts & USE_FILE != 0 {
        out!(" --file");
    }
    if opts & USE_STDIO != 0 {
        out!(" --stdio");
    }
    if opts & STRICT == 0 {
        out!(" --nostrict");
    }
    if opts & VERBOSE != 0 {
        out!(" --verbose");
    }
    if opts & KEEP_TMPFILES != 0 {
        out!(" --preserve");
    }
    if opts & KEEP_GOING != 0 {
        out!(" --keep-going");
    }
    if opts & ACCUMULATE != 0 {
        out!(" --accumulate");
    }
    if opts & FAST_WRITE == 0 {
        // --fast is currently the default
        out!(" --slow");
    }
    if opts & SRGB_16BIT != 0 {
        out!(" --sRGB-16bit");
    }
    if opts & NO_RESEED != 0 {
        out!(" --noreseed");
    }
    // PNG_LIBPNG_VER < 10700 (else on by default)
    if opts & GBG_ERROR != 0 {
        out!(" --fault-gbg-warning");
    }
    if opts & NEGATIVE_STRIDE != 0 {
        out!(" --negative-stride");
    }
}

const FORMAT_NO_CHANGE: u32 = 0x8000_0000; // additional flag

/// A name table for all the formats - defines the format of the '+' arguments to pngstest.
const FORMAT_COUNT: u32 = 64;
const FORMAT_MASK: u32 = 0x3f;
const FORMAT_NAMES: [&str; 64] = [
    "sRGB-gray",
    "sRGB-gray+alpha",
    "sRGB-rgb",
    "sRGB-rgb+alpha",
    "linear-gray",
    "linear-gray+alpha",
    "linear-rgb",
    "linear-rgb+alpha",
    "color-mapped-sRGB-gray",
    "color-mapped-sRGB-gray+alpha",
    "color-mapped-sRGB-rgb",
    "color-mapped-sRGB-rgb+alpha",
    "color-mapped-linear-gray",
    "color-mapped-linear-gray+alpha",
    "color-mapped-linear-rgb",
    "color-mapped-linear-rgb+alpha",
    "sRGB-gray",
    "sRGB-gray+alpha",
    "sRGB-bgr",
    "sRGB-bgr+alpha",
    "linear-gray",
    "linear-gray+alpha",
    "linear-bgr",
    "linear-bgr+alpha",
    "color-mapped-sRGB-gray",
    "color-mapped-sRGB-gray+alpha",
    "color-mapped-sRGB-bgr",
    "color-mapped-sRGB-bgr+alpha",
    "color-mapped-linear-gray",
    "color-mapped-linear-gray+alpha",
    "color-mapped-linear-bgr",
    "color-mapped-linear-bgr+alpha",
    "sRGB-gray",
    "alpha+sRGB-gray",
    "sRGB-rgb",
    "alpha+sRGB-rgb",
    "linear-gray",
    "alpha+linear-gray",
    "linear-rgb",
    "alpha+linear-rgb",
    "color-mapped-sRGB-gray",
    "color-mapped-alpha+sRGB-gray",
    "color-mapped-sRGB-rgb",
    "color-mapped-alpha+sRGB-rgb",
    "color-mapped-linear-gray",
    "color-mapped-alpha+linear-gray",
    "color-mapped-linear-rgb",
    "color-mapped-alpha+linear-rgb",
    "sRGB-gray",
    "alpha+sRGB-gray",
    "sRGB-bgr",
    "alpha+sRGB-bgr",
    "linear-gray",
    "alpha+linear-gray",
    "linear-bgr",
    "alpha+linear-bgr",
    "color-mapped-sRGB-gray",
    "color-mapped-alpha+sRGB-gray",
    "color-mapped-sRGB-bgr",
    "color-mapped-alpha+sRGB-bgr",
    "color-mapped-linear-gray",
    "color-mapped-alpha+linear-gray",
    "color-mapped-linear-bgr",
    "color-mapped-alpha+linear-bgr",
];

fn format_name(f: u32) -> &'static str {
    FORMAT_NAMES.get(f as usize).copied().unwrap_or("")
}

/// Decode an argument to a format number.
// C: pngstest.c:formatof
fn formatof(arg: &[u8]) -> u32 {
    let (format, ep) = strtoul(arg, 0);
    if ep > 0 && ep == arg.len() && format < FORMAT_COUNT as u64 {
        return format as u32;
    }
    for f in 0..FORMAT_COUNT {
        if format_name(f).as_bytes() == arg {
            return f;
        }
    }
    err_bytes(&cat(&[b"pngstest: format name '", arg, b"' invalid\n"]));
    FORMAT_COUNT
}

/// Bitset/test functions for formats
struct FormatList {
    bits: [u32; 2],
}

impl FormatList {
    fn new() -> FormatList {
        FormatList { bits: [0; 2] }
    }
    fn is_initial(&self) -> bool {
        self.bits.iter().all(|&b| b == 0)
    }
    fn set(&mut self, format: u32) {
        if format < FORMAT_COUNT {
            self.bits[(format >> 5) as usize] |= 1u32 << (format & 31);
        }
    }
    fn isset(&self, format: u32) -> bool {
        format < FORMAT_COUNT && (self.bits[(format >> 5) as usize] & (1u32 << (format & 31))) != 0
    }
    // C: pngstest.c:format_default
    fn default_set(&mut self, redundant: bool) {
        if redundant {
            // set everything, including flags that are pointless
            self.bits = [!0; 2];
        } else {
            for f in 0..FORMAT_COUNT {
                // Eliminate redundant and unsupported settings.  BGR is meaningless if no color:
                if (f & FORMAT_FLAG_COLOR) == 0 && (f & FORMAT_FLAG_BGR) != 0 {
                    continue;
                }
                // AFIRST is meaningless if no alpha:
                if (f & FORMAT_FLAG_ALPHA) == 0 && (f & FORMAT_FLAG_AFIRST) != 0 {
                    continue;
                }
                self.set(f);
            }
        }
    }
}

use simplified::{
    FORMAT_FLAG_AFIRST, FORMAT_FLAG_ALPHA, FORMAT_FLAG_BGR, FORMAT_FLAG_COLOR,
    FORMAT_FLAG_COLORMAP, FORMAT_FLAG_LINEAR,
};

// ---------------------------------------------------------------------------------------------------------------
// THE Image STRUCTURE
// ---------------------------------------------------------------------------------------------------------------

/// A file shared between the image (which rewinds it) and the library's reader (which reads it).
#[derive(Clone)]
struct SharedFile(Rc<RefCell<std::io::BufReader<std::fs::File>>>);

impl Read for SharedFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().read(buf)
    }
}

/// The super-class of a png_image, contains the decoded image plus the input data necessary to re-read the file with
/// a different format.
struct Image {
    image: PngImage,
    opts: u32,
    /// `file_name` (the C pointer identity matters: see `Rc::ptr_eq` in `logpixel`)
    file_name: Rc<Vec<u8>>,
    stride_extra: i32,
    input_file: Option<SharedFile>,
    input_memory: Option<Vec<u8>>,
    buffer: Vec<u8>,
    stride: isize,
    bufsize: usize,
    allocsize: usize,
    /// `tmpfile_name` (empty: `tmpfile_name[0] == 0`)
    tmpfile_name: Vec<u8>,
    /// `colormap[256*4]` of `png_uint_16`, as native-endian bytes
    colormap: Vec<u8>,
}

// C: pngstest.c:newimage
fn newimage() -> Image {
    Image {
        image: PngImage::default(),
        opts: 0,
        file_name: Rc::new(Vec::new()),
        stride_extra: 0,
        input_file: None,
        input_memory: None,
        buffer: Vec::new(),
        stride: 0,
        bufsize: 0,
        allocsize: 0,
        tmpfile_name: Vec::new(),
        colormap: vec![0u8; 256 * 4 * 2],
    }
}

/// Reset the image to be read again - only needs to rewind the FILE object at present.
// C: pngstest.c:resetimage
fn resetimage(image: &mut Image) {
    if let Some(f) = &image.input_file {
        let _ = f.0.borrow_mut().seek(SeekFrom::Start(0));
    }
}

// C: pngstest.c:freebuffer
fn freebuffer(image: &mut Image) {
    image.buffer = Vec::new();
    image.bufsize = 0;
    image.allocsize = 0;
}

fn remove_file(name: &[u8]) {
    let _ = std::fs::remove_file(std::path::Path::new(std::ffi::OsStr::from_bytes(name)));
}

/// Delete function; cleans out all the allocated data and the temporary file in the image.
// C: pngstest.c:freeimage
fn freeimage(image: &mut Image) {
    freebuffer(image);
    image.image.free();
    image.input_file = None; // fclose
    image.input_memory = None;
    if !image.tmpfile_name.is_empty() && (image.opts & KEEP_TMPFILES) == 0 {
        remove_file(&image.tmpfile_name);
        image.tmpfile_name.clear();
    }
}

/// This is actually a re-initializer; allows an image structure to be re-used by freeing everything that relates to
/// an old image.
// C: pngstest.c:initimage
fn initimage(image: &mut Image, opts: u32, file_name: Rc<Vec<u8>>, stride_extra: i32) {
    freeimage(image);
    image.image = PngImage::default();
    image.opts = opts;
    image.file_name = file_name;
    image.stride_extra = stride_extra;
}

const BUFFER_INIT8: i32 = 73;

/// `PNG_IMAGE_BUFFER_SIZE(image, stride)` with a `ptrdiff_t` stride.
fn image_buffer_size_ptrdiff(image: &PngImage, stride: isize) -> usize {
    let cs = simplified::image_pixel_component_size(image.format);
    (cs.wrapping_mul(image.height) as u64).wrapping_mul(stride as i64 as u64) as usize
}

/// Make sure the image buffer is big enough; allows re-use of the buffer if the image is re-read.
// C: pngstest.c:allocbuffer
fn allocbuffer(image: &mut Image) {
    let size = image_buffer_size_ptrdiff(&image.image, image.stride);

    if size + 32 > image.bufsize {
        freebuffer(image);
        let mut v: Vec<u8> = Vec::new();
        if v.try_reserve_exact(size + 32).is_err() {
            flush_stdout();
            err!(
                "simpletest: out of memory allocating {}(+32) byte buffer\n",
                size
            );
            exit(1);
        }
        v.resize(size + 32, 0);
        image.buffer = v;
        image.bufsize = size + 32;
    }

    for b in image.buffer.iter_mut() {
        *b = 95;
    }
    for b in image.buffer[16..16 + size].iter_mut() {
        *b = BUFFER_INIT8 as u8;
    }
    image.allocsize = size;
}

/// Make sure 16 bytes match the given byte.
// C: pngstest.c:check16
fn check16(bp: &[u8], b: u8) -> bool {
    bp[..16].iter().any(|&x| x != b)
}

/// Check for overwrite in the image buffer.
// C: pngstest.c:checkbuffer
fn checkbuffer(image: &Image, arg: &[u8]) {
    if check16(&image.buffer[..16], 95) {
        flush_stdout();
        err_bytes(&cat(&[arg, b": overwrite at start of image buffer\n"]));
        exit(1);
    }
    if check16(&image.buffer[16 + image.allocsize..], 95) {
        flush_stdout();
        err_bytes(&cat(&[arg, b": overwrite at end of image buffer\n"]));
        exit(1);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// ERROR HANDLING
// ---------------------------------------------------------------------------------------------------------------

/// Log a terminal error, also frees the libpng part of the image if necessary.
// C: pngstest.c:logerror
fn logerror(image: &mut Image, a1: &[u8], a2: &[u8], a3: &[u8]) -> bool {
    flush_stdout();
    if image.image.warning_or_error != 0 {
        err_bytes(&cat(&[
            a1,
            a2,
            a3,
            b": ",
            image.image.message_bytes(),
            b"\n",
        ]));
    } else {
        err_bytes(&cat(&[a1, a2, a3, b"\n"]));
    }

    if image.image.opaque.is_some() {
        err_bytes(&cat(&[
            &image.file_name,
            b": image opaque pointer non-NULL on error\n",
        ]));
        image.image.free();
    }
    false
}

/// Log an error and close a file (just a utility to do both things in one function call.)
// C: pngstest.c:logclose
fn logclose(image: &mut Image, e: &std::io::Error, name: &[u8], operation: &[u8]) -> bool {
    logerror(image, name, operation, strerror(e).as_bytes())
}

/// Make sure the png_image has been freed - validates that libpng is doing what the spec says and freeing the image.
// C: pngstest.c:checkopaque
fn checkopaque(image: &mut Image) -> bool {
    if image.image.opaque.is_some() {
        image.image.free();
        let name = image.file_name.clone();
        logerror(image, &name, b": opaque not NULL", b"")
    } else if image.image.warning_or_error != 0
        && (if image.image.message_bytes()
            == b"libpng does not support gamma+background+rgb_to_gray"
        {
            image.opts & GBG_ERROR != 0
        } else {
            image.opts & STRICT != 0
        })
    {
        // Separate out the gamma+background_rgb_to_gray warning because it may produce opaque component errors
        let name = image.file_name.clone();
        let a2: &[u8] = if image.opts & GBG_ERROR != 0 {
            b" --fault-gbg-warning"
        } else {
            b" --strict"
        };
        logerror(image, &name, a2, b"")
    } else {
        true
    }
}

// ---------------------------------------------------------------------------------------------------------------
// IMAGE COMPARISON/CHECKING
// ---------------------------------------------------------------------------------------------------------------

/// The components, for grayscale images the gray value is in 'g' and if alpha is not present 'a' is set to 255 or
/// 65535 according to format.
#[derive(Clone, Copy, Default)]
struct Pixel {
    r: i32,
    g: i32,
    b: i32,
    a: i32,
}

/// The background as the original sRGB 8-bit value converted to the final integer format and as a double precision
/// linear value in the range 0..1 for with partially transparent pixels.
#[derive(Clone, Copy)]
struct Background {
    ir: i32,
    ig: i32,
    ib: i32,
    dr: f64,
    dg: f64,
    db: f64,
}

/// Basic image formats; control the data but not the layout thereof.
const BASE_FORMATS: u32 = FORMAT_FLAG_ALPHA | FORMAT_FLAG_COLOR | FORMAT_FLAG_LINEAR;

/// `get_pixel(format)(p, pb)`: read a Pixel from a buffer; the color-map flag is irrelevant here.
// C: pngstest.c:gp_g8 .. gp_abgr16, get_pixel
fn get_pixel(format: u32, pb: &[u8]) -> Pixel {
    let linear = format & FORMAT_FLAG_LINEAR != 0;
    let color = format & FORMAT_FLAG_COLOR != 0;
    let alpha = format & FORMAT_FLAG_ALPHA != 0;
    let bgr = color && format & FORMAT_FLAG_BGR != 0;
    let afirst = alpha && format & FORMAT_FLAG_AFIRST != 0;
    let s = |i: usize| -> i32 {
        if linear {
            u16::from_ne_bytes([pb[2 * i], pb[2 * i + 1]]) as i32
        } else {
            pb[i] as i32
        }
    };
    let opaque = if linear { 65535 } else { 255 };
    let off = if afirst { 1 } else { 0 };
    if color {
        let (ri, bi) = if bgr { (2, 0) } else { (0, 2) };
        Pixel {
            r: s(ri + off),
            g: s(1 + off),
            b: s(bi + off),
            a: if alpha {
                if afirst {
                    s(0)
                } else {
                    s(3)
                }
            } else {
                opaque
            },
        }
    } else {
        let g = s(off);
        Pixel {
            r: g,
            g,
            b: g,
            a: if alpha {
                if afirst {
                    s(0)
                } else {
                    s(1)
                }
            } else {
                opaque
            },
        }
    }
}

type Gpc = fn(&mut Pixel, &Pixel, Option<&Background>);

/// Simple copy:
// C: pngstest.c:gpc_noop
fn gpc_noop(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    *out = *inp;
}

/// 8-bit to 8-bit conversions: bckg: composite on gray background
// C: pngstest.c:gpc_bckg
fn gpc_bckg(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    if inp.a <= 0 {
        out.r = back.ig;
        out.g = back.ig;
        out.b = back.ig;
    } else if inp.a >= 255 {
        out.r = inp.g;
        out.g = inp.g;
        out.b = inp.g;
    } else {
        let a = inp.a as f64 / 255.0;
        let v = srgb(srgb_to_d(inp.g) * a + back.dg * (1.0 - a));
        out.r = v;
        out.g = v;
        out.b = v;
    }
    out.a = 255;
}

/// bckc: composite on color background
// C: pngstest.c:gpc_bckc
fn gpc_bckc(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    if inp.a <= 0 {
        out.r = back.ir;
        out.g = back.ig;
        out.b = back.ib;
    } else if inp.a >= 255 {
        out.r = inp.r;
        out.g = inp.g;
        out.b = inp.b;
    } else {
        let a = inp.a as f64 / 255.0;
        out.r = srgb(srgb_to_d(inp.r) * a + back.dr * (1.0 - a));
        out.g = srgb(srgb_to_d(inp.g) * a + back.dg * (1.0 - a));
        out.b = srgb(srgb_to_d(inp.b) * a + back.db * (1.0 - a));
    }
    out.a = 255;
}

fn y_srgb(inp: &Pixel) -> f64 {
    y_from_rgb(srgb_to_d(inp.r), srgb_to_d(inp.g), srgb_to_d(inp.b))
}

/// g8: convert sRGB components to sRGB grayscale
// C: pngstest.c:gpc_g8
fn gpc_g8(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = if inp.r == inp.g && inp.g == inp.b {
        inp.g
    } else {
        srgb(y_srgb(inp))
    };
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = inp.a;
}

/// g8b: convert sRGB components to grayscale and composite on gray background
// C: pngstest.c:gpc_g8b
fn gpc_g8b(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    let v;
    if inp.a <= 0 {
        v = back.ig;
    } else if inp.a >= 255 {
        v = if inp.r == inp.g && inp.g == inp.b {
            inp.g
        } else {
            srgb(y_srgb(inp))
        };
    } else {
        let a = inp.a as f64 / 255.0;
        v = srgb(a * y_srgb(inp) + back.dg * (1.0 - a));
    }
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 255;
}

/// Apply `f` to the three components with the C code's "reuse the previous value if equal" structure (the result is
/// identical to calling `f` three times, `f` being pure).
fn map3(inp: &Pixel, f: impl Fn(i32) -> i32) -> (i32, i32, i32) {
    (f(inp.r), f(inp.g), f(inp.b))
}

/// 8-bit to 16-bit conversions: lin: make sRGB components linear, alpha := 65535
// C: pngstest.c:gpc_lin
fn gpc_lin(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let (r, g, b) = map3(inp, ilinear);
    out.r = r;
    out.g = g;
    out.b = b;
    out.a = 65535;
}

/// pre: make sRGB components linear and premultiply by alpha (scale alpha)
// C: pngstest.c:gpc_pre
fn gpc_pre(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let (r, g, b) = map3(inp, |c| ilineara(c, inp.a));
    out.r = r;
    out.g = g;
    out.b = b;
    out.a = inp.a * 257;
}

/// pre': as 'pre' but alpha := 65535
// C: pngstest.c:gpc_preq
fn gpc_preq(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let (r, g, b) = map3(inp, |c| ilineara(c, inp.a));
    out.r = r;
    out.g = g;
    out.b = b;
    out.a = 65535;
}

/// glin: make sRGB components linear, convert to grayscale, alpha := 65535
// C: pngstest.c:gpc_glin
fn gpc_glin(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = if inp.r == inp.g && inp.g == inp.b {
        ilinear(inp.g)
    } else {
        u16d(65535.0 * y_srgb(inp)) as i32
    };
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 65535;
}

/// gpre: make sRGB components grayscale and linear and premultiply by alpha
// C: pngstest.c:gpc_gpre
fn gpc_gpre(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = if inp.r == inp.g && inp.g == inp.b {
        ilineara(inp.g, inp.a)
    } else {
        u16d((inp.a * 257) as f64 * y_srgb(inp)) as i32
    };
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 257 * inp.a;
}

/// gpr': as 'gpre' but alpha := 65535
// C: pngstest.c:gpc_gprq
fn gpc_gprq(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = if inp.r == inp.g && inp.g == inp.b {
        ilineara(inp.g, inp.a)
    } else {
        u16d((inp.a * 257) as f64 * y_srgb(inp)) as i32
    };
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 65535;
}

/// 8-bit to 16-bit conversions for gAMA 45455 encoded values: Lin: make gAMA 45455 components linear, alpha := 65535
// C: pngstest.c:gpc_Lin
fn gpc_lin_g22(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let (r, g, b) = map3(inp, ilinear_g22);
    out.r = r;
    out.g = g;
    out.b = b;
    out.a = 65535;
}

/// 16-bit to 8-bit conversions: sRGB: convert linear components to sRGB, alpha := 255
// C: pngstest.c:gpc_sRGB
fn gpc_srgb(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let (r, g, b) = map3(inp, isrgb);
    out.r = r;
    out.g = g;
    out.b = b;
    out.a = 255;
}

/// unpg: unpremultiply gray component and convert to sRGB (scale alpha)
// C: pngstest.c:gpc_unpg
fn gpc_unpg(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    if inp.a <= 128 {
        out.r = 255;
        out.g = 255;
        out.b = 255;
        out.a = 0;
    } else {
        let v = srgb(inp.g as f64 / inp.a as f64);
        out.r = v;
        out.g = v;
        out.b = v;
        out.a = u8d(inp.a as f64 / 257.0) as i32;
    }
}

/// unpc: unpremultiply color components and convert to sRGB (scale alpha); also `sCp`
// C: pngstest.c:gpc_unpc, gpc_sCp
fn gpc_unpc(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    if inp.a <= 128 {
        out.r = 255;
        out.g = 255;
        out.b = 255;
        out.a = 0;
    } else {
        out.r = srgb(inp.r as f64 / inp.a as f64);
        out.g = srgb(inp.g as f64 / inp.a as f64);
        out.b = srgb(inp.b as f64 / inp.a as f64);
        out.a = u8d(inp.a as f64 / 257.0) as i32;
    }
}

/// b16g: composite linear onto gray background and convert the result to sRGB
// C: pngstest.c:gpc_b16g
fn gpc_b16g(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    if inp.a <= 0 {
        out.r = back.ig;
        out.g = back.ig;
        out.b = back.ig;
    } else {
        let mut a = inp.a as f64 / 65535.0;
        let a1 = 1.0 - a;
        a /= 65535.0;
        let v = srgb(inp.g as f64 * a + back.dg * a1);
        out.r = v;
        out.g = v;
        out.b = v;
    }
    out.a = 255;
}

/// b16c: composite linear onto color background and convert the result to sRGB
// C: pngstest.c:gpc_b16c
fn gpc_b16c(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    if inp.a <= 0 {
        out.r = back.ir;
        out.g = back.ig;
        out.b = back.ib;
    } else {
        let mut a = inp.a as f64 / 65535.0;
        let a1 = 1.0 - a;
        a /= 65535.0;
        out.r = srgb(inp.r as f64 * a + back.dr * a1);
        out.g = srgb(inp.g as f64 * a + back.dg * a1);
        out.b = srgb(inp.b as f64 * a + back.db * a1);
    }
    out.a = 255;
}

/// sG: convert linear RGB to sRGB grayscale
// C: pngstest.c:gpc_sG
fn gpc_sg(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = srgb(y_from_rgb_int(inp.r, inp.g, inp.b) / 65535.0);
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 255;
}

/// sGp: unpremultiply RGB then convert to sRGB grayscale
// C: pngstest.c:gpc_sGp
fn gpc_sgp(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    if inp.a <= 128 {
        out.r = 255;
        out.g = 255;
        out.b = 255;
        out.a = 0;
    } else {
        let v = srgb(y_from_rgb_int(inp.r, inp.g, inp.b) / inp.a as f64);
        out.r = v;
        out.g = v;
        out.b = v;
        out.a = u8d(inp.a as f64 / 257.0) as i32;
    }
}

/// gb16: composite linear onto background and convert to sRGB grayscale
// C: pngstest.c:gpc_gb16
fn gpc_gb16(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    let v;
    if inp.a <= 0 {
        v = back.ig;
    } else if inp.a >= 65535 {
        v = isrgb(inp.g);
    } else {
        let mut a = inp.a as f64 / 65535.0;
        let a1 = 1.0 - a;
        a /= 65535.0;
        v = srgb(inp.g as f64 * a + back.dg * a1);
    }
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 255;
}

/// cb16: composite linear onto background and convert to sRGB
// C: pngstest.c:gpc_cb16
fn gpc_cb16(out: &mut Pixel, inp: &Pixel, back: Option<&Background>) {
    let back = back.unwrap();
    if inp.a <= 0 {
        out.r = back.ir;
        out.g = back.ig;
        out.b = back.ib;
    } else if inp.a >= 65535 {
        out.r = isrgb(inp.r);
        out.g = isrgb(inp.g);
        out.b = isrgb(inp.b);
    } else {
        let mut a = inp.a as f64 / 65535.0;
        let a1 = 1.0 - a;
        a /= 65535.0;
        out.r = srgb(inp.r as f64 * a + back.dr * a1);
        out.g = srgb(inp.g as f64 * a + back.dg * a1);
        out.b = srgb(inp.b as f64 * a + back.db * a1);
    }
    out.a = 255;
}

/// 16-bit to 16-bit conversions: A: set alpha to 65535
// C: pngstest.c:gpc_A
fn gpc_a(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    out.r = inp.r;
    out.g = inp.g;
    out.b = inp.b;
    out.a = 65535;
}

/// g16: convert linear RGB to linear grayscale (alpha := 65535)
// C: pngstest.c:gpc_g16
fn gpc_g16(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = u16d(y_from_rgb_int(inp.r, inp.g, inp.b)) as i32;
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = 65535;
}

/// g16': as 'g16' but alpha is unchanged
// C: pngstest.c:gpc_g16q
fn gpc_g16q(out: &mut Pixel, inp: &Pixel, _back: Option<&Background>) {
    let v = u16d(y_from_rgb_int(inp.r, inp.g, inp.b)) as i32;
    out.r = v;
    out.g = v;
    out.b = v;
    out.a = inp.a;
}

//   OUT:    ----- 8-bit -----    ----- 16-bit -----
//   IN     G    GA   RGB  RGBA  G    GA   RGB  RGBA
//  8 G     .    .    .    .     lin  lin  lin  lin
//  8 GA    bckg .    bckc .     pre' pre  pre' pre
//  8 RGB   g8   g8   .    .     glin glin lin  lin
//  8 RGBA  g8b  g8   bckc .     gpr' gpre pre' pre
// 16 G     sRGB sRGB sRGB sRGB  .    .    .    .
// 16 GA    b16g unpg b16c unpc  A    .    A    .
// 16 RGB   sG   sG   sRGB sRGB  g16  g16  .    .
// 16 RGBA  gb16 sGp  cb16 sCp   g16  g16' A    .
// gpc_fn[in_format & BASE_FORMATS][out_format & BASE_FORMATS]
// C: pngstest.c:gpc_fn
#[rustfmt::skip]
const GPC_FN: [[Gpc; 8]; 8] = [
    [gpc_noop, gpc_noop, gpc_noop, gpc_noop, gpc_lin_g22, gpc_lin_g22, gpc_lin_g22, gpc_lin_g22],
    [gpc_bckg, gpc_noop, gpc_bckc, gpc_noop, gpc_preq, gpc_pre, gpc_preq, gpc_pre],
    [gpc_g8, gpc_g8, gpc_noop, gpc_noop, gpc_glin, gpc_glin, gpc_lin, gpc_lin],
    [gpc_g8b, gpc_g8, gpc_bckc, gpc_noop, gpc_gprq, gpc_gpre, gpc_preq, gpc_pre],
    [gpc_srgb, gpc_srgb, gpc_srgb, gpc_srgb, gpc_noop, gpc_noop, gpc_noop, gpc_noop],
    [gpc_b16g, gpc_unpg, gpc_b16c, gpc_unpc, gpc_a, gpc_noop, gpc_a, gpc_noop],
    [gpc_sg, gpc_sg, gpc_srgb, gpc_srgb, gpc_g16, gpc_g16, gpc_noop, gpc_noop],
    [gpc_gb16, gpc_sgp, gpc_cb16, gpc_unpc, gpc_g16, gpc_g16q, gpc_a, gpc_noop],
];

/// The array is repeated for the cases where both the input and output are color mapped because then different
/// algorithms are used.
// C: pngstest.c:gpc_fn_colormapped
#[rustfmt::skip]
const GPC_FN_COLORMAPPED: [[Gpc; 8]; 8] = [
    [gpc_noop, gpc_noop, gpc_noop, gpc_noop, gpc_lin, gpc_lin, gpc_lin, gpc_lin],
    [gpc_bckg, gpc_noop, gpc_bckc, gpc_noop, gpc_preq, gpc_pre, gpc_preq, gpc_pre],
    [gpc_g8, gpc_g8, gpc_noop, gpc_noop, gpc_glin, gpc_glin, gpc_lin, gpc_lin],
    [gpc_g8b, gpc_g8, gpc_bckc, gpc_noop, gpc_gprq, gpc_gpre, gpc_preq, gpc_pre],
    [gpc_srgb, gpc_srgb, gpc_srgb, gpc_srgb, gpc_noop, gpc_noop, gpc_noop, gpc_noop],
    [gpc_b16g, gpc_unpg, gpc_b16c, gpc_unpc, gpc_a, gpc_noop, gpc_a, gpc_noop],
    [gpc_sg, gpc_sg, gpc_srgb, gpc_srgb, gpc_g16, gpc_g16, gpc_noop, gpc_noop],
    [gpc_gb16, gpc_sgp, gpc_cb16, gpc_unpc, gpc_g16, gpc_g16q, gpc_a, gpc_noop],
];

/// Where the error values of a Transform live in the (mutable) static tables (`error_ptr`).
#[derive(Clone, Copy)]
enum ErrRef {
    Direct(usize, usize),
    ViaLinear(usize, usize),
    ToColormap(usize, usize),
}

impl ErrRef {
    fn load(&self) -> [u16; 4] {
        with_g(|g| match *self {
            ErrRef::Direct(i, o) => g.gpc_error[i][o],
            ErrRef::ViaLinear(i, o) => g.gpc_error_via_linear[i][o],
            ErrRef::ToColormap(i, o) => g.gpc_error_to_colormap[i][o],
        })
    }
    fn store(&self, v: [u16; 4]) {
        with_g(|g| match *self {
            ErrRef::Direct(i, o) => g.gpc_error[i][o] = v,
            ErrRef::ViaLinear(i, o) => g.gpc_error_via_linear[i][o] = v,
            ErrRef::ToColormap(i, o) => g.gpc_error_to_colormap[i][o] = v,
        });
    }
}

struct Transform {
    // Basic pixel information (the images' formats and names, for error messages):
    in_format: u32,
    out_format: u32,
    in_file_name: Rc<Vec<u8>>,
    out_file_name: Rc<Vec<u8>>,
    background: Option<Background>,
    in_opaque: i32,
    is_palette: bool,
    accumulate: bool,
    output_8bit: bool,
    transform: Gpc,
    from_linear: Option<Gpc>,
    error: [u16; 4],
    error_ptr: ErrRef,
}

/// Return a 'transform' as above for the given format conversion.
// C: pngstest.c:transform_from_formats
fn transform_from_formats(
    in_image: &Image,
    out_image: &Image,
    background: Option<Color>,
    via_linear: bool,
) -> Transform {
    let in_format_full = in_image.image.format;
    let out_format_full = out_image.image.format;

    let in_opaque = if in_format_full & FORMAT_FLAG_LINEAR != 0 {
        65535
    } else {
        255
    };
    let output_8bit = (out_format_full & FORMAT_FLAG_LINEAR) == 0;
    let accumulate = (in_image.opts & ACCUMULATE) != 0;

    // Remove the ordering information:
    let in_format = in_format_full & (BASE_FORMATS | FORMAT_FLAG_COLORMAP);
    let in_base = in_format & BASE_FORMATS;
    let out_format = out_format_full & (BASE_FORMATS | FORMAT_FLAG_COLORMAP);
    let out_base = out_format & BASE_FORMATS;

    let transform: Gpc;
    let from_linear: Option<Gpc>;
    let error_ptr: ErrRef;

    if via_linear {
        // Check for an error in this program:
        if out_format & (FORMAT_FLAG_LINEAR | FORMAT_FLAG_COLORMAP) != 0 {
            err!(
                "internal transform via linear error 0x{:x}->0x{:x}\n",
                in_format,
                out_format
            );
            exit(1);
        }
        transform = GPC_FN[in_base as usize][(out_base | FORMAT_FLAG_LINEAR) as usize];
        from_linear = Some(GPC_FN[(out_base | FORMAT_FLAG_LINEAR) as usize][out_base as usize]);
        error_ptr = ErrRef::ViaLinear(in_format as usize, out_format as usize);
    } else if (!in_format & out_format & FORMAT_FLAG_COLORMAP) != 0 {
        // The input is not colormapped but the output is, the errors will typically be large (only the
        // grayscale-no-alpha case permits preserving even 8-bit values.)
        transform = GPC_FN[in_base as usize][out_base as usize];
        from_linear = None;
        error_ptr = ErrRef::ToColormap(in_base as usize, out_base as usize);
    } else {
        // The caller handles the colormap->pixel value conversion, so the transform function just gets a pixel
        // value, however because libpng currently contains a different implementation for mapping a colormap if both
        // input and output are colormapped we need different conversion functions to deal with errors in the libpng
        // implementation.
        transform = if in_format & out_format & FORMAT_FLAG_COLORMAP != 0 {
            GPC_FN_COLORMAPPED[in_base as usize][out_base as usize]
        } else {
            GPC_FN[in_base as usize][out_base as usize]
        };
        from_linear = None;
        error_ptr = ErrRef::Direct(in_format as usize, out_format as usize);
    }

    // Follow the libpng simplified API rules to work out what to pass to the gpc routines as a background value, if
    // one is not required pass NULL so that this program crashes in the even of a programming error.
    let mut bg: Option<Background> = None; // default: not required

    // Rule 1: background only need be supplied if alpha is to be removed
    if in_format & !out_format & FORMAT_FLAG_ALPHA != 0 {
        // The input value is 'NULL' to use the background and (otherwise) an sRGB background color (to use a solid
        // color).  The code above uses a fixed byte value, BUFFER_INIT8, for buffer even for 16-bit output.  For
        // linear (16-bit) output the sRGB background color is ignored; the composition is always on the background
        // (so BUFFER_INIT8 * 257), except that for the colormap (i.e. linear colormapped output) black is used.
        if out_format & FORMAT_FLAG_LINEAR != 0 || via_linear {
            if out_format & FORMAT_FLAG_COLORMAP != 0 {
                bg = Some(Background {
                    ir: 0,
                    ig: 0,
                    ib: 0,
                    dr: 0.0,
                    dg: 0.0,
                    db: 0.0,
                });
            } else {
                bg = Some(Background {
                    ir: BUFFER_INIT8 * 257,
                    ig: BUFFER_INIT8 * 257,
                    ib: BUFFER_INIT8 * 257,
                    dr: 0.0,
                    dg: 0.0,
                    db: 0.0,
                });
            }
        } else {
            // sRGB output
            if let Some(background) = background {
                if out_format & FORMAT_FLAG_COLOR != 0 {
                    bg = Some(Background {
                        ir: background.red as i32,
                        ig: background.green as i32,
                        ib: background.blue as i32,
                        dr: srgb_to_d(background.red as i32),
                        dg: srgb_to_d(background.green as i32),
                        db: srgb_to_d(background.blue as i32),
                    });
                } else {
                    // grayscale: libpng only looks at 'g'
                    let g = background.green as i32;
                    bg = Some(Background {
                        ir: g,
                        ig: g,
                        ib: g,
                        dr: srgb_to_d(g),
                        dg: srgb_to_d(g),
                        db: srgb_to_d(g),
                    });
                }
            } else if (out_format & FORMAT_FLAG_COLORMAP) == 0 {
                bg = Some(Background {
                    ir: BUFFER_INIT8,
                    ig: BUFFER_INIT8,
                    ib: BUFFER_INIT8,
                    dr: srgb_to_d(BUFFER_INIT8),
                    dg: srgb_to_d(BUFFER_INIT8),
                    db: srgb_to_d(BUFFER_INIT8),
                });
            }
            // Else the output is colormapped and a background color must be provided; if pngstest crashes then
            // that is a bug in this program (though libpng should png_error as well.)
        }
    }

    // Copy the error values into the Transform:
    let error = error_ptr.load();

    Transform {
        in_format: in_format_full,
        out_format: out_format_full,
        in_file_name: in_image.file_name.clone(),
        out_file_name: out_image.file_name.clone(),
        background: bg,
        in_opaque,
        is_palette: false, // set by caller if required
        accumulate,
        output_8bit,
        transform,
        from_linear,
        error,
        error_ptr,
    }
}

// C: pngstest.c:print_pixel
fn print_pixel(pixel: &Pixel, format: u32) -> String {
    let name = format_name(format);
    match format & (FORMAT_FLAG_ALPHA | FORMAT_FLAG_COLOR) {
        0 => format!("{}({})", name, pixel.g),
        FORMAT_FLAG_ALPHA => format!("{}({},{})", name, pixel.g, pixel.a),
        FORMAT_FLAG_COLOR => format!("{}({},{},{})", name, pixel.r, pixel.g, pixel.b),
        _ => format!("{}({},{},{},{})", name, pixel.r, pixel.g, pixel.b, pixel.a),
    }
}

// C: pngstest.c:logpixel
fn logpixel(
    tr: &Transform,
    in_image: &mut Image,
    x: u32,
    y: u32,
    inp: &Pixel,
    calc: &Pixel,
    out: &Pixel,
    reason: &str,
) -> bool {
    let in_format = tr.in_format;
    let out_format = tr.out_format;
    let mut back_format = out_format & !FORMAT_FLAG_ALPHA;
    let mut via_linear = "";

    let pixel_in = print_pixel(inp, in_format);
    let pixel_calc = print_pixel(calc, out_format);
    let pixel_out = print_pixel(out, out_format);

    let pixel_loc = if tr.is_palette {
        format!("palette: {}", y)
    } else {
        format!("{},{}", x, y)
    };

    if tr.from_linear.is_some() {
        via_linear = " (via linear)";
        // And as a result the *read* format which did any background processing was itself linear, so the
        // background color information is also linear.
        back_format |= FORMAT_FLAG_LINEAR;
    }

    let background_info = match &tr.background {
        Some(b) => {
            let back = Pixel {
                r: b.ir,
                g: b.ig,
                b: b.ib,
                a: -1,
            };
            format!(" on background {}", print_pixel(&back, back_format))
        }
        None => String::new(),
    };

    let in_name = in_image.file_name.clone();
    if !Rc::ptr_eq(&tr.in_file_name, &tr.out_file_name) {
        let error_buffer = format!(
            "({}) {} error{}:\n {}{} ->\n       {}\n  not: {}.\nUse --preserve and examine: ",
            pixel_loc, reason, via_linear, pixel_in, background_info, pixel_out, pixel_calc
        );
        let out_name = tr.out_file_name.clone();
        logerror(in_image, &in_name, error_buffer.as_bytes(), &out_name)
    } else {
        let error_buffer = format!(
            "({}) {} error{}:\n {}{} ->\n       {}\n  not: {}.\n The error happened when reading the original file with this format.",
            pixel_loc, reason, via_linear, pixel_in, background_info, pixel_out, pixel_calc
        );
        logerror(in_image, &in_name, error_buffer.as_bytes(), b"")
    }
}

// C: pngstest.c:cmppixel
fn cmppixel(
    tr: &mut Transform,
    in_image: &mut Image,
    inb: &[u8],
    outb: &[u8],
    x: u32,
    y: u32,
) -> bool {
    let pixel_in = get_pixel(tr.in_format, inb);
    let mut pixel_calc = Pixel::default();
    let mut pixel_out = Pixel::default();

    match tr.from_linear {
        None => (tr.transform)(&mut pixel_calc, &pixel_in, tr.background.as_ref()),
        Some(fl) => {
            (tr.transform)(&mut pixel_out, &pixel_in, tr.background.as_ref());
            fl(&mut pixel_calc, &pixel_out, None);
        }
    }

    pixel_out = get_pixel(tr.out_format, outb);

    // Eliminate the case where the input and output values match exactly.
    if pixel_calc.a == pixel_out.a
        && pixel_calc.r == pixel_out.r
        && pixel_calc.g == pixel_out.g
        && pixel_calc.b == pixel_out.b
    {
        return true;
    }

    // Eliminate the case where the output pixel is transparent and the output is 8-bit - any component values are
    // valid.  Don't check the input alpha here to also skip the 16-bit small alpha cases.
    if tr.output_8bit && pixel_calc.a == 0 && pixel_out.a == 0 {
        return true;
    }

    // Check for alpha errors first; an alpha error can damage the components too so avoid spurious checks on
    // components if one is found.
    let mut errmsg: Option<&'static str> = None;
    {
        let err_a = (pixel_calc.a - pixel_out.a).abs();
        if err_a > tr.error[3] as i32 {
            // If accumulating check the components too
            if tr.accumulate {
                tr.error[3] = err_a as u16;
            } else {
                errmsg = Some("alpha");
            }
        }
    }

    // Now if *either* of the output alphas are 0 but alpha is within tolerance eliminate the 8-bit component
    // comparison.
    if errmsg.is_none() && tr.output_8bit && (pixel_calc.a == 0 || pixel_out.a == 0) {
        return true;
    }

    if errmsg.is_none() {
        // else just signal an alpha error
        let err_r = (pixel_calc.r - pixel_out.r).abs();
        let err_g = (pixel_calc.g - pixel_out.g).abs();
        let err_b = (pixel_calc.b - pixel_out.b).abs();
        let limit: usize;

        if (err_r | err_g | err_b) == 0 {
            return true; // exact match
        }

        // Mismatch on a component, check the input alpha
        if pixel_in.a >= tr.in_opaque {
            errmsg = Some("opaque component");
            limit = 2; // opaque
        } else if pixel_in.a > 0 {
            errmsg = Some("alpha component");
            limit = 1; // partially transparent
        } else {
            errmsg = Some("transparent component (background)");
            limit = 0; // transparent
        }

        let mut maxerr = err_r;
        if maxerr < err_g {
            maxerr = err_g;
        }
        if maxerr < err_b {
            maxerr = err_b;
        }

        if maxerr <= tr.error[limit] as i32 {
            return true; // within the error limits
        }

        // Handle a component mis-match; log it, just return an error code, or accumulate it.
        if tr.accumulate {
            tr.error[limit] = maxerr as u16;
            return true; // to cause the caller to keep going
        }
    }

    // Failure to match and not accumulating, so the error must be logged.
    logpixel(
        tr,
        in_image,
        x,
        y,
        &pixel_in,
        &pixel_calc,
        &pixel_out,
        errmsg.unwrap(),
    )
}

/// Given a format return the number of channels and the location of each channel (see the C comment).
// C: pngstest.c:component_loc
fn component_loc(loc: &mut [u8; 4], format: u32) -> u8 {
    let mut channels: u8;

    if format & FORMAT_FLAG_COLOR != 0 {
        channels = 3;
        loc[2] = 1;
        if format & FORMAT_FLAG_BGR != 0 {
            loc[1] = 2;
            loc[3] = 0;
        } else {
            loc[1] = 0;
            loc[3] = 2;
        }
    } else {
        channels = 1;
        loc[1] = 0;
        loc[2] = 0;
        loc[3] = 0;
    }

    if format & FORMAT_FLAG_ALPHA != 0 {
        if format & FORMAT_FLAG_AFIRST != 0 {
            loc[0] = 0;
            loc[1] += 1;
            loc[2] += 1;
            loc[3] += 1;
        } else {
            loc[0] = channels;
        }
        channels += 1;
    } else {
        loc[0] = 4; // not present
    }

    channels
}

/// A pixel in a buffer; reads past the end of the buffer see the 95 guard bytes (C reads the following memory).
#[derive(Clone, Copy)]
struct PixRef<'a> {
    src: &'a [u8],
    off: usize,
}

impl<'a> PixRef<'a> {
    fn byte(&self, i: usize) -> u8 {
        self.src.get(self.off + i).copied().unwrap_or(95)
    }
    fn u16(&self, i: usize) -> u16 {
        u16::from_ne_bytes([self.byte(2 * i), self.byte(2 * i + 1)])
    }
    fn slice(&self, n: usize) -> &'a [u8] {
        &self.src[self.off..self.off + n]
    }
}

/// Compare two images, the original 'a', which was written out then read back in to give image 'b'.  The formats may
/// have been changed.
// C: pngstest.c:compare_two_images
fn compare_two_images(
    a: &mut Image,
    b: &mut Image,
    via_linear: bool,
    background: Option<Color>,
) -> bool {
    let mut stridea = a.stride;
    let mut strideb = b.stride;
    let mut rowa: isize = 16;
    let mut rowb: isize = 16;
    let width = a.image.width;
    let height = a.image.height;
    let formata = a.image.format;
    let formatb = b.image.format;
    let a_sample = simplified::image_sample_size(formata) as usize;
    let b_sample = simplified::image_sample_size(formatb) as usize;
    let alpha_added: i32;
    let alpha_removed: i32;
    let bchannels: i32;
    let mut btoa = [0i32; 4];

    // This should never happen:
    if width != b.image.width || height != b.image.height {
        let name = a.file_name.clone();
        let bname = b.file_name.clone();
        return logerror(a, &name, b": width x height changed: ", &bname);
    }

    // Set up the background and the transform
    let mut tr = transform_from_formats(a, b, background, via_linear);

    // Find the first row and inter-row space.
    if (formata & FORMAT_FLAG_COLORMAP) == 0 && (formata & FORMAT_FLAG_LINEAR) != 0 {
        stridea *= 2;
    }
    if (formatb & FORMAT_FLAG_COLORMAP) == 0 && (formatb & FORMAT_FLAG_LINEAR) != 0 {
        strideb *= 2;
    }

    if stridea < 0 {
        rowa += (height as isize - 1) * (-stridea);
    }
    if strideb < 0 {
        rowb += (height as isize - 1) * (-strideb);
    }

    // First shortcut the two colormap case by comparing the image data; if it matches then we expect the colormaps to
    // match, although this is not absolutely necessary for an image match.  If the colormaps fail to match then there
    // is a problem in libpng.
    if formata & formatb & FORMAT_FLAG_COLORMAP != 0 {
        // Only check colormap entries that actually exist;
        let mut in_use = [false; 256];
        let (mut amax, mut bmax) = (0u8, 0u8);
        let mut matched = true;

        let mut ppa = rowa;
        let mut ppb = rowb;

        // Do this the slow way to accumulate the 'in_use' flags, don't break out of the loop until the end; this
        // validates the color-mapped data to ensure all pixels are valid color-map indexes.
        let mut y = 0u32;
        while y < height && matched {
            for x in 0..width as isize {
                let bval = b.buffer[(ppb + x) as usize];
                let aval = a.buffer[(ppa + x) as usize];

                if bval > bmax {
                    bmax = bval;
                }
                if bval != aval {
                    matched = false;
                }
                in_use[aval as usize] = true;
                if aval > amax {
                    amax = aval;
                }
            }

            // Increment with care! (a final unguarded increment could point before the allocated object)
            if y + 1 < height {
                ppa += stridea;
                ppb += strideb;
            }
            y += 1;
        }

        // If the buffers match then the colormaps must too.
        if matched {
            // Do the color-maps match, entry by entry?  Only check the 'in_use' entries.  An error here should be
            // logged as a color-map error.
            let mut result = true; // match by default

            // This is used in logpixel to get the error message correct.
            tr.is_palette = true;

            let a_cm = a.colormap.clone();
            let b_cm = b.colormap.clone();
            for y in 0..256usize {
                if in_use[y] {
                    // The colormap entries should be valid, but because libpng doesn't do any checking at present
                    // the original image may contain invalid pixel values.  These cause an error here (at present)
                    // unless accumulating errors in which case the program just ignores them.
                    if y as u32 >= a.image.colormap_entries {
                        if (a.opts & ACCUMULATE) == 0 {
                            let pindex = format!("{}[{}]", y, a.image.colormap_entries);
                            let name = a.file_name.clone();
                            logerror(a, &name, b": bad pixel index: ", pindex.as_bytes());
                        }
                        result = false;
                    } else if y as u32 >= b.image.colormap_entries {
                        if (b.opts & ACCUMULATE) == 0 {
                            let pindex = format!("{}[{}]", y, b.image.colormap_entries);
                            let name = b.file_name.clone();
                            logerror(b, &name, b": bad pixel index: ", pindex.as_bytes());
                        }
                        result = false;
                    } else {
                        // All the mismatches are logged here; there can only be 256!
                        let pa = &a_cm[y * a_sample..y * a_sample + a_sample];
                        let pb = &b_cm[y * b_sample..y * b_sample + b_sample];
                        if !cmppixel(&mut tr, a, pa, pb, 0, y as u32) {
                            result = false;
                        }
                    }
                }
            }

            // If requested, copy the error values back from the Transform.
            if a.opts & ACCUMULATE != 0 {
                tr.error_ptr.store(tr.error);
                result = true; // force a continue
            }

            return result;
        }
        // else the image buffers don't match pixel-wise so compare sample values instead, but first validate that
        // the pixel indexes are in range (but only if not accumulating, when the error is ignored.)
        else if (a.opts & ACCUMULATE) == 0 {
            // Check the original image first,
            if amax as u32 >= a.image.colormap_entries {
                let pindex = format!("{}[{}]", amax, a.image.colormap_entries as u8);
                let name = a.file_name.clone();
                return logerror(a, &name, b": bad pixel index: ", pindex.as_bytes());
            } else if bmax as u32 >= b.image.colormap_entries {
                let pindex = format!("{}[{}]", bmax, b.image.colormap_entries as u8);
                let name = b.file_name.clone();
                return logerror(b, &name, b": bad pixel index: ", pindex.as_bytes());
            }
        }
    }

    // We can directly compare pixel values without the need to use the read or transform support (i.e. a memory
    // compare) if:
    //
    // 1) The bit depth has not changed.
    // 2) RGB to grayscale has not been done (the reverse is ok; we just compare the three RGB values to the original
    //    grayscale.)
    // 3) An alpha channel has not been removed from an 8-bit format, or the 8-bit alpha value of the pixel was 255
    //    (opaque).
    //
    // If an alpha channel has been *added* then it must have the relevant opaque value (255 or 65535).
    if ((formata ^ formatb) & FORMAT_FLAG_LINEAR)
        | (formata & (formatb ^ FORMAT_FLAG_COLOR) & FORMAT_FLAG_COLOR)
        == 0
    {
        // Was an alpha channel changed?
        let alpha_changed = (formata ^ formatb) & FORMAT_FLAG_ALPHA;

        // Was an alpha channel removed?  (The third test.)  If so the direct comparison is only possible if the input
        // alpha is opaque.
        let removed = (formata & alpha_changed) != 0;

        // Was an alpha channel added?
        let added = (formatb & alpha_changed) != 0;

        // The channels may have been moved between input and output, this finds out how, recording the result in the
        // btoa array, which says where in 'a' to find each channel of 'b'.  If alpha was added then btoa[alpha] ends
        // up as 4 (and is not used.)
        let mut aloc = [0u8; 4];
        let mut bloc = [0u8; 4];
        let _ = component_loc(&mut aloc, formata);
        bchannels = component_loc(&mut bloc, formatb) as i32;

        // Hence the btoa array.
        for i in 0..4 {
            if bloc[i] < 4 {
                btoa[bloc[i] as usize] = aloc[i] as i32; // may be '4' for alpha
            }
        }

        alpha_added = if added { bloc[0] as i32 } else { 4 }; // location of alpha channel in image b / won't match
        alpha_removed = if removed { aloc[0] as i32 } else { 4 }; // location of alpha channel in image a
    } else {
        // Direct compare is not possible, cancel out all the corresponding local variables.
        bchannels = 0;
        alpha_removed = 4;
        alpha_added = 4;
        btoa = [4; 4]; // 4 == not present
    }

    let a_cm = a.colormap.clone();
    let b_cm = b.colormap.clone();

    for y in 0..height {
        let mut ppa = rowa;
        let mut ppb = rowb;

        for x in 0..width {
            let psa: PixRef;
            let psb: PixRef;

            if formata & FORMAT_FLAG_COLORMAP != 0 {
                psa = PixRef {
                    src: &a_cm,
                    off: a_sample * a.buffer[ppa as usize] as usize,
                };
                ppa += 1;
            } else {
                psa = PixRef {
                    src: &a.buffer,
                    off: ppa as usize,
                };
                ppa += a_sample as isize;
            }

            if formatb & FORMAT_FLAG_COLORMAP != 0 {
                psb = PixRef {
                    src: &b_cm,
                    off: b_sample * b.buffer[ppb as usize] as usize,
                };
                ppb += 1;
            } else {
                psb = PixRef {
                    src: &b.buffer,
                    off: ppb as usize,
                };
                ppb += b_sample as isize;
            }

            // Do the fast test if possible.
            if bchannels != 0 {
                // Check each 'b' channel against either the corresponding 'a' channel or the opaque alpha value, as
                // appropriate.  If alpha_removed value is set (not 4) then also do this only if the 'a' alpha channel
                // (alpha_removed) is opaque; only relevant for the 8-bit case.
                if formatb & FORMAT_FLAG_LINEAR != 0 {
                    // 16-bit checks
                    let mut ok = true;
                    for ch in (0..bchannels as usize).rev() {
                        if psa.u16(btoa[ch] as usize) != psb.u16(ch) {
                            ok = false;
                            break;
                        }
                    }
                    if ok && !(alpha_added != 4 && psb.u16(alpha_added as usize) != 65535) {
                        continue; // x loop
                    }
                } else if alpha_removed == 4 || psa.byte(alpha_removed as usize) == 255 {
                    let mut ok = true;
                    for ch in (0..bchannels as usize).rev() {
                        if psa.byte(btoa[ch] as usize) != psb.byte(ch) {
                            ok = false;
                            break;
                        }
                    }
                    if ok && !(alpha_added != 4 && psb.byte(alpha_added as usize) != 255) {
                        continue; // x loop
                    }
                }
            }

            // If we get to here the fast match failed; do the slow match for this pixel.
            let (sa, sb) = (psa.slice(a_sample), psb.slice(b_sample));
            let (sa, sb) = (sa.to_vec(), sb.to_vec());
            if !cmppixel(&mut tr, a, &sa, &sb, x, y) && (a.opts & KEEP_GOING) == 0 {
                return false; // error case
            }
        }

        // Increment with care! (See the previous comment about preventing negative strides from causing undefined
        // behavior.)
        if y + 1 < height {
            rowa += stridea;
            rowb += strideb;
        }
    }

    // If requested, copy the error values back from the Transform.
    if a.opts & ACCUMULATE != 0 {
        tr.error_ptr.store(tr.error);
    }

    true
}

// ---------------------------------------------------------------------------------------------------------------
// Reading and writing
// ---------------------------------------------------------------------------------------------------------------

/// Read the file; how the read gets done depends on which of input_file and input_memory have been set.
// C: pngstest.c:read_file
fn read_file(image: &mut Image, format: u32, background: Option<Color>) -> bool {
    image.image = PngImage::new();
    let name = image.file_name.clone();

    if image.input_memory.is_some() {
        let ok = {
            let mem = image.input_memory.as_deref().unwrap();
            image.image.begin_read_from_memory(mem)
        };
        if !ok {
            return logerror(image, b"memory init: ", &name, b"");
        }
    } else if let Some(f) = image.input_file.clone() {
        if !image.image.begin_read_from_reader(f) {
            return logerror(image, b"stdio init: ", &name, b"");
        }
    } else {
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&name)).to_path_buf();
        if !image.image.begin_read_from_file(&path) {
            return logerror(image, b"file init: ", &name, b"");
        }
    }

    // This must be set after the begin_read call:
    if image.opts & SRGB_16BIT != 0 {
        image.image.flags |= PNG_IMAGE_FLAG_16BIT_sRGB as u32;
    }

    // Have an initialized image with all the data we need plus, maybe, an allocated file (myfile) or buffer
    // (mybuffer) that need to be freed.
    let mut format = format;
    let image_format = image.image.format;

    // Print both original and output formats.
    if image.opts & VERBOSE != 0 {
        let to = if (format & FORMAT_NO_CHANGE) != 0 || image.image.format == format {
            "no change"
        } else {
            format_name(format & FORMAT_MASK)
        };
        let mut line = cat(&[
            &name,
            format!(
                " {} x {} {} -> {}",
                image.image.width,
                image.image.height,
                format_name(image_format & FORMAT_MASK),
                to
            )
            .as_bytes(),
        ]);
        match background {
            Some(b) => line.extend_from_slice(
                format!(" background({},{},{})\n", b.red, b.green, b.blue).as_bytes(),
            ),
            None => line.push(b'\n'),
        }
        out_bytes(&line);
        flush_stdout();
    }

    // 'NO_CHANGE' combined with the color-map flag forces the base format flags to be set on read to ensure that
    // the original representation is not lost in the pass through a colormap format.
    if (format & FORMAT_NO_CHANGE) != 0 {
        if (format & FORMAT_FLAG_COLORMAP) != 0 && (image_format & FORMAT_FLAG_COLORMAP) != 0 {
            format = (image_format & !BASE_FORMATS) | (format & BASE_FORMATS);
        } else {
            format = image_format;
        }
    }

    image.image.format = format;

    image.stride =
        simplified::image_row_stride(&image.image).wrapping_add(image.stride_extra as u32) as isize;
    allocbuffer(image);

    if image.opts & NEGATIVE_STRIDE != 0 {
        image.stride = -image.stride;
    }

    let stride = image.stride as i32;
    let result = image.image.finish_read_with_background(
        background,
        &mut image.buffer[16..],
        stride,
        Some(&mut image.colormap),
    );

    checkbuffer(image, &name);

    if result {
        checkopaque(image)
    } else {
        logerror(image, &name, b": image read failed", b"")
    }
}

/// Reads from a filename, which must be in image->file_name, but uses image->opts to choose the method.  The file is
/// always read in its native format (the one the simplified API suggests).
// C: pngstest.c:read_one_file
fn read_one_file(image: &mut Image) -> bool {
    if (image.opts & USE_FILE) == 0 || (image.opts & USE_STDIO) != 0 {
        // memory or stdio.
        let name = image.file_name.clone();
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&name)).to_path_buf();
        match std::fs::File::open(&path) {
            Ok(mut f) => {
                if image.opts & USE_FILE != 0 {
                    image.input_file = Some(SharedFile(Rc::new(RefCell::new(
                        std::io::BufReader::new(f),
                    ))));
                } else {
                    // memory
                    let cb = f.seek(SeekFrom::End(0));
                    match cb {
                        Ok(cb) => {
                            if cb > 0 {
                                let mut b: Vec<u8> = Vec::new();
                                // malloc((size_t)cb): a directory reports a huge length, which cannot be allocated
                                if b.try_reserve_exact(cb as usize).is_err() {
                                    let e = std::io::Error::from_raw_os_error(12); // ENOMEM
                                    return logclose(image, &e, &name, b": out of memory: ");
                                }
                                let _ = f.seek(SeekFrom::Start(0));
                                match f.read_to_end(&mut b) {
                                    Ok(n) if n as u64 == cb => image.input_memory = Some(b),
                                    Ok(_) => {
                                        let e = std::io::Error::from_raw_os_error(0);
                                        return logclose(image, &e, &name, b": read failed: ");
                                    }
                                    Err(e) => {
                                        return logclose(image, &e, &name, b": read failed: ")
                                    }
                                }
                            } else if cb == 0 {
                                // errno is not set by a successful fseek/ftell: glibc reports "Success"
                                let e = std::io::Error::from_raw_os_error(0);
                                return logclose(image, &e, &name, b": zero length: ");
                            }
                        }
                        Err(e) => return logclose(image, &e, &name, b": seek failed: "),
                    }
                }
            }
            Err(e) => {
                let es = strerror(&e);
                return logerror(image, &name, b": open failed: ", es.as_bytes());
            }
        }
    }

    read_file(image, FORMAT_NO_CHANGE, None)
}

/// `tmpfile()`: an unlinked read/write file in the temporary directory.
fn tmpfile() -> std::io::Result<std::fs::File> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    loop {
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("pngstest-tmp-{}-{}", std::process::id(), n));
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(f) => {
                let _ = std::fs::remove_file(&p);
                return Ok(f);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// `PNG_IMAGE_PNG_SIZE_MAX(image)` (64-bit `png_alloc_size_t` arithmetic)
// C: png.h:PNG_IMAGE_PNG_SIZE_MAX
fn png_image_png_size_max(image: &PngImage) -> u64 {
    let data_size = simplified::image_data_size(image) as u64;
    let b = data_size;
    let compressed = b + ((b + 7) >> 3) + ((b + 63) >> 6) + 11; // PNG_ZLIB_MAX_SIZE
    let image_size = compressed;
    let mut fixed: u32 = 8 + 25 + 16 + 44 + 12;
    if image.format & FORMAT_FLAG_COLORMAP != 0 {
        fixed = fixed.wrapping_add(12 + 3 * image.colormap_entries);
        if image.format & FORMAT_FLAG_ALPHA != 0 {
            fixed = fixed.wrapping_add(12 + image.colormap_entries);
        }
    }
    fixed = fixed.wrapping_add(12);
    (fixed as u64) + 12 * (image_size / PNG_ZBUF_SIZE as u64) + image_size
}

/// A by-value copy of a `png_image` (no library state attached).
fn clone_png_image(i: &PngImage) -> PngImage {
    PngImage {
        version: i.version,
        width: i.width,
        height: i.height,
        format: i.format,
        flags: i.flags,
        colormap_entries: i.colormap_entries,
        warning_or_error: i.warning_or_error,
        message: i.message,
        ..PngImage::default()
    }
}

// C: pngstest.c:write_one_file
fn write_one_file(output: &mut Image, image: &mut Image, convert_to_8bit: bool) -> bool {
    let conv = convert_to_8bit as i32;
    if image.opts & FAST_WRITE != 0 {
        image.image.flags |= PNG_IMAGE_FLAG_FAST as u32;
    }
    let stride = image.stride as i32;

    if image.opts & USE_STDIO != 0 {
        match tmpfile() {
            Ok(mut f) => {
                let ok = image.image.write_to_stdio_c(
                    Some(&mut f),
                    conv,
                    Some(&image.buffer[16..]),
                    stride,
                    Some(&image.colormap),
                ) != 0;
                if ok {
                    match f.flush() {
                        Ok(()) => {
                            let mut br = std::io::BufReader::new(f);
                            let _ = br.seek(SeekFrom::Start(0)); // rewind
                            initimage(
                                output,
                                image.opts,
                                Rc::new(b"tmpfile".to_vec()),
                                image.stride_extra,
                            );
                            output.input_file = Some(SharedFile(Rc::new(RefCell::new(br))));
                            if !checkopaque(image) {
                                return false;
                            }
                        }
                        Err(e) => return logclose(image, &e, b"tmpfile", b": flush: "),
                    }
                } else {
                    drop(f);
                    return logerror(image, b"tmpfile", b": write failed", b"");
                }
            }
            Err(e) => {
                let es = strerror(&e);
                return logerror(image, b"tmpfile", b": open: ", es.as_bytes());
            }
        }
    } else if image.opts & USE_FILE != 0 {
        let counter = with_g(|g| {
            g.counter = g.counter.wrapping_add(1);
            g.counter
        });
        let name = with_g(|g| cat(&[&g.tmpf, format!("{}.png", counter).as_bytes()]));
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&name)).to_path_buf();

        if image.image.write_to_file_c(
            Some(&path),
            conv,
            Some(&image.buffer[16..]),
            stride,
            Some(&image.colormap),
        ) != 0
        {
            initimage(
                output,
                image.opts,
                Rc::new(name.clone()),
                image.stride_extra,
            );
            // Afterwards, or freeimage will delete it!
            output.tmpfile_name = name;

            if !checkopaque(image) {
                return false;
            }
        } else {
            return logerror(image, &name, b": write failed", b"");
        }
    } else {
        // use memory
        let mut size: usize = 0;

        if image.image.write_to_memory_c(
            None,
            Some(&mut size),
            conv,
            Some(&image.buffer[16..]),
            stride,
            Some(&image.colormap),
        ) != 0
        {
            // This is non-fatal but ignoring it was causing serious problems in the macro to be ignored:
            if size as u64 > png_image_png_size_max(&image.image) {
                return logerror(image, b"memory", b": PNG_IMAGE_SIZE_MAX wrong", b"");
            }

            initimage(
                output,
                image.opts,
                Rc::new(b"memory".to_vec()),
                image.stride_extra,
            );
            // fallible allocation (C: malloc may fail)
            let mut mem: Vec<u8> = Vec::new();
            #[allow(clippy::slow_vector_initialization)]
            let reserved = mem.try_reserve_exact(size).is_ok();
            if reserved {
                mem.resize(size, 0u8);
                let mut nbytes = size;

                if image.image.write_to_memory_c(
                    Some(&mut mem),
                    Some(&mut nbytes),
                    conv,
                    Some(&image.buffer[16..]),
                    stride,
                    Some(&image.colormap),
                ) != 0
                {
                    // This is also non-fatal but it safes safer to error out anyway:
                    if size != nbytes {
                        return logerror(image, b"memory", b": memory size wrong", b"");
                    }
                    mem.truncate(nbytes);
                    output.input_memory = Some(mem);
                } else {
                    return logerror(image, b"memory", b": write failed", b"");
                }
            } else {
                return logerror(image, b"memory", b": out of memory", b"");
            }
        } else {
            return logerror(image, b"memory", b": get size:", b"");
        }
    }

    // 'output' has an initialized temporary image, read this back in and compare this against the original: there
    // should be no change since the original format was written unmodified unless 'convert_to_8bit' was specified.
    // However, if the original image was color-mapped, a simple read will zap the linear, color and maybe alpha
    // flags, this will cause spurious failures under some circumstances.
    if read_file(output, image.image.format | FORMAT_NO_CHANGE, None) {
        let mut original_format = image.image.format;

        if convert_to_8bit {
            original_format &= !FORMAT_FLAG_LINEAR;
        }

        if (output.image.format & BASE_FORMATS) != (original_format & BASE_FORMATS) {
            let (n1, n2) = (image.file_name.clone(), output.file_name.clone());
            return logerror(image, &n1, b": format changed on read: ", &n2);
        }

        compare_two_images(image, output, false, None)
    } else {
        let n = output.tmpfile_name.clone();
        logerror(output, &n, b": read of new file failed", b"")
    }
}

// C: pngstest.c:testimage
fn testimage(image: &mut Image, opts: u32, pf: &FormatList) -> bool {
    // Copy the original data, stealing it from 'image'
    checkopaque(image);
    let mut copy = Image {
        image: clone_png_image(&image.image),
        opts,
        file_name: image.file_name.clone(),
        stride_extra: image.stride_extra,
        input_file: image.input_file.take(),
        input_memory: image.input_memory.take(),
        buffer: Vec::new(),
        stride: image.stride,
        bufsize: 0,
        allocsize: 0,
        tmpfile_name: std::mem::take(&mut image.tmpfile_name),
        colormap: image.colormap.clone(),
    };

    let mut result = true;
    {
        let mut output = newimage();

        // Use the low bit of 'counter' to indicate whether or not to do alpha removal with a background color or by
        // composting onto the image; this step gets skipped if it isn't relevant
        let mut counter: u32 = 0;
        while counter < 2 * FORMAT_COUNT {
            if pf.isset(counter >> 1) {
                let format = counter >> 1;
                let mut background: Option<Color> = None;

                // If there is a format change that removes the alpha channel then the background is relevant.  If
                // the output is 8-bit color-mapped then a background color *must* be provided, otherwise there are
                // two tests to do - one with a color, the other with NULL.  The NULL test happens second.
                if (counter & 1) == 0 {
                    if (format & FORMAT_FLAG_ALPHA) == 0
                        && (image.image.format & FORMAT_FLAG_ALPHA) != 0
                    {
                        // Alpha/transparency will be removed, the background is relevant: make it a color the first
                        // time
                        background = Some(random_color());

                        // BUT if the output is to a color-mapped 8-bit format then the background must always be a
                        // color, so increment 'counter' to skip the NULL test.
                        if (format & FORMAT_FLAG_COLORMAP) != 0
                            && (format & FORMAT_FLAG_LINEAR) == 0
                        {
                            counter += 1;
                        }
                    } else {
                        // Otherwise an alpha channel is not being eliminated, just leave background NULL and skip
                        // the (counter & 1) NULL test.
                        counter += 1;
                    }
                }
                // else just use NULL for background

                resetimage(&mut copy);
                copy.opts = opts; // in case read_file needs to change it

                result = read_file(&mut copy, format, background);
                if !result {
                    break;
                }

                // Make sure the file just read matches the original file.
                result = compare_two_images(image, &mut copy, false, background);
                if !result {
                    break;
                }

                // Write the *copy* just made to a new file to make sure the write side works ok.  Check the
                // conversion to sRGB if the copy is linear.
                output.opts = opts;
                result = write_one_file(&mut output, &mut copy, false);
                if !result {
                    break;
                }

                // Validate against the original too; the background is needed here as well so that
                // compare_two_images knows what color was used.
                result = compare_two_images(image, &mut output, false, background);
                if !result {
                    break;
                }

                if (format & FORMAT_FLAG_LINEAR) != 0 && (format & FORMAT_FLAG_COLORMAP) == 0 {
                    // 'output' is linear, convert to the corresponding sRGB format.
                    output.opts = opts;
                    result = write_one_file(&mut output, &mut copy, true);
                    if !result {
                        break;
                    }

                    // This may involve a conversion via linear; in the ideal world this would round-trip correctly,
                    // but libpng 1.5.7 is not the ideal world so allow a drift (error_via_linear).
                    //
                    // 'image' has an alpha channel but 'output' does not then there will a strip-alpha-channel
                    // operation (because 'output' is linear), handle this by composing on black when doing the
                    // comparison.
                    result = compare_two_images(image, &mut output, true, background);
                    if !result {
                        break;
                    }
                }
            }
            counter += 1;
        }

        freeimage(&mut output);
    }

    freeimage(&mut copy);
    result
}

// C: pngstest.c:test_one_file
fn test_one_file(
    file_name: &[u8],
    formats: &FormatList,
    opts: u32,
    stride_extra: i32,
    log_pass: bool,
) -> bool {
    if opts & NO_RESEED == 0 {
        reseed(); // ensure that the random numbers don't depend on file order
    }
    let mut image = newimage();
    initimage(&mut image, opts, Rc::new(file_name.to_vec()), stride_extra);
    let mut result = read_one_file(&mut image);
    if result {
        result = testimage(&mut image, opts, formats);
    }
    freeimage(&mut image);

    // Ensure that stderr is flushed into any log file (unbuffered here)

    if log_pass {
        if result {
            out!("PASS:");
        } else {
            out!("FAIL:");
        }
        print_opts(opts);
        out_bytes(&cat(&[b" ", file_name, b"\n"]));
        // stdout may not be line-buffered if it is piped to a file, so:
        flush_stdout();
    } else if !result {
        exit(1);
    }

    result
}

/// `getchar()`: -1 at EOF.
fn getchar() -> i32 {
    let mut b = [0u8; 1];
    loop {
        match std::io::stdin().lock().read(&mut b) {
            Ok(0) => return -1,
            Ok(_) => return b[0] as i32,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return -1,
        }
    }
}

fn main() {
    let argv: Vec<Vec<u8>> = std::env::args_os().map(|a| a.into_vec()).collect();
    let argc = argv.len();
    let argv0: Vec<u8> = argv.first().cloned().unwrap_or_default();
    let mut opts: u32 = FAST_WRITE | STRICT;
    let mut formats = FormatList::new();
    let mut touch: Option<Vec<u8>> = None;
    let mut log_pass = false;
    let mut redundant = false;
    let mut stride_extra: i32 = 0;
    let mut retval = 0;
    // `static char buffer[4096]` of the '-' file list reader
    let mut buffer = [0u8; 4096];

    init_srgb_to_d();
    reseed(); // initialize random number seeds

    let mut c = 1usize;
    while c < argc {
        let arg: &[u8] = &argv[c];

        if arg == b"--log" {
            log_pass = true;
        } else if arg == b"--fresh" {
            with_g(|g| {
                g.gpc_error = [[[0; 4]; 16]; 16];
                g.gpc_error_via_linear = [[[0; 4]; 4]; 16];
            });
        } else if arg == b"--file" {
            opts |= USE_FILE;
        } else if arg == b"--memory" {
            opts &= !USE_FILE;
        } else if arg == b"--stdio" {
            opts |= USE_STDIO;
        } else if arg == b"--name" {
            opts &= !USE_STDIO;
        } else if arg == b"--verbose" {
            opts |= VERBOSE;
        } else if arg == b"--quiet" {
            opts &= !VERBOSE;
        } else if arg == b"--preserve" {
            opts |= KEEP_TMPFILES;
        } else if arg == b"--nopreserve" {
            opts &= !KEEP_TMPFILES;
        } else if arg == b"--keep-going" {
            opts |= KEEP_GOING;
        } else if arg == b"--fast" {
            opts |= FAST_WRITE;
        } else if arg == b"--slow" {
            opts &= !FAST_WRITE;
        } else if arg == b"--accumulate" {
            opts |= ACCUMULATE;
        } else if arg == b"--redundant" {
            redundant = true;
        } else if arg == b"--stop" {
            opts &= !KEEP_GOING;
        } else if arg == b"--strict" {
            opts |= STRICT;
        } else if arg == b"--nostrict" {
            opts &= !STRICT;
        } else if arg == b"--sRGB-16bit" {
            opts |= SRGB_16BIT;
        } else if arg == b"--linear-16bit" {
            opts &= !SRGB_16BIT;
        } else if arg == b"--noreseed" {
            opts |= NO_RESEED;
        } else if arg == b"--fault-gbg-warning" {
            opts |= GBG_ERROR;
        } else if arg == b"--negative-stride" {
            opts |= NEGATIVE_STRIDE;
        } else if arg == b"--stride-extra" {
            if c + 1 < argc {
                c += 1;
                let (val, ep) = strtoul(&argv[c], 0);
                if ep > 0 && ep == argv[c].len() && val <= 65535 {
                    stride_extra = val as i32;
                } else {
                    flush_stdout();
                    err_bytes(&cat(&[
                        &argv0,
                        b": bad argument for --stride-extra: ",
                        &argv[c],
                        b"\n",
                    ]));
                    exit(99);
                }
            } else {
                flush_stdout();
                err_bytes(&cat(&[&argv0, b": missing argument for --stride-extra\n"]));
                exit(99);
            }
        } else if arg == b"--tmpfile" {
            if c + 1 < argc {
                c += 1;
                if argv[c].len() >= 23 {
                    flush_stdout();
                    err_bytes(&cat(&[
                        &argv0,
                        b": ",
                        &argv[c],
                        b" is too long for a temp file prefix\n",
                    ]));
                    exit(99);
                }
                // Safe: checked above
                let t = argv[c].clone();
                with_g(|g| g.tmpf = t);
            } else {
                flush_stdout();
                err_bytes(&cat(&[
                    &argv0,
                    b": ",
                    arg,
                    b" requires a temporary file prefix\n",
                ]));
                exit(99);
            }
        } else if arg == b"--touch" {
            if c + 1 < argc {
                c += 1;
                touch = Some(argv[c].clone());
            } else {
                flush_stdout();
                err_bytes(&cat(&[
                    &argv0,
                    b": ",
                    arg,
                    b" requires a file name argument\n",
                ]));
                exit(99);
            }
        } else if arg.first() == Some(&b'+') {
            let format = formatof(&arg[1..]);
            if format > FORMAT_COUNT {
                exit(99);
            }
            formats.set(format);
        } else if arg.first() == Some(&b'-')
            && arg.get(1).is_some_and(|&b| b != 0)
            && (arg.get(1) != Some(&b'0') || arg.get(2).is_some_and(|&b| b != 0))
        {
            flush_stdout();
            err_bytes(&cat(&[&argv0, b": unknown option: ", arg, b"\n"]));
            exit(99);
        } else {
            if formats.is_initial() {
                formats.default_set(redundant);
            }

            if arg.first() == Some(&b'-') {
                let term: i32 = if arg.get(1) == Some(&b'0') {
                    0
                } else {
                    b'\n' as i32
                };
                let mut ich: u32 = 0;

                // Loop reading files, use a static buffer to simplify this and just stop if the name gets to long.
                loop {
                    let ch = getchar();

                    // Don't allow '\0' in file names, and terminate with '\n' or, for -0, just '\0' (use -print0 to
                    // find to make this work!)
                    if ch == -1 || ch == term || ch == 0 {
                        buffer[ich as usize] = 0;

                        if ich > 0 {
                            let name = buffer[..ich as usize].to_vec();
                            if !test_one_file(&name, &formats, opts, stride_extra, log_pass) {
                                retval = 1;
                            }
                        }

                        if ch == -1 {
                            break;
                        }

                        ich = 0;
                        ich = ich.wrapping_sub(1); // so that the increment below sets it to 0 again
                    } else {
                        buffer[ich as usize] = ch as u8;
                    }
                    ich = ich.wrapping_add(1);
                    if ich >= buffer.len() as u32 {
                        break;
                    }
                }

                if ich != 0 {
                    buffer[32] = 0;
                    buffer[4095] = 0;
                    let first =
                        &buffer[..buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len())];
                    let tail_start = 4096 - 32;
                    let tail = &buffer[tail_start
                        ..buffer[tail_start..]
                            .iter()
                            .position(|&b| b == 0)
                            .map_or(4096, |p| tail_start + p)];
                    err_bytes(&cat(&[first, b"...", tail, b": file name too long\n"]));
                    exit(99);
                }
            } else if !test_one_file(arg, &formats, opts, stride_extra, log_pass) {
                retval = 1;
            }
        }
        c += 1;
    }

    if opts & ACCUMULATE != 0 {
        out!("/* contrib/libtests/pngstest-errors.h\n");
        out!(" *\n");
        out!(" * BUILT USING:{}", PNG_HEADER_VERSION_STRING);
        out!(" *\n");
        out!(" * This code is released under the libpng license.\n");
        out!(" * For conditions of distribution and use, see the disclaimer\n");
        out!(" * and license in png.h\n");
        out!(" *\n");
        out!(" * THIS IS A MACHINE GENERATED FILE: do not edit it directly!\n");
        out!(" * Instead run:\n");
        out!(" *\n");
        out!(" *    pngstest --accumulate\n");
        out!(" *\n");
        out!(" * on as many PNG files as possible; at least PNGSuite and\n");
        out!(" * contrib/libtests/testpngs.\n");
        out!(" */\n");

        let (e1, e2, e3) =
            with_g(|g| (g.gpc_error, g.gpc_error_via_linear, g.gpc_error_to_colormap));

        out!("static png_uint_16 gpc_error[16/*in*/][16/*out*/][4/*a*/] =\n");
        out!("{{\n");
        for inn in 0..16usize {
            out!(" {{ /* input: {} */\n ", format_name(inn as u32));
            for o in 0..16usize {
                out!(" {{");
                for alpha in 0..4usize {
                    out!(" {}", e1[inn][o][alpha]);
                    if alpha < 3 {
                        out!(",");
                    }
                }
                out!(" }}");
                if o < 15 {
                    out!(",");
                    if o % 4 == 3 {
                        out!("\n ");
                    }
                }
            }
            out!("\n }}");
            if inn < 15 {
                out!(",");
            } else {
                out!("\n");
            }
        }
        out!("}};\n");

        out!("static png_uint_16 gpc_error_via_linear[16][4/*out*/][4] =\n");
        out!("{{\n");
        for inn in 0..16usize {
            out!(" {{ /* input: {} */\n ", format_name(inn as u32));
            for o in 0..4usize {
                out!(" {{");
                for alpha in 0..4usize {
                    out!(" {}", e2[inn][o][alpha]);
                    if alpha < 3 {
                        out!(",");
                    }
                }
                out!(" }}");
                if o < 3 {
                    out!(",");
                }
            }
            out!("\n }}");
            if inn < 15 {
                out!(",");
            } else {
                out!("\n");
            }
        }
        out!("}};\n");

        out!("static png_uint_16 gpc_error_to_colormap[8/*i*/][8/*o*/][4] =\n");
        out!("{{\n");
        for inn in 0..8usize {
            out!(" {{ /* input: {} */\n ", format_name(inn as u32));
            for o in 0..8usize {
                out!(" {{");
                for alpha in 0..4usize {
                    out!(" {}", e3[inn][o][alpha]);
                    if alpha < 3 {
                        out!(",");
                    }
                }
                out!(" }}");
                if o < 7 {
                    out!(",");
                    if o % 4 == 3 {
                        out!("\n ");
                    }
                }
            }
            out!("\n }}");
            if inn < 7 {
                out!(",");
            } else {
                out!("\n");
            }
        }
        out!("}};\n");
        out!("/* END MACHINE GENERATED */\n");
    }

    if retval == 0 {
        if let Some(touch) = touch {
            let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&touch)).to_path_buf();
            match std::fs::File::create(&path) {
                Ok(mut f) => {
                    if f.write_all(b"PNG simple API tests succeeded\n")
                        .and_then(|_| f.flush())
                        .is_err()
                    {
                        flush_stdout();
                        err_bytes(&cat(&[&touch, b": write failed\n"]));
                        exit(99);
                    }
                }
                Err(_) => {
                    flush_stdout();
                    err_bytes(&cat(&[&touch, b": open failed\n"]));
                    exit(99);
                }
            }
        }
    }

    exit(retval);
}
