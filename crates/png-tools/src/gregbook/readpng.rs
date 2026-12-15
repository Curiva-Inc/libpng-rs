//! Port of `contrib/gregbook/readpng.c`: the basic PNG reader library used by `rpng-x` / `rpng-win`
//! (the C keeps its state in file-scope globals; here it is the [`ReadPng`] struct).
//!
//! NOTE: the shipped C file does not compile (`readpng_get_image` has an unterminated `fprintf (...,` call before its
//! `return NULL;`); the port implements the evident intent, and the differential test compiles the C with that one
//! parenthesis repaired.
// C: contrib/gregbook/readpng.c

use super::{eprint, zlib_ver};
use rs_libpng::png::get_libpng_ver;
use rs_libpng::*;
use std::io::Read;

/// `readpng_init` results.
pub const READPNG_OK: i32 = 0;
pub const READPNG_BAD_SIG: i32 = 1;
pub const READPNG_BAD_IHDR: i32 = 2;
pub const READPNG_NO_MEM: i32 = 4;

/// The globals of readpng.c.
#[derive(Default)]
pub struct ReadPng {
    png_ptr: Option<Box<Png>>,
    info_ptr: Option<Box<Info>>,
    pub width: u32,
    pub height: u32,
    pub bit_depth: i32,
    pub color_type: i32,
    /// `image_data` (kept after `get_image` until `cleanup`)
    pub image_data: Option<Vec<u8>>,
}

/// What `readpng_get_image` returns.
pub struct ImageData {
    pub pixels: Vec<u8>,
    pub channels: i32,
    pub rowbytes: u64,
}

// C: readpng.c:readpng_version_info
pub fn readpng_version_info() {
    let lib = get_libpng_ver();
    eprint(&format!(
        "   Compiled with libpng {lib}; using libpng {lib}.\n"
    ));
    eprint(&format!(
        "   Compiled with zlib {z}; using zlib {z}.\n",
        z = zlib_ver()
    ));
}

impl ReadPng {
    pub fn new() -> ReadPng {
        ReadPng::default()
    }

