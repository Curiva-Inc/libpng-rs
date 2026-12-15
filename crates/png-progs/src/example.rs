//! Rust port of libpng's `example.c` (the annotated usage example).
//!
//! `example.c` is wrapped in `#if 0`: it is a template with undefined variables and mutually exclusive `#ifdef`
//! alternatives (`open_file`/`no_open_file`, `streams`, `hilevel`, `entire`/`single`/`sparkle`, ...), and its first
//! part is a complete little program (the simplified-API `main`). This module ports both:
//!
//! * [`simple_main`] is that `main` (read any PNG as RGBA, write it out), verbatim;
//! * [`check_if_png`], [`read_png`] / [`read_png_file`] (both "prototypes"), the progressive reader
//!   ([`ProgressiveReader`]: `initialize_png_reader`, `process_data`, the three callbacks) and [`write_png`] are the
//!   template functions with every alternative selectable at run time (see [`ReadMethod`] and [`WriteMethod`]) and
//!   the transforms the template lists selectable by one flag character each (see [`apply_transforms`]).
//!
//! Where the template says "if we have a user-defined screen gamma", "our own palette" or leaves a variable
//! undefined, the concrete choice is documented next to the code and identical in the C reference used by the tests
//! (`tests/c/example_template.c`).
// C: example.c

use crate::exutil::{path_of, try_alloc};
use rs_libpng::png::{sig_cmp, PNG_LIBPNG_VER_STRING};
use rs_libpng::simplified::{image_size, Image};
use rs_libpng::*;
use std::cell::RefCell;
use std::fs::File;
use std::io::Read;
use std::rc::Rc;

/// `OK` / `ERROR` of the template.
pub const OK: i32 = 0;
pub const ERROR: i32 = 1;

/// The template's `return ERROR`: the libpng message (if any) has already been printed by the default handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExampleError;

pub const PNG_BYTES_TO_CHECK: usize = 4;

const PNG_BACKGROUND_GAMMA_FILE: i32 = 2;

/// The simplified-API `main` of example.c (argc == 3 form); returns the process exit status (0, 1, or 2 for usage).
// C: example.c:main
pub fn simple_main(argv: &[Vec<u8>]) -> i32 {
    if argv.len() == 3 {
        // The control structure used by libpng; initialize it (memset 0 + version).
        let mut image = Image::new();

        // The first argument is the file to read:
        if image.begin_read_from_file(&path_of(&argv[1])) {
            // Set the format in which to read the PNG file; a simple sRGB format with a non-associated alpha channel.
            image.format = PNG_FORMAT_RGBA as u32;

            // Now allocate enough memory to hold the image in this format.
            let buffer = try_alloc(image_size(&image) as usize);

            // If enough memory was available, read the image in the desired format, then write the result out.
            match buffer {
                Some(mut buffer) => {
                    if image.finish_read(&mut buffer, 0, None)
                        && image.write_to_file(&path_of(&argv[2]), false, &buffer, 0, None)
                    {
                        // The image has been written successfully.
                        return 0;
                    }
                }
                None => image.free(),
            }
        }

        // Something went wrong reading or writing the image.  libpng stores a textual message in the png_image.
        crate::exutil::err_parts(&[b"pngtopng: error: ", image.message_bytes(), b"\n"]);
        return 1;
    }

    crate::err!("pngtopng: usage: pngtopng input-file output-file\n");
    2
}

