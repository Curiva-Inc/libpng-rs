//! png_store: file storage for the sequential writer / readers, error and warning logging, and the libpng callbacks.
// C: pngvalid.c (BASIC PNG FILE WRITING .. MEMORY MANAGEMENT)

use super::*;
use crate::common::*;
use rs_zlib::crc32;

pub const STORE_BUFFER_SIZE: usize = 500;
pub const FILE_NAME_SIZE: usize = 64;

/// `store_palette_entry`
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PalEntry {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

/// `store_palette`: 256 entries.
pub type StorePalette = [PalEntry; 256];

/// `png_store_file`
pub struct StoreFile {
    pub name: String,
    pub idat_bits: u32,
    pub idat_size: u32,
    pub id: u32,
    pub data: Vec<u8>,
    /// `palette` / `npalette` (empty: no palette).
    pub palette: Vec<PalEntry>,
}

/// `png_store`
pub struct Store {
    pub verbose: bool,
    pub treat_warnings_as_errors: bool,
    pub expect_error: bool,
    pub expect_warning: bool,
    pub saw_warning: bool,
    pub speed: bool,
    pub progressive: bool,
    pub validated: bool,
    pub nerrors: i32,
    pub nwarnings: i32,
    pub options: Vec<(u8, u8)>,
    pub test: String,
    pub error: String,

    // Share fields
    pub chunklen: u32,
    pub chunktype: u32,
    pub chunkpos: u32,
    pub idat_size: u32,
    pub idat_bits: u32,

    // Read fields
    pub pread: usize,
    pub current: Option<usize>,
    /// `next != NULL`: reading has started on `current`.
    pub next: bool,
    pub readpos: usize,
    /// The image buffer (`cb_image + 2` bytes; the C pointer is one byte in).
    pub image: Vec<u8>,
    pub cb_image: usize,
    pub cb_row: usize,
    pub idat_crc: u32,
    pub idat_len: u32,
    pub idat_pos: u32,
    pub image_h: u32,

    // Write fields
    pub saved: Vec<StoreFile>,
    pub pwrite: usize,
    pub wname: String,
    pub new: Vec<u8>,
    pub palette: Vec<PalEntry>,
}

impl Store {
    /// `store_init`
    // C: pngvalid.c:store_init
    pub fn new() -> Store {
        Store {
            verbose: false,
            treat_warnings_as_errors: false,
            expect_error: false,
            expect_warning: false,
            saw_warning: false,
            speed: false,
            progressive: false,
            validated: false,
            nerrors: 0,
            nwarnings: 0,
            options: Vec::new(),
            test: String::new(),
            error: String::new(),
            chunklen: 16,
            chunktype: 0,
            chunkpos: 8,
            idat_size: 0,
            idat_bits: 0,
            pread: 0,
            current: None,
            next: false,
            readpos: 0,
            image: Vec::new(),
            cb_image: 0,
            cb_row: 0,
            idat_crc: 0,
            idat_len: 0,
            idat_pos: 0,
            image_h: 0,
            saved: Vec::new(),
            pwrite: 0,
            wname: String::new(),
            new: Vec::new(),
            palette: Vec::new(),
        }
    }

    pub fn set_test(&mut self, name: &str) {
        self.test = trunc(name.to_string(), 128);
    }
}

impl Default for Store {
    fn default() -> Self {
        Store::new()
    }
}

/// `store_freenew`
// C: pngvalid.c:store_freenew
pub fn store_freenew(ps: &mut Store) {
    ps.new.clear();
    ps.chunkpos = 8;
    ps.chunktype = 0;
    ps.chunklen = 16;
    ps.idat_size = 0;
    ps.idat_bits = 0;
    ps.palette.clear();
}

/// `store_storefile`: record the file just written under `id`.
// C: pngvalid.c:store_storefile
pub fn store_storefile(ps: &mut Store, id: u32) -> R<()> {
    if ps.chunkpos != 0 || ps.chunktype != 0 || ps.chunklen != 0 || ps.idat_size == 0 {
        return Err("storefile: incomplete write".into());
    }
    let idat_bits = bits_of(ps.idat_size);
    if idat_bits == 0 {
        return Err("storefile: 0 sized IDAT".into());
    }
    let pf = StoreFile {
        name: trunc(ps.wname.clone(), FILE_NAME_SIZE),
        idat_bits,
        idat_size: ps.idat_size,
        id,
        data: std::mem::take(&mut ps.new),
        palette: std::mem::take(&mut ps.palette),
    };
    ps.writepos_reset();
    ps.chunkpos = 8;
    ps.chunktype = 0;
    ps.chunklen = 16;
    ps.idat_size = 0;
    ps.saved.push(pf);
    Ok(())
}

impl Store {
    fn writepos_reset(&mut self) {}
}

/// `store_message`: the message prefixed with where it came from (truncated to `bufsize - 1`).
// C: pngvalid.c:store_message
pub fn store_message(ps: &Store, pp: usize, bufsize: usize, msg: &str) -> String {
    let mut s = String::new();
    if pp != 0 && pp == ps.pread {
        s.push_str("read: ");
        if let Some(c) = ps.current {
            s.push_str(&ps.saved[c].name);
            s.push_str(": ");
        }
    } else if pp != 0 && pp == ps.pwrite {
        s.push_str("write: ");
        s.push_str(&ps.wname);
        s.push_str(": ");
    } else {
        s.push_str("pngvalid: ");
    }
    if !ps.test.is_empty() {
        s.push_str(&ps.test);
        s.push_str(": ");
    }
    s.push_str(msg);
    trunc(s, bufsize)
}

/// `store_verbose`
// C: pngvalid.c:store_verbose
pub fn store_verbose(ps: &Store, pp: usize, prefix: &str, message: &str) {
    let buffer = store_message(ps, pp, 512, message);
    err_bytes(prefix.as_bytes());
    err_bytes(buffer.as_bytes());
    err_bytes(b"\n");
}

/// `store_log`: log an error or warning; the relevant count is always incremented.
// C: pngvalid.c:store_log
pub fn store_log(ps: &mut Store, pp: usize, message: &str, is_error: bool) {
    let first = if is_error {
        let f = ps.nerrors == 0;
        ps.nerrors += 1;
        f
    } else {
        let f = ps.nwarnings == 0 && ps.nerrors == 0;
        ps.nwarnings += 1;
        f
    };
    // NOTE: C evaluates `(ps->nwarnings)++ == 0 && ps->nerrors == 0` (the increment always happens)
    if first {
        ps.error = store_message(ps, pp, 256, message);
    }
    if ps.verbose {
        store_verbose(
            ps,
            pp,
            if is_error { "error: " } else { "warning: " },
            message,
        );
    }
}

/// `internal_error`: log an error with no libpng struct and "throw".
// C: pngvalid.c:internal_error
pub fn internal_error(pm: &Pm, message: &str) -> PngError {
    store_log(&mut pm.m().this, 0, message, true);
    PngError {
        message: message.as_bytes().to_vec(),
        longjmp_val: 1,
    }
}

/// `store_error` callback
// C: pngvalid.c:store_error
pub fn store_error(pm: &Pm, pp: &Png, message: &[u8]) -> Option<i32> {
    let mut m = pm.m();
    let ps = &mut m.this;
    if !ps.expect_error {
        store_log(ps, pid(pp), &String::from_utf8_lossy(message), true);
    }
    Some(1)
}

/// `store_warning` callback
// C: pngvalid.c:store_warning
pub fn store_warning(pm: &Pm, pp: &Png, message: &[u8]) -> Option<i32> {
    let mut m = pm.m();
    let ps = &mut m.this;
    if !ps.expect_warning {
        store_log(ps, pid(pp), &String::from_utf8_lossy(message), false);
    } else {
        ps.saw_warning = true;
    }
    None
}

/// `store_image_row`: the offset in `ps.image` of a row of image `n_image`.
// C: pngvalid.c:store_image_row
pub fn store_image_row(ps: &Store, n_image: usize, y: u32) -> R<usize> {
    let coffset = (n_image * ps.image_h as usize + y as usize) * (ps.cb_row + 5) + 2;
    if ps.image.is_empty() {
        return Err("no allocated image".into());
    }
    if coffset + ps.cb_row + 3 > ps.cb_image {
        return Err("image too small".into());
    }
    Ok(coffset + 1)
}

/// `store_image_free`
// C: pngvalid.c:store_image_free
pub fn store_image_free(ps: &mut Store, have_pp: bool) -> R<()> {
    if !ps.image.is_empty() {
        let bad = ps.image[0] != 0xed || ps.image[ps.cb_image + 1] != 0xfe;
        ps.image = Vec::new();
        ps.cb_image = 0;
        if bad {
            if have_pp {
                return Err("png_store image overwrite (1)".into());
            } else {
                store_log(ps, 0, "png_store image overwrite (2)", true);
            }
        }
    }
    Ok(())
}

/// `store_ensure_image`
// C: pngvalid.c:store_ensure_image
pub fn store_ensure_image(
    ps: &mut Store,
    have_pp: bool,
    n_images: i32,
    cb_row: usize,
    c_rows: u32,
) -> R<()> {
    let cb = n_images as usize * c_rows as usize * (cb_row + 5);
    if ps.cb_image < cb {
        store_image_free(ps, have_pp)?;
        let mut image = vec![0u8; cb + 2];
        image[0] = 0xed;
        image[cb + 1] = 0xfe;
        ps.image = image;
        ps.cb_image = cb;
    }
    ps.cb_row = cb_row;
    ps.image_h = c_rows;
    let cbi = ps.cb_image;
    let _ = cbi;
    for b in ps.image[1..1 + cb].iter_mut() {
        *b = 178;
    }
    let mut n = n_images;
    loop {
        n -= 1;
        if n < 0 {
            break;
        }
        for y in 0..c_rows {
            let row = store_image_row(ps, n as usize, y)?;
            ps.image[row - 2] = 190;
            ps.image[row - 1] = 239;
            ps.image[row + cb_row] = 222;
            ps.image[row + cb_row + 1] = 173;
            ps.image[row + cb_row + 2] = 17;
        }
    }
    Ok(())
}

/// `store_image_check`
// C: pngvalid.c:store_image_check
pub fn store_image_check(ps: &Store, i_image: usize) -> R<()> {
    if ps.image[0] != 0xed || ps.image[ps.cb_image + 1] != 0xfe {
        return Err("image overwrite".into());
    }
    let cb_row = ps.cb_row;
    let mut rows = ps.image_h;
    let mut image = 1 + i_image * (cb_row + 5) * ps.image_h as usize + 2;
    while rows > 0 {
        if ps.image[image - 2] != 190 || ps.image[image - 1] != 239 {
            return Err("row start overwritten".into());
        }
        if ps.image[image + cb_row] != 222
            || ps.image[image + cb_row + 1] != 173
            || ps.image[image + cb_row + 2] != 17
        {
            return Err("row end overwritten".into());
        }
        image += cb_row + 5;
        rows -= 1;
    }
    Ok(())
}

/// `store_write` implementation (the callback wrapper checks the struct identity).
// C: pngvalid.c:store_write
pub fn store_write(ps: &mut Store, pp: usize, mut pb: &[u8]) -> R<()> {
    let mut chunkpos = ps.chunkpos;
    let mut chunktype = ps.chunktype;
    let mut chunklen = ps.chunklen;
    if ps.pwrite != pp {
        return Err("store state damaged".into());
    }
    if pb.len() > 0x7fffffff {
        return Err("unexpected write size".into());
    }
    // The state is only committed at the end (as in C, where an error leaves the old fields).
    let mut st = pb.len();
    while st > 0 {
        if chunkpos < 4 {
            let b = pb[0];
            pb = &pb[1..];
            st -= 1;
            chunklen = (chunklen << 8).wrapping_add(b as u32);
            ps.new.push(b);
            chunkpos += 1;
        } else if chunkpos < 8 {
            let b = pb[0];
            pb = &pb[1..];
            st -= 1;
            chunktype = (chunktype << 8).wrapping_add(b as u32);
            ps.new.push(b);
            chunkpos += 1;
            if chunkpos == 8 {
                if chunklen > 0x7fffffff {
                    return Err("chunk length too great".into());
                }
                if chunktype == CHUNK_IDAT {
                    if chunklen > !ps.idat_size {
                        return Err("pngvalid internal image too large".into());
                    }
                    ps.idat_size += chunklen;
                } else if !valid_chunktype(chunktype) {
                    return Err("invalid chunk type".into());
                }
                chunklen += 12;
            }
        } else {
            let mut cb = st;
            if cb > (chunklen - chunkpos) as usize {
                cb = (chunklen - chunkpos) as usize;
            }
            ps.new.extend_from_slice(&pb[..cb]);
            chunkpos += cb as u32;
            pb = &pb[cb..];
            st -= cb;
            if chunkpos >= chunklen {
                chunkpos = 0;
                chunktype = 0;
                chunklen = 0;
            }
        }
    }
    ps.chunkpos = chunkpos;
    ps.chunktype = chunktype;
    ps.chunklen = chunklen;
    Ok(())
}

/// `store_read_buffer_avail`: total bytes available for read.
// C: pngvalid.c:store_read_buffer_avail
pub fn store_read_buffer_avail(ps: &Store) -> usize {
    if let (Some(c), true) = (ps.current, ps.next) {
        let avail = ps.saved[c].data.len();
        if avail > ps.readpos {
            return avail - ps.readpos;
        }
    }
    0
}

/// `store_read_imp`
// C: pngvalid.c:store_read_imp
pub fn store_read_imp(ps: &mut Store, pb: &mut [u8]) -> R<()> {
    let c = match (ps.current, ps.next) {
        (Some(c), true) => c,
        _ => return Err("store state damaged".into()),
    };
    let mut p = 0usize;
    let mut st = pb.len();
    while st > 0 {
        let size = ps.saved[c].data.len();
        let mut avail = size - ps.readpos.min(size);
        if avail > 0 {
            if avail > st {
                avail = st;
            }
            pb[p..p + avail].copy_from_slice(&ps.saved[c].data[ps.readpos..ps.readpos + avail]);
            st -= avail;
            p += avail;
            ps.readpos += avail;
        } else {
            return Err("read beyond end of file".into());
        }
    }
    Ok(())
}

/// `store_read_chunk`: read at most `max` bytes (at least `min` unless EOF); returns the space left in `pb`.
// C: pngvalid.c:store_read_chunk
pub fn store_read_chunk(ps: &mut Store, pb: &mut [u8], max: usize, min: usize) -> R<usize> {
    let mut chunklen = ps.chunklen;
    let mut chunktype = ps.chunktype;
    let mut chunkpos = ps.chunkpos;
    let mut st = max;
    let mut p = 0usize;

    if st > 0 {
        loop {
            let mut brk = false;
            'body: {
                if chunkpos >= chunklen {
                    let mut buffer = [0u8; 8];
                    store_read_imp(ps, &mut buffer)?;
                    chunklen = get_u32(&buffer).wrapping_add(12);
                    chunktype = get_u32(&buffer[4..]);
                    chunkpos = 0;
                }

                if chunktype == CHUNK_IDAT {
                    let mut idat_pos = ps.idat_pos;
                    let mut idat_len = ps.idat_len;
                    let mut idat_size = ps.idat_size;

                    if chunkpos < 8 {
                        chunkpos = 8;
                    }

                    if idat_pos == idat_len {
                        let random = random_byte();
                        if idat_len == 0 {
                            match random & 3 {
                                0 => idat_len = 12,
                                1 => idat_len = 13,
                                _ => {
                                    idat_len = random_u32();
                                    idat_len = idat_len.checked_rem(idat_size).unwrap_or(0);
                                    idat_len = idat_len.wrapping_add(13);
                                }
                            }
                        } else if idat_size == 0 {
                            if chunkpos != chunklen.wrapping_sub(4) {
                                return Err("internal: IDAT size mismatch".into());
                            }
                            if (random & 3) == 0 {
                                idat_len = 12;
                            } else {
                                let mut buffer = [0u8; 4];
                                store_read_imp(ps, &mut buffer)?;
                                chunkpos += 4;
                                ps.idat_pos = idat_pos;
                                ps.idat_len = idat_len;
                                ps.idat_size = 0;
                                break 'body;
                            }
                        } else {
                            idat_len = random_u32();
                            idat_len &= (1u32
                                .wrapping_shl(1 + random as u32 % ps.idat_bits.max(1)))
                            .wrapping_sub(1);
                            if idat_len > idat_size {
                                idat_len = idat_size;
                            }
                            idat_len = idat_len.wrapping_add(12);
                        }
                        idat_pos = 0;
                        ps.idat_crc = 0x35af061e;
                    }

                    if idat_pos < 8 {
                        loop {
                            let mut b = if idat_pos < 4 {
                                idat_len.wrapping_sub(12)
                            } else {
                                CHUNK_IDAT
                            };
                            let shift = 3 & idat_pos;
                            idat_pos += 1;
                            if shift < 3 {
                                b >>= 8 * (3 - shift);
                            }
                            pb[p] = (b & 0xff) as u8;
                            p += 1;
                            st -= 1;
                            if !(st > 0 && idat_pos < 8) {
                                break;
                            }
                        }
                    } else if idat_pos < idat_len.wrapping_sub(4) {
                        if chunkpos < chunklen.wrapping_sub(4) {
                            let mut avail: u32 = u32::MAX;
                            if avail > (idat_len - 4) - idat_pos {
                                avail = (idat_len - 4) - idat_pos;
                            }
                            if avail as usize > st {
                                avail = st as u32;
                            }
                            if avail > (chunklen - 4) - chunkpos {
                                avail = (chunklen - 4) - chunkpos;
                            }
                            let a = avail as usize;
                            store_read_imp(ps, &mut pb[p..p + a])?;
                            ps.idat_crc = crc32(ps.idat_crc, &pb[p..p + a]);
                            p += a;
                            st -= a;
                            chunkpos += avail;
                            idat_size -= avail;
                            idat_pos += avail;
                        } else {
                            let mut buffer = [0u8; 4];
                            store_read_imp(ps, &mut buffer)?;
                            chunkpos += 4;
                        }
                    } else {
                        loop {
                            let mut b = ps.idat_crc;
                            let shift = idat_len - idat_pos;
                            idat_pos += 1;
                            if shift > 1 {
                                b >>= 8 * (shift - 1);
                            }
                            pb[p] = (b & 0xff) as u8;
                            p += 1;
                            st -= 1;
                            if !(st > 0 && idat_pos < idat_len) {
                                break;
                            }
                        }
                    }

                    ps.idat_pos = idat_pos;
                    ps.idat_len = idat_len;
                    ps.idat_size = idat_size;
                } else {
                    if ps.idat_len > 0 && ps.idat_size > 0 {
                        return Err("internal: missing IDAT data".into());
                    }
                    if chunktype == CHUNK_IEND && ps.idat_len == 0 {
                        return Err("internal: missing IDAT".into());
                    }
                    if chunkpos < 8 {
                        loop {
                            let mut b = if chunkpos < 4 {
                                chunklen.wrapping_sub(12)
                            } else {
                                chunktype
                            };
                            let shift = 3 & chunkpos;
                            chunkpos += 1;
                            if shift < 3 {
                                b >>= 8 * (3 - shift);
                            }
                            pb[p] = (b & 0xff) as u8;
                            p += 1;
                            st -= 1;
                            if !(st > 0 && chunkpos < 8) {
                                break;
                            }
                        }
                    } else {
                        let mut avail = st;
                        if avail > (chunklen - chunkpos) as usize {
                            avail = (chunklen - chunkpos) as usize;
                        }
                        store_read_imp(ps, &mut pb[p..p + avail])?;
                        p += avail;
                        st -= avail;
                        chunkpos += avail as u32;
                        if chunkpos >= chunklen
                            && max - st >= min
                            && store_read_buffer_avail(ps) == 0
                        {
                            brk = true;
                        }
                    }
                }
            }
            if brk || st == 0 {
                break;
            }
        }
    }

    ps.chunklen = chunklen;
    ps.chunktype = chunktype;
    ps.chunkpos = chunkpos;
    Ok(st)
}

