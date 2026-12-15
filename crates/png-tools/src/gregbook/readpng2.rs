//! Port of `contrib/gregbook/readpng2.c`: the progressive PNG reader library used by `rpng2-x` / `rpng2-win`
//! (a web-browser-like decoder: data is pushed in arbitrary pieces, rows are combined into the main program's image
//! buffer as they arrive). The main program's three callbacks become the [`MainProgCallbacks`] trait.
// C: contrib/gregbook/readpng2.c

use super::{eprint, zlib_ver};
use rs_libpng::png::get_libpng_ver;
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

/// The data part of `mainprog_info` (the function pointers are the [`MainProgCallbacks`] trait object; the
/// `jmp_buf` has no Rust counterpart).
#[derive(Default, Clone)]
pub struct MainProg {
    pub display_exponent: f64,
    pub width: u64,
    pub height: u64,
    /// The main program allocates this in `init` (`rowbytes * height` bytes) and `readpng2` combines rows into it.
    pub image_data: Vec<u8>,
    pub passes: i32,
    pub pass: i32,
    pub rowbytes: i32,
    pub channels: i32,
    pub need_bgcolor: bool,
    pub state: i32,
    pub bg_red: u8,
    pub bg_green: u8,
    pub bg_blue: u8,
}

/// `mainprog_init`, `mainprog_display_row`, `mainprog_finish_display`.
pub trait MainProgCallbacks {
    fn init(&mut self, m: &mut MainProg);
    fn display_row(&mut self, m: &mut MainProg, row_num: u64);
    fn finish_display(&mut self, m: &mut MainProg);
}

/// `readpng2_*` state: the `png_ptr` / `info_ptr` stored in `mainprog_info` plus the shared main-program data.
pub struct Readpng2 {
    png_ptr: Option<Box<Png>>,
    info_ptr: Option<Box<Info>>,
    pub main: Rc<RefCell<MainProg>>,
}

// C: readpng2.c:readpng2_version_info
pub fn readpng2_version_info() {
    let lib = get_libpng_ver();
    eprint(&format!(
        "   Compiled with libpng {lib}; using libpng {lib}\n"
    ));
    eprint(&format!(
        "   and with zlib {z}; using zlib {z}.\n",
        z = zlib_ver()
    ));
}

/// `readpng2_check_sig`
// C: readpng2.c:readpng2_check_sig
pub fn readpng2_check_sig(sig: &[u8]) -> bool {
    rs_libpng::png::sig_cmp(sig, 0, sig.len()) == 0
}

impl Readpng2 {
    /// `readpng2_init`: returns the state and rc (0 for success, 2 for libpng problem, 4 for out of memory).
    ///
    /// NOTE: as shipped, readpng2.c calls `png_set_keep_unknown_chunks (png_ptr, -1 /* PNG_HANDLE_CHUNK_NEVER */,
    /// NULL, -1)`: `-1` is not a valid `keep` value (`PNG_HANDLE_CHUNK_NEVER` is 1), libpng raises the application
    /// error "png_set_keep_unknown_chunks: invalid keep" and this function therefore *always* returns 2 (exactly like
    /// the C). [`Readpng2::init_intended`] passes the intended value so that the decoder itself can be exercised.
    // C: readpng2.c:readpng2_init
    pub fn init(
        main: Rc<RefCell<MainProg>>,
        cb: Rc<RefCell<dyn MainProgCallbacks>>,
    ) -> (Readpng2, i32) {
        Readpng2::init_with_keep(main, cb, -1)
    }

    /// [`Readpng2::init`] with the evidently intended `PNG_HANDLE_CHUNK_NEVER` (1) instead of `-1`.
    pub fn init_intended(
        main: Rc<RefCell<MainProg>>,
        cb: Rc<RefCell<dyn MainProgCallbacks>>,
    ) -> (Readpng2, i32) {
        Readpng2::init_with_keep(main, cb, PNG_HANDLE_CHUNK_NEVER)
    }

