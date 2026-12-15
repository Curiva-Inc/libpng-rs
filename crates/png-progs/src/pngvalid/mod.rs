//! Rust port of `contrib/libtests/pngvalid.c`: validate libpng by constructing then reading PNG files.
//!
//! Configuration: the default prebuilt `pnglibconf.h` (read/write transforms, gamma, 16-bit, interlacing, tRNS,
//! progressive read, user memory, options ...), a release build (`PNG_LIBPNG_BUILD_BASE_TYPE >= RC`, so every
//! `debugonly()` check is compiled out).
//!
//! Structure: the C file's `png_store` / `png_modifier` are one shared state ([`Pm`], an `Rc<RefCell<Modifier>>`) because
//! the libpng callbacks (error, warning, read, write, progressive) need it while the test code drives libpng. Test code
//! never holds a borrow of it across a call into libpng. Where the C code raised `png_error(pp, msg)` (a `longjmp` that
//! lands in the cexcept `Catch`) the Rust code returns `Err(PngError)`; helper code that runs with the shared state
//! borrowed returns the bare message (`R<T>`) and the caller raises it with [`thr`] after releasing the borrow.
//!
//! DEVIATIONS: (1) libpng's user-memory callbacks (`png_create_*_struct_2` with `store_malloc`/`store_free`) have no Rust
//! counterpart, so the memory pool's leak/overwrite checks and statistics are not modelled; (2) png_store's chain of
//! 500-byte buffers is one flat `Vec<u8>` (the read/write chunking logic is unchanged); (3) the image buffer's guard
//! bytes are kept but cannot be overwritten (libpng gets bounds-checked slices).
#![allow(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::too_many_arguments,
    clippy::if_same_then_else,
    clippy::manual_strip,
    clippy::manual_clamp,
    clippy::unnecessary_unwrap
)] // lint allowances: faithful, line-for-line port of the C control flow and float comparisons (NaN semantics)
   // C: contrib/libtests/pngvalid.c

pub mod gamma;
pub mod images;
pub mod modifier;
pub mod run;
pub mod standard;
pub mod store;
pub mod transform;

pub use modifier::*;
pub use rs_libpng::png::PNG_LIBPNG_VER_STRING;
pub use rs_libpng::*;
pub use store::*;

use std::cell::Cell;

/// A failure message produced while the shared state was borrowed (raised with [`thr`] afterwards).
pub type R<T> = std::result::Result<T, String>;

/// Raise a pending [`R`] failure as `png_error(pp, msg)`.
pub fn thr<T>(pp: &mut Png, r: R<T>) -> Result<T> {
    r.map_err(|m| pp.error(m))
}

/// Identity of a libpng struct (what C compares as `png_structp`).
pub fn pid(p: &Png) -> usize {
    p as *const Png as usize
}

pub const CHUNK_IHDR: u32 = chunk(73, 72, 68, 82);
pub const CHUNK_PLTE: u32 = chunk(80, 76, 84, 69);
pub const CHUNK_IDAT: u32 = chunk(73, 68, 65, 84);
pub const CHUNK_IEND: u32 = chunk(73, 69, 78, 68);
pub const CHUNK_CHRM: u32 = chunk(99, 72, 82, 77);
pub const CHUNK_GAMA: u32 = chunk(103, 65, 77, 65);
pub const CHUNK_SBIT: u32 = chunk(115, 66, 73, 84);
pub const CHUNK_SRGB: u32 = chunk(115, 82, 71, 66);

const fn chunk(a: u32, b: u32, c: u32, d: u32) -> u32 {
    (a << 24) + (b << 16) + (c << 8) + d
}

pub fn get_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub fn put_u32(b: &mut [u8], v: u32) {
    b[..4].copy_from_slice(&v.to_be_bytes());
}

/// `safecat`-style truncation: a C buffer of `bufsize` bytes holds at most `bufsize - 1` characters.
pub fn trunc(mut s: String, bufsize: usize) -> String {
    if s.len() >= bufsize {
        s.truncate(bufsize - 1);
    }
    s
}