/// `store_progressive_read`: feed the current file to the progressive reader in awkward chunks.
// C: pngvalid.c:store_progressive_read
pub fn store_progressive_read(pm: &Pm, pp: &mut Png, pi: &mut Info) -> Result<()> {
    {
        let m = pm.r();
        let ps = &m.this;
        if ps.pread != pid(pp) || ps.current.is_none() || !ps.next {
            drop(m);
            return Err(pp.error("store state damaged (progressive)"));
        }
    }
    thread_local! { static NOISE: Cell<u32> = const { Cell::new(2) }; }
    loop {
        let mut buffer = [0u8; 512];
        let cb;
        {
            let mut m = pm.m();
            let ps = &mut m.this;
            if store_read_buffer_avail(ps) == 0 {
                break;
            }
            let mut noise = NOISE.with(|c| c.get());
            noise = (noise << 9) | ((noise ^ (noise >> (9 - 5))) & 0x1ff);
            NOISE.with(|c| c.set(noise));
            let want = (noise & 0x1ff) as usize;
            let r = store_read_chunk(ps, &mut buffer, want, 1);
            match r {
                Ok(left) => cb = want - left,
                Err(msg) => {
                    drop(m);
                    return Err(pp.error(msg));
                }
            }
        }
        pp.process_data(pi, &buffer[..cb])?;
    }
    Ok(())
}