    fn init_with_keep(
        main: Rc<RefCell<MainProg>>,
        cb: Rc<RefCell<dyn MainProgCallbacks>>,
        never_keep: i32,
    ) -> (Readpng2, i32) {
        let mut this = Readpng2 {
            png_ptr: None,
            info_ptr: None,
            main: main.clone(),
        };

        let error_fn: ErrorFn = Box::new(|_png, msg| {
            // readpng2_error_handler: print, then longjmp back to readpng2_decode_data / readpng2_init
            super::eprint_msg("readpng2 libpng error: ", msg);
            Some(1)
        });
        let warn_fn: WarnFn = Box::new(|_png, msg| {
            super::eprint_msg("readpng2 libpng warning: ", msg);
            None
        });
        let mut png =
            match Png::create_read_struct(get_libpng_ver(), 1, Some(error_fn), Some(warn_fn)) {
                Some(p) => p,
                None => return (this, 4),
            };
        let info = match png.create_info_struct() {
            Some(i) => i,
            None => return (this, 4),
        };

        // prepare the reader to ignore all recognized chunks whose data won't be used, i.e., all chunks
        // recognized by libpng except for IHDR, PLTE, IDAT, IEND, tRNS, bKGD, gAMA, and sRGB
        let chunks_to_process: [u8; 15] = [
            98, 75, 71, 68, 0, // bKGD
            103, 65, 77, 65, 0, // gAMA
            115, 82, 71, 66, 0, // sRGB
        ];
        let r = (|| -> Result<()> {
            png.set_keep_unknown_chunks(never_keep, None, -1)?;
            png.set_keep_unknown_chunks(
                0,
                Some(&chunks_to_process),
                (chunks_to_process.len() / 5) as i32,
            )?;
            Ok(())
        })();
        if r.is_err() {
            return (this, 2);
        }

        // set up our callback functions for progressive decoding
        let m_info = main.clone();
        let cb_info = cb.clone();
        let info_fn: ProgInfoFn =
            Box::new(move |png, info| readpng2_info_callback(png, info, &m_info, &cb_info));
        let m_row = main.clone();
        let cb_row = cb.clone();
        let row_fn: ProgRowFn = Box::new(move |png, new_row, row_num, pass| {
            readpng2_row_callback(png, new_row, row_num, pass, &m_row, &cb_row)
        });
        let cb_end = cb;
        let m_end = main;
        let end_fn: ProgInfoFn = Box::new(move |_png, _info| {
            // readpng2_end_callback: let the main program flush its display
            let mut m = m_end.borrow_mut();
            cb_end.borrow_mut().finish_display(&mut m);
            Ok(())
        });
        png.set_progressive_read_fn(1, Some(info_fn), Some(row_fn), Some(end_fn));

        this.png_ptr = Some(png);
        this.info_ptr = Some(info);
        (this, 0)
    }

    /// `readpng2_decode_data`: 0 for success, 2 for a libpng (longjmp) problem (the structs are destroyed).
    // C: readpng2.c:readpng2_decode_data
    pub fn decode_data(&mut self, rawbuf: &[u8]) -> i32 {
        let (png, info) = match (self.png_ptr.as_mut(), self.info_ptr.as_mut()) {
            (Some(p), Some(i)) => (p, i),
            _ => return 2,
        };
        match png.process_data(info, rawbuf) {
            Ok(()) => 0,
            Err(_) => {
                self.png_ptr = None;
                self.info_ptr = None;
                2
            }
        }
    }

    /// `readpng2_cleanup`
    // C: readpng2.c:readpng2_cleanup
    pub fn cleanup(&mut self) {
        self.png_ptr = None;
        self.info_ptr = None;
    }

    /// True while the libpng structures exist (`png_ptr != NULL` in `mainprog_info`).
    pub fn is_active(&self) -> bool {
        self.png_ptr.is_some()
    }
}