/// `check_if_png`: open the file, read the first [`PNG_BYTES_TO_CHECK`] bytes and compare them with the signature.
/// Returns the open file (also when it is not a PNG, like the C `*fp`) and the result.
// C: example.c:check_if_png
pub fn check_if_png(file_name: &[u8]) -> (Option<File>, bool) {
    let mut fp = match File::open(path_of(file_name)) {
        Ok(f) => f,
        Err(_) => return (None, false),
    };

    // Read in some of the signature bytes.
    let mut buf = [0u8; PNG_BYTES_TO_CHECK];
    let mut got = 0;
    while got < PNG_BYTES_TO_CHECK {
        match fp.read(&mut buf[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    if got != PNG_BYTES_TO_CHECK {
        return (Some(fp), false);
    }

    // Compare the first PNG_BYTES_TO_CHECK bytes of the signature.
    (Some(fp), sig_cmp(&buf, 0, PNG_BYTES_TO_CHECK) == 0)
}

/// What `read_png` returns to the caller instead of leaving the data in locals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadImage {
    pub width: u32,
    pub height: u32,
    pub bit_depth: i32,
    pub color_type: i32,
    pub interlace_type: i32,
    pub channels: i32,
    pub rowbytes: usize,
    pub valid: u32,
    pub rows: Vec<Vec<u8>>,
}

/// The alternatives of the template's read section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMethod {
    /// `hilevel`: `png_read_png` with `PNG_TRANSFORM_*` bits derived from the flags.
    HiLevel,
    /// `entire`: `png_read_image`.
    Entire,
    /// `single`: `png_read_rows(.., 1)` per row, per pass.
    Single,
    /// `no_sparkle`: `png_read_rows(NULL, &row_pointers[y], n)` ("rectangle" effect), `n` rows at a time.
    Rect(u32),
    /// `sparkle`: `png_read_rows(&row_pointers[y], NULL, n)`.
    Sparkle(u32),
}

impl ReadMethod {
    pub fn parse(s: &str) -> Option<ReadMethod> {
        Some(match s {
            "hilevel" => ReadMethod::HiLevel,
            "entire" => ReadMethod::Entire,
            "single" => ReadMethod::Single,
            "rect" => ReadMethod::Rect(3),
            "sparkle" => ReadMethod::Sparkle(3),
            _ => return None,
        })
    }
}

fn has(xf: &str, c: char) -> bool {
    xf.contains(c)
}

/// The transforms of the template's read section, in the template's order, each switched on by one flag character
/// (and, where the template has an `if`, by the same condition on the file's header/chunks):
///
/// `s` scale_16 · `S` strip_16 · `a` strip_alpha · `p` packing · `w` packswap · `P` palette_to_rgb (palette files) ·
/// `g` expand_gray_1_2_4_to_8 (gray < 8 bit) · `t` tRNS_to_alpha (tRNS present) · `b` background (the file's bKGD, else
/// the fixed `my_background` 200/100/50/gray 120) · `G` gamma (screen gamma 2.2; file gamma from sRGB / gAMA / 0.45455) ·
/// `q` quantize the file palette to 32 colours (colour files with a PLTE) · `i` invert_mono · `h` shift (sBIT present) ·
/// `r` bgr (colour files) · `A` swap_alpha · `W` swap · `f` filler 0xffff after.
// C: example.c:read_png (the "hard way" section)
pub fn apply_transforms(
    png: &mut Png,
    info: &Info,
    xf: &str,
    color_type: i32,
    bit_depth: i32,
) -> Result<()> {
    // Strip 16 bits/color files down to 8 bits/color.
    if has(xf, 's') {
        png.set_scale_16()?;
    }
    if has(xf, 'S') {
        png.set_strip_16()?;
    }

    // Strip alpha bytes from the input data without combining with the background (not recommended).
    if has(xf, 'a') {
        png.set_strip_alpha()?;
    }

    // Extract multiple pixels with bit depths of 1, 2 or 4 from a single byte into separate bytes.
    if has(xf, 'p') {
        png.set_packing();
    }

    // Change the order of packed pixels to least significant bit first.
    if has(xf, 'w') {
        png.set_packswap();
    }

    // Expand paletted colors into true RGB triplets.
    if has(xf, 'P') && color_type == PNG_COLOR_TYPE_PALETTE as i32 {
        png.set_palette_to_rgb()?;
    }

    // Expand grayscale images to the full 8 bits from 1, 2 or 4 bits/pixel.
    if has(xf, 'g') && color_type == PNG_COLOR_TYPE_GRAY as i32 && bit_depth < 8 {
        png.set_expand_gray_1_2_4_to_8()?;
    }

    // Expand paletted or RGB images with transparency to full alpha channels.
    if has(xf, 't') && png.get_valid(info, PNG_INFO_tRNS) != 0 {
        png.set_tRNS_to_alpha()?;
    }

    // Set the background color to draw transparent and alpha images over.
    if has(xf, 'b') {
        let my_background = Color16 {
            index: 0,
            red: 200,
            green: 100,
            blue: 50,
            gray: 120,
        };
        match png.get_bKGD(info) {
            Some(image_background) => {
                png.set_background(Some(image_background), PNG_BACKGROUND_GAMMA_FILE, 1, 1.0)?
            }
            None => {
                png.set_background(Some(&my_background), PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0)?
            }
        }
    }

    // Tell libpng to handle the gamma conversion for you.
    if has(xf, 'G') {
        let screen_gamma = 2.2;
        if png.get_sRGB(info).is_some() {
            png.set_gamma(screen_gamma, PNG_DEFAULT_sRGB as f64)?;
        } else {
            match png.get_gAMA(info) {
                Some(image_gamma) => png.set_gamma(screen_gamma, image_gamma)?,
                None => png.set_gamma(screen_gamma, 0.45455)?,
            }
        }
    }

    // Quantize RGB files down to 8-bit palette, or reduce palettes to the number of colors available on your screen.
    // DEVIATION: a copy of the palette is quantized (a slice it may modify; the C reference does the same).
    if has(xf, 'q') && (color_type & PNG_COLOR_MASK_COLOR as i32) != 0 {
        if let Some((palette, num_palette)) = png.get_PLTE(info) {
            let mut copy = vec![Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
            let n = (num_palette.max(0) as usize)
                .min(palette.len())
                .min(copy.len());
            copy[..n].copy_from_slice(&palette[..n]);
            let histogram = png.get_hIST(info);
            png.set_quantize(&mut copy, num_palette, 32, histogram, 0)?;
        }
    }

    // Invert monochrome files to have 0 as white and 1 as black.
    if has(xf, 'i') {
        png.set_invert_mono();
    }

    // Shift the pixel values from the range [0,255] or [0,65535] to the original range.
    if has(xf, 'h') && png.get_valid(info, PNG_INFO_sBIT) != 0 {
        let sig_bit_p = png.get_sBIT(info);
        png.set_shift(sig_bit_p)?;
    }

    // Flip the RGB pixels to BGR (or RGBA to BGRA).
    if has(xf, 'r') && (color_type & PNG_COLOR_MASK_COLOR as i32) != 0 {
        png.set_bgr();
    }

    // Swap the RGBA or GA data to ARGB or AG (or BGRA to ABGR).
    if has(xf, 'A') {
        png.set_swap_alpha();
    }

    // Swap bytes of 16-bit files to least significant byte first.
    if has(xf, 'W') {
        png.set_swap();
    }

    // Add filler (or alpha) byte (before/after each RGB triplet).
    if has(xf, 'f') {
        png.set_filler(0xffff, PNG_FILLER_AFTER)?;
    }
    Ok(())
}

/// The `PNG_TRANSFORM_*` bits the `hilevel` read uses for a flag string.
pub fn hilevel_read_transforms(xf: &str) -> i32 {
    let mut t = PNG_TRANSFORM_IDENTITY;
    for (c, bit) in [
        ('s', PNG_TRANSFORM_SCALE_16),
        ('S', PNG_TRANSFORM_STRIP_16),
        ('a', PNG_TRANSFORM_STRIP_ALPHA),
        ('p', PNG_TRANSFORM_PACKING),
        ('w', PNG_TRANSFORM_PACKSWAP),
        ('i', PNG_TRANSFORM_INVERT_MONO),
        ('h', PNG_TRANSFORM_SHIFT),
        ('r', PNG_TRANSFORM_BGR),
        ('A', PNG_TRANSFORM_SWAP_ALPHA),
        ('W', PNG_TRANSFORM_SWAP_ENDIAN),
    ] {
        if has(xf, c) {
            t |= bit;
        }
    }
    if has(xf, 'P') || has(xf, 'g') || has(xf, 't') {
        t |= PNG_TRANSFORM_EXPAND;
    }
    t
}

/// The dump the drivers write for a read image: one header line, then the rows back to back.
pub fn dump_bytes(im: &ReadImage) -> Vec<u8> {
    let mut buf = format!(
        "{} {} {} {} {} {} {} valid={}\n",
        im.width,
        im.height,
        im.bit_depth,
        im.color_type,
        im.interlace_type,
        im.channels,
        im.rowbytes,
        im.valid
    )
    .into_bytes();
    for r in &im.rows {
        buf.extend_from_slice(r);
    }
    buf
}

pub(crate) fn capture(png: &Png, info: &Info, rows: &[Vec<u8>]) -> ReadImage {
    let rowbytes = png.get_rowbytes(info);
    let height = png.get_image_height(info);
    let mut out = Vec::with_capacity(rows.len());
    for r in rows.iter().take(height as usize) {
        let mut v = r.clone();
        v.resize(rowbytes, 0);
        v.truncate(rowbytes);
        out.push(v);
    }
    ReadImage {
        width: png.get_image_width(info),
        height,
        bit_depth: png.get_bit_depth(info) as i32,
        color_type: png.get_color_type(info) as i32,
        interlace_type: png.get_interlace_type(info) as i32,
        channels: png.get_channels(info) as i32,
        rowbytes,
        valid: png.get_valid(info, 0xffff_ffff),
        rows: out,
    }
}

// The body between `setjmp(png_jmpbuf(png_ptr)) == 0` and the error branch.
fn read_png_body(
    png: &mut Png,
    info: &mut Info,
    fp: File,
    sig_read: i32,
    method: ReadMethod,
    xf: &str,
) -> Result<ReadImage> {
    // Set up the input control if you are using standard C streams.
    png.init_io_read(Box::new(fp));

    // If we have already read some of the signature
    png.set_sig_bytes(sig_read)?;

    if method == ReadMethod::HiLevel {
        // Read the entire image (including pixels) into the info structure with this call:
        png.read_png(info, hilevel_read_transforms(xf))?;
        let rows: Vec<Vec<u8>> = png.get_rows(info).map(|r| r.to_vec()).unwrap_or_default();
        return Ok(capture(png, info, &rows));
    }

    // The call to png_read_info() gives us all of the information from the PNG file before the first IDAT.
    png.read_info(info)?;
    let ihdr = png.get_IHDR(info)?;
    let (height, bit_depth, color_type) = (ihdr.height, ihdr.bit_depth, ihdr.color_type);

    apply_transforms(png, info, xf, color_type, bit_depth)?;

    // Turn on interlace handling.  REQUIRED if you are not using png_read_image().
    let number_passes = png.set_interlace_handling();

    // Optional call to gamma correct and add the background to the palette and update info structure.
    png.read_update_info(info)?;

    // Allocate the memory to hold the image using the fields of info_ptr (zeroed: png_calloc, see the C reference).
    let rowbytes = png.get_rowbytes(info);
    let mut row_pointers: Vec<Vec<u8>> = Vec::new();
    for _ in 0..height {
        row_pointers.push(png.malloc(rowbytes)?);
    }

    // Now it's time to read the image.
    match method {
        ReadMethod::Entire => {
            let mut refs: Vec<&mut [u8]> =
                row_pointers.iter_mut().map(|r| r.as_mut_slice()).collect();
            png.read_image(&mut refs)?;
        }
        _ => {
            for _pass in 0..number_passes {
                match method {
                    ReadMethod::Single => {
                        for row in row_pointers.iter_mut() {
                            let mut one = [row.as_mut_slice()];
                            png.read_rows(Some(&mut one), None, 1)?;
                        }
                    }
                    ReadMethod::Rect(n) | ReadMethod::Sparkle(n) => {
                        let mut y = 0u32;
                        while y < height {
                            let cnt = (height - y).min(n);
                            let slice = &mut row_pointers[y as usize..(y + cnt) as usize];
                            let mut refs: Vec<&mut [u8]> =
                                slice.iter_mut().map(|r| r.as_mut_slice()).collect();
                            if matches!(method, ReadMethod::Sparkle(_)) {
                                png.read_rows(Some(&mut refs), None, cnt)?;
                            } else {
                                png.read_rows(None, Some(&mut refs), cnt)?;
                            }
                            y += n;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Read rest of file, and get additional chunks in info_ptr.  REQUIRED.
    png.read_end(Some(info))?;

    Ok(capture(png, info, &row_pointers))
}

/// `read_png`, prototype 2: the file is already open and `sig_read` signature bytes have been consumed.
// C: example.c:read_png
pub fn read_png(
    fp: File,
    sig_read: i32,
    method: ReadMethod,
    xf: &str,
) -> std::result::Result<ReadImage, ExampleError> {
    // Create and initialize the png_struct with the default error handlers. REQUIRED.
    let mut png = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => return Err(ExampleError),
    };

    // Allocate/initialize the memory for image information.  REQUIRED.
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            Png::destroy_read_struct(png, None, None);
            return Err(ExampleError);
        }
    };

    // The setjmp(png_jmpbuf(png_ptr)) branch is the Err arm: free everything, close the file (dropped with `fp`).
    let r = read_png_body(&mut png, &mut info, fp, sig_read, method, xf);

    // Clean up after the read, and free any memory allocated.  REQUIRED.
    Png::destroy_read_struct(png, Some(info), None);
    r.map_err(|_| ExampleError)
}

/// `read_png`, prototype 1: we open the file ourselves.
// C: example.c:read_png (open_file)
pub fn read_png_file(
    file_name: &[u8],
    method: ReadMethod,
    xf: &str,
) -> std::result::Result<ReadImage, ExampleError> {
    match File::open(path_of(file_name)) {
        Ok(fp) => read_png(fp, 0, method, xf),
        Err(_) => Err(ExampleError),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Progressive reading
// ---------------------------------------------------------------------------------------------------------------

/// `stream_data`: what the callbacks share with the application.
#[derive(Default)]
pub struct StreamData {
    pub rows: Vec<Vec<u8>>,
    pub height: u32,
    pub rowbytes: usize,
    pub xf: String,
    pub finished: bool,
}

/// The progressive reader of the template (`initialize_png_reader` + `process_data` + callbacks).
pub struct ProgressiveReader {
    png: Option<Box<Png>>,
    info: Option<Box<Info>>,
    pub data: Rc<RefCell<StreamData>>,
}

impl ProgressiveReader {
    /// `initialize_png_reader`; `xf` selects the transforms applied in the info callback.
    // C: example.c:initialize_png_reader
    pub fn new(xf: &str) -> std::result::Result<ProgressiveReader, ExampleError> {
        let data = Rc::new(RefCell::new(StreamData {
            xf: xf.to_string(),
            ..Default::default()
        }));

        let mut png = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
            Some(p) => p,
            None => return Err(ExampleError),
        };
        let info = match png.create_info_struct() {
            Some(i) => i,
            None => {
                Png::destroy_read_struct(png, None, None);
                return Err(ExampleError);
            }
        };

        // info_callback
        let d1 = data.clone();
        let info_cb: ProgInfoFn = Box::new(move |png: &mut Png, info: &mut Info| -> Result<()> {
            // Do any setup here, including setting any of the transformations; you must call png_read_update_info.
            let ihdr = png.get_IHDR(info)?;
            let xf = d1.borrow().xf.clone();
            apply_transforms(png, info, &xf, ihdr.color_type, ihdr.bit_depth)?;
            let _ = png.set_interlace_handling();
            png.read_update_info(info)?;

            let mut st = d1.borrow_mut();
            st.height = ihdr.height;
            st.rowbytes = png.get_rowbytes(info);
            st.rows = (0..ihdr.height)
                .map(|_| vec![0u8; st.rowbytes + 1])
                .collect();
            Ok(())
        });

        // row_callback
        let d2 = data.clone();
        let row_cb: ProgRowFn = Box::new(
            move |png: &mut Png,
                  new_row: Option<&mut [u8]>,
                  row_num: u32,
                  _pass: i32|
                  -> Result<()> {
                // Get pointer to corresponding row in our PNG read buffer.
                let mut st = d2.borrow_mut();
                if let Some(old_row) = st.rows.get_mut(row_num as usize) {
                    png.progressive_combine_row(old_row, new_row.as_deref())?;
                }
                Ok(())
            },
        );

        // end_callback
        let d3 = data.clone();
        let end_cb: ProgInfoFn = Box::new(move |_png: &mut Png, _info: &mut Info| -> Result<()> {
            d3.borrow_mut().finished = true;
            Ok(())
        });

        png.set_progressive_read_fn(0, Some(info_cb), Some(row_cb), Some(end_cb));

        Ok(ProgressiveReader {
            png: Some(png),
            info: Some(info),
            data,
        })
    }

    /// `process_data`: give chunks of data as they arrive. On a libpng error everything is destroyed.
    // C: example.c:process_data
    pub fn process_data(&mut self, buffer: &[u8]) -> std::result::Result<(), ExampleError> {
        let (png, info) = match (self.png.as_mut(), self.info.as_mut()) {
            (Some(p), Some(i)) => (p, i),
            _ => return Err(ExampleError),
        };
        if png.process_data(info, buffer).is_err() {
            // Free the png_ptr and info_ptr memory on error.
            if let Some(p) = self.png.take() {
                Png::destroy_read_struct(p, self.info.take(), None);
            }
            return Err(ExampleError);
        }
        Ok(())
    }

    /// The final state as the driver dumps it (`valid` carries bit 31 = the end callback ran).
    pub fn snapshot(&self) -> Option<ReadImage> {
        let (png, info) = (self.png.as_ref()?, self.info.as_ref()?);
        let st = self.data.borrow();
        let mut im = capture(png, info, &st.rows);
        if st.rows.is_empty() {
            im.height = 0;
            im.rows.clear();
        }
        if st.finished {
            im.valid |= 0x8000_0000;
        }
        Some(im)
    }

    pub fn finish(mut self) {
        if let Some(p) = self.png.take() {
            Png::destroy_read_struct(p, self.info.take(), None);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// write_png
// ---------------------------------------------------------------------------------------------------------------

/// The alternatives of the template's write section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMethod {
    /// `hilevel`: `png_set_rows` + `png_write_png`.
    HiLevel,
    /// `entire`: `png_write_image`.
    Entire,
    /// `png_write_rows` with `n` rows at a time (per pass).
    Rows(u32),
}

impl WriteMethod {
    pub fn parse(s: &str) -> Option<WriteMethod> {
        Some(match s {
            "hilevel" => WriteMethod::HiLevel,
            "entire" => WriteMethod::Entire,
            "rows1" => WriteMethod::Rows(1),
            "rows3" => WriteMethod::Rows(3),
            _ => return None,
        })
    }
}

/// The image `write_png` writes (the template's "... other image information ..."): a deterministic test pattern.
#[derive(Debug, Clone, Copy)]
pub struct WriteSpec {
    pub width: u32,
    pub height: u32,
    pub bit_depth: i32,
    pub color_type: i32,
    pub interlacing: bool,
    pub method: WriteMethod,
}

fn write_png_body(
    png: &mut Png,
    info: &mut Info,
    fp: File,
    spec: &WriteSpec,
    xf: &str,
) -> Result<()> {
    let (width, height) = (spec.width, spec.height);
    let (bit_depth, color_type) = (spec.bit_depth, spec.color_type);

    // Set up the output control if you are using standard C streams.
    png.init_io_write(Box::new(fp));

    // The pixel data: "image" is a one-dimensional array of bytes; row k, byte j = (k*131 + j*17 + 7) & 0xff.
    let stride = (width as usize).wrapping_mul(8).wrapping_add(16);
    let total = (stride as u128) * (height as u128);
    // Guard against integer overflow.
    if total > crate::exutil::MAX_ALLOC as u128 {
        return Err(png.error("Image data buffer would be too large"));
    }
    let mut row_pointers: Vec<Vec<u8>> = Vec::with_capacity(height as usize);
    for k in 0..height as usize {
        row_pointers.push(
            (0..stride)
                .map(|j| ((k.wrapping_mul(131) + j * 17 + 7) & 0xff) as u8)
                .collect(),
        );
    }

    // Set the image information here.
    png.set_IHDR(
        info,
        width,
        height,
        bit_depth,
        color_type,
        if spec.interlacing {
            PNG_INTERLACE_ADAM7
        } else {
            PNG_INTERLACE_NONE
        },
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;

    // Set the palette if there is one.  REQUIRED for indexed-color images.
    if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
        let n = 1i32 << bit_depth.min(8);
        let mut palette = vec![Color::default(); PNG_MAX_PALETTE_LENGTH as usize];
        for (i, c) in palette.iter_mut().enumerate().take(n as usize) {
            c.red = (i * 3) as u8;
            c.green = (i * 5) as u8;
            c.blue = (i * 7) as u8;
        }
        png.set_PLTE(info, &palette, n)?;
    }

    // Optional significant bit (sBIT) chunk: one bit less than the depth (at least 1).
    let mut sig_bit = Color8::default();
    {
        let mut d = if bit_depth > 1 { bit_depth - 1 } else { 1 };
        if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
            let pd = bit_depth.min(8);
            d = if pd > 1 { pd - 1 } else { 1 };
        }
        if color_type & PNG_COLOR_MASK_COLOR as i32 != 0 {
            sig_bit.red = d as u8;
            sig_bit.green = d as u8;
            sig_bit.blue = d as u8;
        } else {
            sig_bit.gray = d as u8;
        }
        if color_type & PNG_COLOR_MASK_ALPHA as i32 != 0 {
            sig_bit.alpha = d as u8;
        }
        png.set_sBIT(info, &sig_bit);
    }

    // Optional gamma chunk.
    png.set_gAMA(info, 0.45455)?;

    // Optionally write comments into the image.
    let text = |comp: i32, key: &[u8], t: &[u8]| Text {
        compression: comp,
        key: key.to_vec(),
        text: Some(t.to_vec()),
        text_length: 0,
        itxt_length: 0,
        lang: None,
        lang_key: None,
    };
    let texts = [
        text(PNG_TEXT_COMPRESSION_NONE, b"Title", b"Mona Lisa"),
        text(PNG_TEXT_COMPRESSION_NONE, b"Author", b"Leonardo DaVinci"),
        text(PNG_TEXT_COMPRESSION_zTXt, b"Description", b"<long text>"),
    ];
    png.set_text(info, &texts)?;

    if spec.method == WriteMethod::HiLevel {
        // This is the easy way: all the image info lives in the structure.
        let mut t = PNG_TRANSFORM_IDENTITY;
        for (c, bit) in [
            ('i', PNG_TRANSFORM_INVERT_MONO),
            ('h', PNG_TRANSFORM_SHIFT),
            ('p', PNG_TRANSFORM_PACKING),
            ('A', PNG_TRANSFORM_SWAP_ALPHA),
            ('f', PNG_TRANSFORM_STRIP_FILLER_BEFORE),
            ('r', PNG_TRANSFORM_BGR),
            ('W', PNG_TRANSFORM_SWAP_ENDIAN),
            ('w', PNG_TRANSFORM_PACKSWAP),
        ] {
            if has(xf, c) {
                t |= bit;
            }
        }
        png.set_rows(info, Some(row_pointers));
        png.write_png(info, t)?;
    } else {
        // This is the hard way. Write the file header information.  REQUIRED.
        png.write_info(info)?;

        // Set up the transformations you want.
        if has(xf, 'i') {
            png.set_invert_mono();
        }
        if has(xf, 'h') {
            png.set_shift(Some(&sig_bit))?;
        }
        if has(xf, 'p') {
            png.set_packing();
        }
        if has(xf, 'A') {
            png.set_swap_alpha();
        }
        if has(xf, 'f') {
            png.set_filler(0, PNG_FILLER_BEFORE)?;
        }
        if has(xf, 'r') {
            png.set_bgr();
        }
        if has(xf, 'W') {
            png.set_swap();
        }
        if has(xf, 'w') {
            png.set_packswap();
        }

        // Turn on interlace handling if you are not using png_write_image().
        let number_passes = if spec.interlacing {
            png.set_interlace_handling()
        } else {
            1
        };

        match spec.method {
            WriteMethod::Entire => {
                let refs: Vec<&[u8]> = row_pointers.iter().map(|r| r.as_slice()).collect();
                png.write_image(&refs)?;
            }
            WriteMethod::Rows(n) => {
                for _pass in 0..number_passes {
                    let mut y = 0usize;
                    while y < height as usize {
                        let cnt = (height as usize - y).min(n as usize);
                        let refs: Vec<&[u8]> = row_pointers[y..y + cnt]
                            .iter()
                            .map(|r| r.as_slice())
                            .collect();
                        png.write_rows(&refs)?;
                        y += n as usize;
                    }
                }
            }
            WriteMethod::HiLevel => {}
        }

        // It is REQUIRED to call this to finish writing the rest of the file.
        png.write_end(Some(info))?;
    }
    Ok(())
}

/// `write_png(file_name, ...)`: write the test pattern described by `spec` (transform flags in `xf`: `i` invert_mono,
/// `h` shift, `p` packing, `A` swap_alpha, `f` filler-before, `r` bgr, `W` swap, `w` packswap).
// C: example.c:write_png
pub fn write_png(
    file_name: &[u8],
    spec: &WriteSpec,
    xf: &str,
) -> std::result::Result<(), ExampleError> {
    // Open the file
    let fp = match File::create(path_of(file_name)) {
        Ok(f) => f,
        Err(_) => return Err(ExampleError),
    };

    // Create and initialize the png_struct with the default error handlers.  REQUIRED.
    let mut png = match Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => return Err(ExampleError),
    };

    // Allocate/initialize the image information data.  REQUIRED.
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            png.destroy_write_struct(None);
            return Err(ExampleError);
        }
    };

    let r = write_png_body(&mut png, &mut info, fp, spec, xf);

    // Clean up after the write, and free any allocated memory (this also closes the file).
    png.destroy_write_struct(Some(&mut info));
    r.map_err(|_| ExampleError)
}