/// `store_write_palette`: allocate the palette for the file being written (caller fills it in).
// C: pngvalid.c:store_write_palette
pub fn store_write_palette(ps: &mut Store, npalette: usize) -> R<()> {
    if ps.pwrite == 0 {
        store_log(ps, 0, "attempt to write palette without write stream", true);
    }
    if !ps.palette.is_empty() {
        return Err("multiple store_write_palette calls".into());
    }
    if npalette > 0 {
        ps.palette = vec![PalEntry::default(); npalette];
    }
    Ok(())
}

/// `store_current_palette`
// C: pngvalid.c:store_current_palette
pub fn store_current_palette(ps: &mut Store) -> Option<Vec<PalEntry>> {
    match ps.current {
        None => {
            let p = ps.pread;
            store_log(ps, p, "no current stream for palette", true);
            None
        }
        Some(c) => Some(ps.saved[c].palette.clone()),
    }
}

/// A libpng write struct and its info.
pub struct Wh {
    pub pp: Box<Png>,
    pub pi: Box<Info>,
}

/// A libpng read struct and its info.
pub struct Rh {
    pub pp: Box<Png>,
    pub pi: Box<Info>,
}

/// `store_write_reset`: cleanup when aborting a write or after storing the new file.
// C: pngvalid.c:store_write_reset
pub fn store_write_reset(pm: &Pm, h: Option<Wh>) {
    if let Some(Wh { pp, mut pi }) = h {
        pp.destroy_write_struct(Some(&mut pi));
    }
    let mut m = pm.m();
    m.this.pwrite = 0;
    store_freenew(&mut m.this);
}