    /// `readpng_init`: returns `(rc, width, height)`; rc = 0 for success, 1 for bad sig, 2 for bad IHDR, 4 for no mem.
    // C: readpng.c:readpng_init
    pub fn init(&mut self, mut infile: Box<dyn Read>) -> (i32, u32, u32) {
        // fread(sig, 1, 8, infile): a short read leaves the rest of `sig` untouched (zero here)
        let mut sig = [0u8; 8];
        let mut n = 0;
        while n < 8 {
            match infile.read(&mut sig[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        if rs_libpng::png::sig_cmp(&sig, 0, 8) != 0 {
            return (READPNG_BAD_SIG, 0, 0);
        }

        let mut png = match Png::create_read_struct(get_libpng_ver(), 0, None, None) {
            Some(p) => p,
            None => return (READPNG_NO_MEM, 0, 0),
        };
        let mut info = match png.create_info_struct() {
            Some(i) => i,
            None => return (READPNG_NO_MEM, 0, 0),
        };

        png.init_io_read(infile);
        let r = (|| -> Result<()> {
            png.set_sig_bytes(8)?; // we already read the 8 signature bytes
            png.read_info(&mut info)?; // read all PNG info up to image data
            let ihdr = png.get_IHDR(&info)?;
            self.width = ihdr.width;
            self.height = ihdr.height;
            self.bit_depth = ihdr.bit_depth;
            self.color_type = ihdr.color_type;
            Ok(())
        })();
        if r.is_err() {
            // setjmp branch: png_destroy_read_struct
            return (READPNG_BAD_IHDR, 0, 0);
        }
        self.png_ptr = Some(png);
        self.info_ptr = Some(info);
        (READPNG_OK, self.width, self.height)
    }

    /// `readpng_get_bgcolor`: `Ok((r, g, b))`, `Err(1)` when there is no bKGD chunk, `Err(2)` for a libpng error.
    // C: readpng.c:readpng_get_bgcolor
    pub fn get_bgcolor(&mut self) -> std::result::Result<(u8, u8, u8), i32> {
        let (png, info) = match (self.png_ptr.as_ref(), self.info_ptr.as_ref()) {
            (Some(p), Some(i)) => (p, i),
            _ => return Err(2),
        };
        if png.get_valid(info, PNG_INFO_bKGD) == 0 {
            return Err(1);
        }
        let bg = match png.get_bKGD(info) {
            Some(b) => *b,
            None => return Err(1),
        };
        if self.bit_depth == 16 {
            Ok((
                (bg.red >> 8) as u8,
                (bg.green >> 8) as u8,
                (bg.blue >> 8) as u8,
            ))
        } else if self.color_type == PNG_COLOR_TYPE_GRAY as i32 && self.bit_depth < 8 {
            let v: u8 = if self.bit_depth == 1 {
                if bg.gray != 0 {
                    255
                } else {
                    0
                }
            } else if self.bit_depth == 2 {
                ((255 / 3) * bg.gray as u32) as u8
            } else {
                ((255 / 15) * bg.gray as u32) as u8
            };
            Ok((v, v, v))
        } else {
            Ok((bg.red as u8, bg.green as u8, bg.blue as u8))
        }
    }

    /// `readpng_get_image`: `None` on failure (libpng error, or buffer too large / out of memory).
    /// `display_exponent == LUT_exponent * CRT_exponent`.
    // C: readpng.c:readpng_get_image
    pub fn get_image(&mut self, display_exponent: f64) -> Option<ImageData> {
        let (mut png, mut info) = match (self.png_ptr.take(), self.info_ptr.take()) {
            (Some(p), Some(i)) => (p, i),
            _ => return None,
        };
        let (color_type, bit_depth) = (self.color_type, self.bit_depth);
        let height = self.height;
        let r = (|| -> Result<Option<(Vec<u8>, i32, u64)>> {
            if color_type == PNG_COLOR_TYPE_PALETTE as i32 {
                png.set_expand()?;
            }
            if color_type == PNG_COLOR_TYPE_GRAY as i32 && bit_depth < 8 {
                png.set_expand()?;
            }
            if png.get_valid(&info, PNG_INFO_tRNS) != 0 {
                png.set_expand()?;
            }
            if bit_depth == 16 {
                png.set_scale_16()?;
            }
            if color_type == PNG_COLOR_TYPE_GRAY as i32
                || color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32
            {
                png.set_gray_to_rgb()?;
            }

            // no file gamma: do no harm
            if let Some(gamma) = png.get_gAMA(&info) {
                png.set_gamma(display_exponent, gamma)?;
            }

            png.read_update_info(&mut info)?;
            let rowbytes = png.get_rowbytes(&info) as u64;
            let channels = png.get_channels(&info) as i32;

            // Guard against integer overflow (rowbytes == 0 would divide by zero in the C)
            if rowbytes == 0 || height as u64 > u64::MAX / rowbytes {
                eprint("readpng:  image_data buffer would be too large\n");
                return Ok(None);
            }
            let total = rowbytes * height as u64;
            let mut data: Vec<u8> = Vec::new();
            if total > usize::MAX as u64 || data.try_reserve_exact(total as usize).is_err() {
                return Ok(None);
            }
            data.resize(total as usize, 0);
            {
                let mut rows: Vec<&mut [u8]> = data.chunks_mut(rowbytes as usize).collect();
                png.read_image(&mut rows)?;
            }
            png.read_end(None)?;
            Ok(Some((data, channels, rowbytes)))
        })();
        match r {
            Ok(Some((pixels, channels, rowbytes))) => {
                self.png_ptr = Some(png);
                self.info_ptr = Some(info);
                self.image_data = Some(pixels.clone());
                Some(ImageData {
                    pixels,
                    channels,
                    rowbytes,
                })
            }
            Ok(None) => {
                // the "too large" and malloc-failure paths: C returns NULL (the too-large path without destroying)
                self.png_ptr = Some(png);
                self.info_ptr = Some(info);
                None
            }
            Err(_) => {
                // setjmp branch: free image data, destroy the structs
                self.image_data = None;
                None
            }
        }
    }

    /// `readpng_cleanup`
    // C: readpng.c:readpng_cleanup
    pub fn cleanup(&mut self, free_image_data: bool) {
        if free_image_data {
            self.image_data = None;
        }
        self.png_ptr = None;
        self.info_ptr = None;
    }
}