/// `safecatd`: `%.*f`
pub fn fmt_d(d: f64, precision: usize) -> String {
    if d.is_nan() {
        return if d.is_sign_negative() {
            "-nan".to_string()
        } else {
            "nan".to_string()
        };
    }
    if d.is_infinite() {
        return if d < 0.0 {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    format!("{:.*}", precision, d)
}

/// C `printf("%.*g", precision, d)`.
pub fn fmt_g(d: f64, precision: usize) -> String {
    if d.is_nan() {
        return if d.is_sign_negative() {
            "-nan".to_string()
        } else {
            "nan".to_string()
        };
    }
    if d.is_infinite() {
        return if d < 0.0 {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    let p = if precision == 0 { 1 } else { precision };
    if d == 0.0 {
        return if d.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    // The exponent X of the %e conversion with precision P-1 (after rounding).
    let e = format!("{:.*e}", p - 1, d);
    let (mant, exp) = e.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    let strip = |s: String| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    };
    if x >= -4 && (x as i64) < p as i64 {
        strip(format!("{:.*}", (p as i64 - 1 - x as i64) as usize, d))
    } else {
        let m = strip(mant.to_string());
        let sign = if x < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", m, sign, x.abs())
    }
}

pub const COLOUR_TYPES: [&str; 8] = [
    "grayscale",
    "invalid",
    "truecolour",
    "indexed-colour",
    "grayscale with alpha",
    "invalid",
    "truecolour with alpha",
    "invalid",
];

/// `fix`: convert a double precision value to fixed point.
// C: pngvalid.c:fix
pub fn fix(d: f64) -> i32 {
    let d = (d * PNG_FP_1 as f64 + 0.5).floor();
    d as i32
}

/// `make_random_bytes`
// C: pngvalid.c:make_random_bytes
pub fn make_random_bytes(seed: &mut [u32; 2], bytes: &mut [u8]) {
    let mut u0 = seed[0];
    let mut u1 = seed[1];
    for b in bytes.iter_mut() {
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

thread_local! {
    static RANDOM_SEED: Cell<[u32; 2]> = const { Cell::new([0x56789abc, 0xd]) };
    static STORE_SEED: Cell<[u32; 2]> = const { Cell::new([0x12345678, 1]) };
    static PALETTE_SEED: Cell<[u32; 2]> = const { Cell::new([0x87654321, 9]) };
}

pub fn make_four_random_bytes(seed: &mut [u32; 2], bytes: &mut [u8]) {
    make_random_bytes(seed, &mut bytes[..4]);
}

// C: pngvalid.c:randomize_bytes
pub fn randomize_bytes(b: &mut [u8]) {
    RANDOM_SEED.with(|c| {
        let mut s = c.get();
        make_random_bytes(&mut s, b);
        c.set(s);
    });
}

pub fn random_byte() -> u8 {
    let mut b = [0u8; 1];
    randomize_bytes(&mut b);
    b[0]
}

pub fn random_u16() -> u16 {
    let mut b = [0u8; 2];
    randomize_bytes(&mut b);
    u16::from_be_bytes(b)
}

pub fn random_u32() -> u32 {
    let mut b = [0u8; 4];
    randomize_bytes(&mut b);
    get_u32(&b)
}

pub fn random_mod(max: u32) -> u32 {
    random_u16() as u32 % max
}

pub fn random_choice() -> i32 {
    (random_byte() & 1) as i32
}

/// `store_pool_mark`: four bytes from the store seed.
pub fn store_pool_mark() -> [u8; 4] {
    let mut mark = [0u8; 4];
    STORE_SEED.with(|c| {
        let mut s = c.get();
        make_four_random_bytes(&mut s, &mut mark);
        c.set(s);
    });
    mark
}

/// `random_32`: a random non-zero 32-bit value.
// C: pngvalid.c:random_32
pub fn random_32() -> u32 {
    loop {
        let mark = store_pool_mark();
        let result = get_u32(&mark);
        if result != 0 {
            return result;
        }
    }
}

pub fn palette_seed_bytes(out: &mut [u8]) {
    PALETTE_SEED.with(|c| {
        let mut s = c.get();
        make_four_random_bytes(&mut s, out);
        c.set(s);
    });
}

/// `FILEID`
pub fn fileid(
    col: u32,
    depth: u32,
    palette: u32,
    interlace: u32,
    width: u32,
    height: u32,
    do_interlace: i32,
) -> u32 {
    col.wrapping_add(depth << 3)
        .wrapping_add(palette << 8)
        .wrapping_add(interlace << 13)
        .wrapping_add(((do_interlace != 0) as u32) << 15)
        .wrapping_add(width << 16)
        .wrapping_add(height << 24)
}

pub fn col_from_id(id: u32) -> u8 {
    (id & 0x7) as u8
}
pub fn depth_from_id(id: u32) -> u8 {
    ((id >> 3) & 0x1f) as u8
}
pub fn palette_from_id(id: u32) -> u32 {
    (id >> 8) & 0x1f
}
pub fn interlace_from_id(id: u32) -> u8 {
    ((id >> 13) & 0x3) as u8
}
pub fn do_interlace_from_id(id: u32) -> i32 {
    ((id >> 15) & 1) as i32
}
pub fn width_from_id(id: u32) -> u32 {
    (id >> 16) & 0xff
}
pub fn height_from_id(id: u32) -> u32 {
    (id >> 24) & 0xff
}

/// `standard_name`
// C: pngvalid.c:standard_name
pub fn standard_name(
    colour_type: u8,
    bit_depth: i32,
    npalette: u32,
    interlace_type: i32,
    w: u32,
    h: u32,
    do_interlace: i32,
) -> String {
    let mut s = String::new();
    s.push_str(COLOUR_TYPES[colour_type as usize]);
    if colour_type == 3 {
        s.push('[');
        s.push_str(&(npalette as i32).to_string());
        s.push(']');
    } else if npalette != 0 {
        s.push_str("+tRNS");
    }
    s.push(' ');
    s.push_str(&bit_depth.to_string());
    s.push_str(" bit");
    if interlace_type != PNG_INTERLACE_NONE {
        s.push_str(" interlaced");
        if do_interlace != 0 {
            s.push_str("(pngvalid)");
        } else {
            s.push_str("(libpng)");
        }
    }
    if w > 0 || h > 0 {
        s.push(' ');
        s.push_str(&(w as i32).to_string());
        s.push('x');
        s.push_str(&(h as i32).to_string());
    }
    s
}

// C: pngvalid.c:standard_name_from_id
pub fn standard_name_from_id(id: u32) -> String {
    standard_name(
        col_from_id(id),
        depth_from_id(id) as i32,
        palette_from_id(id),
        interlace_from_id(id) as i32,
        width_from_id(id),
        height_from_id(id),
        do_interlace_from_id(id),
    )
}

pub const WRITE_BDHI: i32 = 4;
pub const READ_BDHI: i32 = 4;

/// `PALETTE_COUNT`
pub fn palette_count(bit_depth: u8) -> u32 {
    if bit_depth > 4 {
        1
    } else {
        16
    }
}

/// `next_format`
// C: pngvalid.c:next_format
pub fn next_format(
    colour_type: &mut u8,
    bit_depth: &mut u8,
    palette_number: &mut u32,
    low_depth_gray: bool,
    trns: bool,
) -> bool {
    if *bit_depth == 0 {
        *colour_type = 0;
        *bit_depth = if low_depth_gray { 1 } else { 8 };
        *palette_number = 0;
        return true;
    }
    if *colour_type < 4 {
        *palette_number += 1;
        let pn = *palette_number;
        let ct = *colour_type;
        if ((ct == 0 || ct == 2) && trns && pn < 2) || (ct == 3 && pn < palette_count(*bit_depth)) {
            return true;
        }
        *palette_number = 0;
    }
    *bit_depth = bit_depth.wrapping_shl(1);
    if *bit_depth <= 8 || (*colour_type != 3 && *bit_depth <= 16) {
        return true;
    }
    match *colour_type {
        0 => {
            *colour_type = 2;
            *bit_depth = 8;
            true
        }
        2 => {
            *colour_type = 3;
            *bit_depth = 1;
            true
        }
        3 => {
            *colour_type = 4;
            *bit_depth = 8;
            true
        }
        4 => {
            *colour_type = 6;
            *bit_depth = 8;
            true
        }
        _ => false,
    }
}

/// `sample`: the value of a sample of a row.
// C: pngvalid.c:sample
pub fn sample(
    row: &[u8],
    colour_type: u8,
    bit_depth: u8,
    x: u32,
    sample_index: u32,
    swap16: bool,
    littleendian: bool,
) -> u32 {
    let x = x.wrapping_mul(bit_depth as u32);
    let mut bit_index = x;
    if colour_type & 1 == 0 {
        if colour_type & 2 != 0 {
            bit_index = bit_index.wrapping_mul(3);
        }
        if colour_type & 4 != 0 {
            bit_index = bit_index.wrapping_add(x);
        }
        if colour_type & (2 + 4) != 0 {
            bit_index = bit_index.wrapping_add(sample_index * bit_depth as u32);
        }
    }
    let at = (bit_index >> 3) as usize;
    let result = row[at] as u32;
    if bit_depth == 8 {
        return result;
    } else if bit_depth > 8 {
        return if swap16 {
            ((row[at + 1] as u32) << 8) + result
        } else {
            (result << 8) + row[at + 1] as u32
        };
    }
    let mut bit_index = bit_index & 7;
    if !littleendian {
        bit_index = 8 - bit_index - bit_depth as u32;
    }
    (result >> bit_index) & ((1u32 << bit_depth) - 1)
}

/// `pixel_copy`: copy a single pixel between (possibly identical) buffers.
// C: pngvalid.c:pixel_copy
pub fn pixel_copy(
    to: &mut [u8],
    to_index: u32,
    from: &[u8],
    from_index: u32,
    pixel_size: u32,
    littleendian: bool,
) {
    let to_index = to_index * pixel_size;
    let mut from_index = from_index * pixel_size;
    if pixel_size < 8 {
        let dest_mask: u32 = ((1u32 << pixel_size) - 1)
            << (if littleendian {
                to_index & 7
            } else {
                8 - pixel_size - (to_index & 7)
            });
        let dest_byte: u32 = to[(to_index >> 3) as usize] as u32 & !dest_mask;
        let mut source_byte: u32 = from[(from_index >> 3) as usize] as u32;
        from_index &= 7;
        if littleendian {
            if from_index > 0 {
                source_byte >>= from_index;
            }
            if (to_index & 7) > 0 {
                source_byte <<= to_index & 7;
            }
        } else {
            if from_index > 0 {
                source_byte <<= from_index;
            }
            if (to_index & 7) > 0 {
                source_byte >>= to_index & 7;
            }
        }
        to[(to_index >> 3) as usize] = (dest_byte | (source_byte & dest_mask)) as u8;
    } else {
        let n = (pixel_size >> 3) as usize;
        let t = (to_index >> 3) as usize;
        let f = (from_index >> 3) as usize;
        to[t..t + n].copy_from_slice(&from[f..f + n]);
    }
}

/// `pixel_copy` within one buffer (`memmove` semantics).
pub fn pixel_copy_same(
    buf: &mut [u8],
    to_index: u32,
    from_index: u32,
    pixel_size: u32,
    littleendian: bool,
) {
    let copy = buf.to_vec();
    pixel_copy(buf, to_index, &copy, from_index, pixel_size, littleendian);
}

/// `row_copy`: copy a complete row of pixels, taking account of a partial byte at the end.
// C: pngvalid.c:row_copy
pub fn row_copy(to: &mut [u8], from: &[u8], bit_width: u32, littleendian: bool) {
    let n = (bit_width >> 3) as usize;
    to[..n].copy_from_slice(&from[..n]);
    if bit_width & 7 != 0 {
        let mask: u32 = if littleendian {
            0xffu32 << (bit_width & 7)
        } else {
            0xff >> (bit_width & 7)
        };
        to[n] = ((to[n] as u32 & mask) | (from[n] as u32 & !mask)) as u8;
    }
}

/// `pixel_cmp`: 0 if equal, else 1 + the index of the first changed byte.
// C: pngvalid.c:pixel_cmp
pub fn pixel_cmp(pa: &[u8], pb: &[u8], bit_width: u32) -> u32 {
    let n = ((bit_width + 7) >> 3) as usize;
    if pa[..n] == pb[..n] {
        return 0;
    }
    let mut w = 0usize;
    while pa[w] == pb[w] {
        w += 1;
    }
    1 + w as u32
}

/// `interlace_row`: interlace one row for pass `pass` (`buffer` may be `image_row`).
// C: pngvalid.c:interlace_row
pub fn interlace_row(
    buffer: &mut [u8],
    image_row: &[u8],
    pixel_size: u32,
    w: u32,
    pass: u32,
    littleendian: bool,
) {
    let mut xin = png_pass_start_col(pass);
    let xstep = 1u32 << png_pass_col_shift(pass);
    let mut xout = 0;
    while xin < w {
        pixel_copy(buffer, xout, image_row, xin, pixel_size, littleendian);
        xout += 1;
        xin += xstep;
    }
}

/// `interlace_row` with `buffer == imageRow`.
pub fn interlace_row_same(
    buffer: &mut [u8],
    pixel_size: u32,
    w: u32,
    pass: u32,
    littleendian: bool,
) {
    let copy = buffer.to_vec();
    interlace_row(buffer, &copy, pixel_size, w, pass, littleendian);
}

/// `deinterlace_row`
// C: pngvalid.c:deinterlace_row
pub fn deinterlace_row(
    buffer: &mut [u8],
    row: &[u8],
    pixel_size: u32,
    w: u32,
    pass: u32,
    littleendian: bool,
) {
    let mut xout = png_pass_start_col(pass);
    let xstep = 1u32 << png_pass_col_shift(pass);
    let mut xin = 0;
    while xout < w {
        pixel_copy(buffer, xout, row, xin, pixel_size, littleendian);
        xin += 1;
        xout += xstep;
    }
}

pub fn valid_chunktype(mut chunktype: u32) -> bool {
    for _ in 0..4 {
        let c = chunktype & 0xff;
        if !((65..=90).contains(&c) || (97..=122).contains(&c)) {
            return false;
        }
        chunktype >>= 8;
    }
    true
}

pub fn bits_of(mut num: u32) -> u32 {
    let mut b = 0;
    if num & 0xffff0000 != 0 {
        b += 16;
        num >>= 16;
    }
    if num & 0xff00 != 0 {
        b += 8;
        num >>= 8;
    }
    if num & 0xf0 != 0 {
        b += 4;
        num >>= 4;
    }
    if num & 0xc != 0 {
        b += 2;
        num >>= 2;
    }
    if num & 0x2 != 0 {
        b += 1;
        num >>= 1;
    }
    if num != 0 {
        b += 1;
    }
    b
}