/// `store_read_reset`: cleanup when finished reading (either due to error or in the success case).
// C: pngvalid.c:store_read_reset
pub fn store_read_reset(pm: &Pm, h: Option<Rh>) {
    if let Some(Rh { pp, pi }) = h {
        Png::destroy_read_struct(pp, Some(pi), None);
    }
    let mut m = pm.m();
    let ps = &mut m.this;
    ps.pread = 0;
    ps.current = None;
    ps.next = false;
    ps.readpos = 0;
    ps.validated = false;
    ps.chunkpos = 8;
    ps.chunktype = 0;
    ps.chunklen = 16;
    ps.idat_size = 0;
}

/// `set_store_for_write`
// C: pngvalid.c:set_store_for_write
pub fn set_store_for_write(pm: &Pm, name: &str) -> Result<Wh> {
    // (the write memory pool is not modelled; see the module docs)
    {
        let mut m = pm.m();
        if m.this.pwrite != 0 {
            store_log(&mut m.this, 0, "write store already in use", true);
            return Err(PngError {
                message: b"write store already in use".to_vec(),
                longjmp_val: 1,
            });
        }
    }
    store_write_reset(pm, None);
    pm.m().this.wname = trunc(name.to_string(), FILE_NAME_SIZE);

    let (pme, pmw) = (pm.clone(), pm.clone());
    let mut pp = Png::create_write_struct(
        PNG_LIBPNG_VER_STRING,
        0,
        Some(Box::new(move |p: &mut Png, m: &[u8]| {
            store_error(&pme, p, m)
        })),
        Some(Box::new(move |p: &mut Png, m: &[u8]| {
            store_warning(&pmw, p, m)
        })),
    )
    .ok_or_else(|| internal_error(pm, "png_create_write_struct returned NULL (unexpected)"))?;
    pm.m().this.pwrite = pid(&pp);

    let (pmw2, pmf) = (pm.clone(), pm.clone());
    let _ = pmf;
    pp.set_write_fn(
        0,
        Some(Box::new(move |p: &mut Png, d: &[u8]| {
            let r = store_write(&mut pmw2.m().this, pid(p), d);
            r.map_err(|m| p.error(m))
        })),
        Some(Box::new(|_p: &mut Png| Ok(()))),
    );

    let options = pm.r().this.options.clone();
    for (opt, setting) in options {
        if pp.set_option(opt as i32, setting as i32) == PNG_OPTION_INVALID {
            return Err(pp.error("png option invalid"));
        }
    }

    let pi = pp
        .create_info_struct()
        .ok_or_else(|| pp.error("png_create_info_struct failed"))?;
    Ok(Wh { pp, pi })
}

