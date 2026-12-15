//! Port of `contrib/gregbook/readppm.c`: the same `readpng_*` interface implemented on top of binary PPM files
//! (no libpng; used by the viewers to test the display code without a PNG library).
//!
//! NOTE: the shipped C file does not compile (`PROGNAME` is undefined and the `fprintf` before `return NULL;` is
//! unterminated); the port implements the evident intent.
// C: contrib/gregbook/readppm.c

use super::eprint;
use crate::cfile::{cstr_len, scan_int, scan_ulong, skip_space, CIn};

/// The globals of readppm.c.
pub struct ReadPpm {
    pub width: u64,
    pub height: u64,
    pub bit_depth: i32,
    pub color_type: i32,
    pub channels: i32,
    pub image_data: Option<Vec<u8>>,
    saved_infile: Option<CIn>,
    ppmline: [u8; 256],
    /// the `PROGNAME` macro of the main program that includes readppm.c
    pub progname: String,
}

// C: readppm.c:readpng_version_info
pub fn readpng_version_info() {
    eprint("   Compiled without libpng, zlib or PBMPLUS/NetPBM.\n");
}

impl Default for ReadPpm {
    fn default() -> Self {
        ReadPpm::new()
    }
}

impl ReadPpm {
    pub fn new() -> ReadPpm {
        ReadPpm {
            width: 0,
            height: 0,
            bit_depth: 0,
            color_type: 0,
            channels: 0,
            image_data: None,
            saved_infile: None,
            ppmline: [0; 256],
            progname: "readppm".into(),
        }
    }

    /// `readpng_init`: `(rc, width, height)`; rc = 0 for success, 1 for bad sig, 2 for bad IHDR, 4 for no mem.
    // C: readppm.c:readpng_init
    pub fn init(&mut self, mut infile: CIn) -> (i32, u64, u64) {
        infile.gets(&mut self.ppmline, 256);
        if self.ppmline[0] != b'P' || self.ppmline[1] != b'6' {
            eprint("ERROR:  not a PPM file\n");
            self.saved_infile = Some(infile);
            return (1, 0, 0);
        }
        // possible color types:  P5 = grayscale (0), P6 = RGB (2), P8 = RGBA (6)
        if self.ppmline[1] == b'6' {
            self.color_type = 2;
            self.channels = 3;
        } else if self.ppmline[1] == b'8' {
            self.color_type = 6;
            self.channels = 4;
        } else {
            self.color_type = 0;
            self.channels = 1;
        }

        loop {
            // DEVIATION: the C loops forever when EOF arrives while the last line read starts with '#'
            if !infile.gets(&mut self.ppmline, 256) || self.ppmline[0] != b'#' {
                break;
            }
        }
        // sscanf (ppmline, "%lu %lu", &width, &height)
        {
            let line = &self.ppmline[..cstr_len(&self.ppmline)];
            if let Some((w, used)) = scan_ulong(line) {
                self.width = w;
                if let Some((h, _)) = scan_ulong(&line[skip_space(line, used)..]) {
                    self.height = h;
                }
            }
        }
        loop {
            // DEVIATION: the C loops forever when EOF arrives while the last line read starts with '#'
            if !infile.gets(&mut self.ppmline, 256) || self.ppmline[0] != b'#' {
                break;
            }
        }
        // sscanf (ppmline, "%d", &maxval): maxval is uninitialised in C when the scan fails
        let line = &self.ppmline[..cstr_len(&self.ppmline)];
        let maxval = scan_int(line).map(|(v, _)| v).unwrap_or(0);
        self.saved_infile = Some(infile);
        if maxval != 255 {
            eprint(&format!("ERROR:  maxval = {maxval}\n"));
            return (2, 0, 0);
        }
        self.bit_depth = 8;
        (0, self.width, self.height)
    }

    /// `readpng_get_bgcolor`: always 1 (no background chunk in PPM).
    // C: readppm.c:readpng_get_bgcolor
    pub fn get_bgcolor(&mut self) -> std::result::Result<(u8, u8, u8), i32> {
        Err(1)
    }

    /// `readpng_get_image`: `(pixels, channels, rowbytes)` or `None`.
    // C: readppm.c:readpng_get_image
    pub fn get_image(&mut self, _display_exponent: f64) -> Option<(Vec<u8>, i32, u64)> {
        let rowbytes = self.channels as u64 * self.width;
        let channels = self.channels;
        // C: `height > (size_t)(-1)/rowbytes`, which gcc turns into a multiplication-overflow test (no division by
        // zero when rowbytes == 0)
        if rowbytes.checked_mul(self.height).is_none() {
            // (PROGNAME is supplied by the including main program in the C)
            eprint(&format!(
                "{}:  image_data buffer would be too large\n",
                self.progname
            ));
            return None;
        }
        let total = rowbytes.checked_mul(self.height)?;
        let mut data: Vec<u8> = Vec::new();
        if total > usize::MAX as u64 || data.try_reserve_exact(total as usize).is_err() {
            return None;
        }
        data.resize(total as usize, 0);
        let f = self.saved_infile.as_mut()?;
        if (f.read(&mut data) as u64) < total {
            return None;
        }
        self.image_data = Some(data.clone());
        Some((data, channels, rowbytes))
    }

    /// `readpng_cleanup`
    // C: readppm.c:readpng_cleanup
    pub fn cleanup(&mut self, free_image_data: bool) {
        if free_image_data {
            self.image_data = None;
        }
    }
}