// C: readpng2.c:readpng2_info_callback
fn readpng2_info_callback(
    png: &mut Png,
    info: &mut Info,
    main: &Rc<RefCell<MainProg>>,
    cb: &Rc<RefCell<dyn MainProgCallbacks>>,
) -> Result<()> {
    let mut m = main.borrow_mut();
    let ihdr = png.get_IHDR(info)?;
    let (color_type, bit_depth) = (ihdr.color_type, ihdr.bit_depth);
    m.width = ihdr.width as u64;
    m.height = ihdr.height as u64;

    // since we know we've read all of the PNG file's "header" (i.e., up to IDAT), we can check for a background color
    if m.need_bgcolor {
        if let Some(bg) = png.get_bKGD(info).copied() {
            if bit_depth == 16 {
                m.bg_red = (bg.red >> 8) as u8;
                m.bg_green = (bg.green >> 8) as u8;
                m.bg_blue = (bg.blue >> 8) as u8;
            } else if color_type == PNG_COLOR_TYPE_GRAY as i32 && bit_depth < 8 {
                let v: u8 = if bit_depth == 1 {
                    if bg.gray != 0 {
                        255
                    } else {
                        0
                    }
                } else if bit_depth == 2 {
                    ((255 / 3) * bg.gray as u32) as u8
                } else {
                    ((255 / 15) * bg.gray as u32) as u8
                };
                m.bg_red = v;
                m.bg_green = v;
                m.bg_blue = v;
            } else {
                m.bg_red = bg.red as u8;
                m.bg_green = bg.green as u8;
                m.bg_blue = bg.blue as u8;
            }
        }
    }

    // as before, let libpng expand palette images to RGB, low-bit-depth grayscale images to 8 bits, transparency
    // chunks to full alpha channel; strip 16-bit-per-sample images to 8 bits per sample; and convert grayscale
    // to RGB[A]
    if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
        png.set_expand()?;
    }
    if color_type == PNG_COLOR_TYPE_GRAY as i32 && bit_depth < 8 {
        png.set_expand()?;
    }
    if png.get_valid(info, PNG_INFO_tRNS) != 0 {
        png.set_expand()?;
    }
    if bit_depth == 16 {
        png.set_scale_16()?;
    }
    if color_type == PNG_COLOR_TYPE_GRAY as i32 || color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32 {
        png.set_gray_to_rgb()?;
    }

    // unlabelled images (no gAMA chunk) are treated as existing in the sRGB color space (file gamma 0.45455)
    match png.get_gAMA(info) {
        Some(gamma) => png.set_gamma(m.display_exponent, gamma)?,
        None => png.set_gamma(m.display_exponent, 0.45455)?,
    }

    // we'll let libpng expand interlaced images, too
    m.passes = png.set_interlace_handling();

    // all transformations have been registered; now update info_ptr data and then get rowbytes and channels
    png.read_update_info(info)?;
    m.rowbytes = png.get_rowbytes(info) as i32;
    m.channels = png.get_channels(info) as i32;

    // Call the main program to allocate memory for the image buffer and initialize windows and whatnot.
    cb.borrow_mut().init(&mut m);
    Ok(())
}

// C: readpng2.c:readpng2_row_callback
fn readpng2_row_callback(
    png: &mut Png,
    new_row: Option<&mut [u8]>,
    row_num: u32,
    pass: i32,
    main: &Rc<RefCell<MainProg>>,
    cb: &Rc<RefCell<dyn MainProgCallbacks>>,
) -> Result<()> {
    // first check whether the row differs from the previous pass; if not, nothing to combine or display
    let new_row = match new_row {
        Some(r) => r,
        None => return Ok(()),
    };
    let mut m = main.borrow_mut();
    m.pass = pass;

    // have libpng either combine the new row data with the existing row data from previous passes (if interlaced)
    // or else just copy the new row into the main program's image buffer
    let rb = m.rowbytes.max(0) as usize;
    let start = (row_num as usize).saturating_mul(rb);
    if let Some(old) = start
        .checked_add(rb)
        .and_then(|end| m.image_data.get_mut(start..end))
    {
        png.progressive_combine_row(old, Some(&*new_row))?;
    }

    // finally, call the display routine in the main program with the number of the row we just updated
    cb.borrow_mut().display_row(&mut m, row_num as u64);
    Ok(())
}