/// `store_read_set`
// C: pngvalid.c:store_read_set
pub fn store_read_set(ps: &mut Store, id: u32) -> R<()> {
    for (i, pf) in ps.saved.iter().enumerate().rev() {
        if pf.id == id {
            ps.current = Some(i);
            ps.next = false;
            ps.idat_size = pf.idat_size;
            ps.idat_bits = pf.idat_bits;
            ps.idat_len = 0;
            ps.idat_pos = 0;
            ps.idat_crc = 0;
            // store_read_buffer_next: move to the (only) buffer
            ps.next = true;
            ps.readpos = 0;
            return Ok(());
        }
    }
    let msg = trunc(
        format!("{}: file not found", standard_name_from_id(id)),
        FILE_NAME_SIZE + 64,
    );
    Err(msg)
}

/// `set_store_for_read`: a read struct (with the store's `read` callback) for the stored file `id`.
// C: pngvalid.c:set_store_for_read
pub fn set_store_for_read(pm: &Pm, id: u32, name: &str, modifier_read: bool) -> Result<Rh> {
    pm.m().this.set_test(name);
    if pm.r().this.pread != 0 {
        // C: png_error(ps->pread, "read store already in use")
        let msg = "read store already in use";
        let p = pm.r().this.pread;
        store_log(&mut pm.m().this, p, msg, true);
        return Err(PngError {
            message: msg.as_bytes().to_vec(),
            longjmp_val: 1,
        });
    }
    store_read_reset(pm, None);

    let (pme, pmw) = (pm.clone(), pm.clone());
    let mut pp = Png::create_read_struct(
        PNG_LIBPNG_VER_STRING,
        0,
        Some(Box::new(move |p: &mut Png, m: &[u8]| {
            store_error(&pme, p, m)
        })),
        Some(Box::new(move |p: &mut Png, m: &[u8]| {
            store_warning(&pmw, p, m)
        })),
    )
    .ok_or_else(|| internal_error(pm, "png_create_read_struct returned NULL (unexpected)"))?;
    pm.m().this.pread = pid(&pp);

    // The reader: store_read, or modifier_read for a png_modifier (set_modifier_for_read installs it).
    let pmr = pm.clone();
    if modifier_read {
        pp.set_read_fn(
            0,
            Some(Box::new(move |p: &mut Png, d: &mut [u8]| {
                // C: modifier_read
                let r = {
                    let mut m = pmr.m();
                    if m.this.pread != pid(p) {
                        Err("bad modifier_read call".to_string())
                    } else {
                        modifier_read_imp(&mut m, d)
                    }
                };
                r.map_err(|m| p.error(m))
            })),
        );
    } else {
        pp.set_read_fn(
            0,
            Some(Box::new(move |p: &mut Png, d: &mut [u8]| {
                // C: store_read
                let r = {
                    let mut m = pmr.m();
                    if m.this.pread != pid(p) {
                        Err("bad store read call".to_string())
                    } else {
                        let n = d.len();
                        store_read_chunk(&mut m.this, d, n, n).map(|_| ())
                    }
                };
                r.map_err(|m| p.error(m))
            })),
        );
    }

    let options = pm.r().this.options.clone();
    for (opt, setting) in options {
        if pp.set_option(opt as i32, setting as i32) == PNG_OPTION_INVALID {
            return Err(pp.error("png option invalid"));
        }
    }

    let r = store_read_set(&mut pm.m().this, id);
    thr(&mut pp, r)?;

    let pi = pp
        .create_info_struct()
        .ok_or_else(|| pp.error("png_create_info_struct failed"))?;
    Ok(Rh { pp, pi })
}

/// `store_delete`: the overall cleanup of a store.
// C: pngvalid.c:store_delete
pub fn store_delete(pm: &Pm) {
    store_write_reset(pm, None);
    store_read_reset(pm, None);
    let mut m = pm.m();
    m.this.saved.clear();
    let _ = store_image_free(&mut m.this, false);
}
