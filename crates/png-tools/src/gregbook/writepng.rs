//! Port of `contrib/gregbook/writepng.c`: the PNG writer library used by `wpng` (progressive row-by-row writing for
//! non-interlaced images, whole-image writing for interlaced ones).
// C: contrib/gregbook/writepng.c

use super::{eprint, zlib_ver};
use crate::cfile::{COut, COutWriter};
use rs_libpng::png::get_libpng_ver;
use rs_libpng::*;

pub const TEXT_TITLE: i32 = 0x01;
pub const TEXT_AUTHOR: i32 = 0x02;
pub const TEXT_DESC: i32 = 0x04;
pub const TEXT_COPY: i32 = 0x08;
pub const TEXT_EMAIL: i32 = 0x10;
pub const TEXT_URL: i32 = 0x20;

pub const TEXT_TITLE_OFFSET: usize = 0;
pub const TEXT_AUTHOR_OFFSET: usize = 72;
pub const TEXT_COPY_OFFSET: usize = 2 * 72;
pub const TEXT_EMAIL_OFFSET: usize = 3 * 72;
pub const TEXT_URL_OFFSET: usize = 4 * 72;
pub const TEXT_DESC_OFFSET: usize = 5 * 72;

/// `mainprog_info` of writepng.h (the `jmp_buf` has no counterpart; `infile` and the `row_pointers` array are owned
/// by the main program).
#[derive(Default)]
pub struct MainProgInfo {
    pub gamma: f64,
    pub width: i64,
    pub height: i64,
    pub modtime: i64,
    /// consumed by `init` (libpng owns the stream until the structs are destroyed)
    pub outfile: Option<COut>,
    png_ptr: Option<Box<Png>>,
    info_ptr: Option<Box<Info>>,
    /// one row (progressive writing) or the whole image (`rowbytes` per row, interlaced writing)
    pub image_data: Vec<u8>,
    pub rowbytes: usize,
    pub title: Vec<u8>,
    pub author: Vec<u8>,
    pub desc: Vec<u8>,
    pub copyright: Vec<u8>,
    pub email: Vec<u8>,
    pub url: Vec<u8>,
    /// command-line-filter flag, not PNG row filter!
    pub filter: bool,
    pub pnmtype: i32,
    pub sample_depth: i32,
    pub interlaced: bool,
    pub have_bg: bool,
    pub have_time: bool,
    pub have_text: i32,
    pub bg_red: u8,
    pub bg_green: u8,
    pub bg_blue: u8,
}

// C: writepng.c:writepng_version_info
pub fn writepng_version_info() {
    let lib = get_libpng_ver();
    eprint(&format!(
        "   Compiled with libpng {lib}; using libpng {lib}.\n"
    ));
    eprint(&format!(
        "   Compiled with zlib {z}; using zlib {z}.\n",
        z = zlib_ver()
    ));
}

impl MainProgInfo {
    pub fn new() -> MainProgInfo {
        MainProgInfo::default()
    }

    /// `writepng_init`: 0 for success, 2 for libpng problem, 4 for out of memory, 11 for unexpected pnmtype.
    // C: writepng.c:writepng_init
    pub fn init(&mut self) -> i32 {
        let error_fn: ErrorFn = Box::new(|_png, msg| {
            // writepng_error_handler
            super::eprint_msg("writepng libpng error: ", msg);
            Some(1)
        });
        // (libpng's default warning handler is reproduced so that it honours a closed stderr, see `close_stderr`)
        let warn_fn: WarnFn = Box::new(|_png, msg| {
            super::eprint_msg("libpng warning: ", msg);
            None
        });
        let mut png =
            match Png::create_write_struct(get_libpng_ver(), 1, Some(error_fn), Some(warn_fn)) {
                Some(p) => p,
                None => return 4,
            };
        let mut info = match png.create_info_struct() {
            Some(i) => i,
            None => return 4,
        };

        // png_init_io (png_ptr, mainprog_ptr->outfile)
        if let Some(out) = self.outfile.take() {
            png.init_io_write(Box::new(COutWriter(out)));
        }

        let r = (|| -> Result<i32> {
            png.set_compression_level(rs_zlib::Z_BEST_COMPRESSION);

            let color_type = match self.pnmtype {
                5 => PNG_COLOR_TYPE_GRAY as i32,
                6 => PNG_COLOR_TYPE_RGB as i32,
                8 => PNG_COLOR_TYPE_RGB_ALPHA as i32,
                _ => return Ok(11),
            };
            let interlace_type = if self.interlaced {
                PNG_INTERLACE_ADAM7
            } else {
                PNG_INTERLACE_NONE
            };

            png.set_IHDR(
                &mut info,
                self.width as u32,
                self.height as u32,
                self.sample_depth,
                color_type,
                interlace_type,
                PNG_COMPRESSION_TYPE_DEFAULT as i32,
                PNG_FILTER_TYPE_DEFAULT as i32,
            )?;

            if self.gamma > 0.0 {
                png.set_gAMA(&mut info, self.gamma)?;
            }

            if self.have_bg {
                // we know it's RGBA, not gray+alpha
                let background = Color16 {
                    red: self.bg_red as u16,
                    green: self.bg_green as u16,
                    blue: self.bg_blue as u16,
                    ..Default::default()
                };
                png.set_bKGD(&mut info, &background);
            }

            if self.have_time {
                let mut modtime = Time::default();
                rs_libpng::write::convert_from_time_t(&mut modtime, self.modtime);
                png.set_tIME(&mut info, &modtime);
            }

            if self.have_text != 0 {
                let mut text: Vec<Text> = Vec::new();
                let mut add = |key: &str, val: &[u8]| {
                    text.push(Text {
                        compression: PNG_TEXT_COMPRESSION_NONE,
                        key: key.as_bytes().to_vec(),
                        text: Some(val.to_vec()),
                        text_length: val.len(),
                        itxt_length: 0,
                        lang: None,
                        lang_key: None,
                    });
                };
                if self.have_text & TEXT_TITLE != 0 {
                    add("Title", &self.title);
                }
                if self.have_text & TEXT_AUTHOR != 0 {
                    add("Author", &self.author);
                }
                if self.have_text & TEXT_DESC != 0 {
                    add("Description", &self.desc);
                }
                if self.have_text & TEXT_COPY != 0 {
                    add("Copyright", &self.copyright);
                }
                if self.have_text & TEXT_EMAIL != 0 {
                    add("E-mail", &self.email);
                }
                if self.have_text & TEXT_URL != 0 {
                    add("URL", &self.url);
                }
                png.set_text(&mut info, &text)?;
            }

            // write all chunks up to (but not including) first IDAT
            png.write_info(&mut info)?;

            // pack low-bit-depth pixels into bytes
            png.set_packing();
            Ok(0)
        })();
        match r {
            Ok(0) => {
                self.png_ptr = Some(png);
                self.info_ptr = Some(info);
                0
            }
            Ok(rc) => rc, // 11: png_destroy_write_struct
            Err(_) => 2,
        }
    }

    /// `writepng_encode_image`: 0 for success, 2 for libpng (longjmp) problem.
    // C: writepng.c:writepng_encode_image
    pub fn encode_image(&mut self) -> i32 {
        let (png, info) = match (self.png_ptr.as_mut(), self.info_ptr.as_mut()) {
            (Some(p), Some(i)) => (p, i),
            _ => return 2,
        };
        let rb = self.rowbytes.max(1);
        let r = (|| -> Result<()> {
            let rows: Vec<&[u8]> = self
                .image_data
                .chunks(rb)
                .take(self.height.max(0) as usize)
                .collect();
            png.write_image(&rows)?;
            // since that's it, we also close out the end of the PNG file now
            png.write_end(None)?;
            Ok(())
        })();
        let _ = info;
        match r {
            Ok(()) => 0,
            Err(_) => {
                self.png_ptr = None;
                self.info_ptr = None;
                2
            }
        }
    }

    /// `writepng_encode_row`: 0 if succeeds, 2 if libpng problem (NON-interlaced only).
    // C: writepng.c:writepng_encode_row
    pub fn encode_row(&mut self) -> i32 {
        let png = match self.png_ptr.as_mut() {
            Some(p) => p,
            None => return 2,
        };
        match png.write_row(&self.image_data) {
            Ok(()) => 0,
            Err(_) => {
                self.png_ptr = None;
                self.info_ptr = None;
                2
            }
        }
    }

    /// `writepng_encode_finish`: 0 if succeeds, 2 if libpng problem (NON-interlaced!).
    // C: writepng.c:writepng_encode_finish
    pub fn encode_finish(&mut self) -> i32 {
        let png = match self.png_ptr.as_mut() {
            Some(p) => p,
            None => return 2,
        };
        match png.write_end(None) {
            Ok(()) => 0,
            Err(_) => {
                self.png_ptr = None;
                self.info_ptr = None;
                2
            }
        }
    }

    /// `writepng_cleanup`
    // C: writepng.c:writepng_cleanup
    pub fn cleanup(&mut self) {
        if let (Some(png), Some(mut info)) = (self.png_ptr.take(), self.info_ptr.take()) {
            png.destroy_write_struct(Some(&mut info));
        }
        self.png_ptr = None;
        self.info_ptr = None;
    }
}
