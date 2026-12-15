//! Port of `contrib/tools/pngfix.c`: check, optimise and fix the zlib window bits (the "invalid distance too far
//! back" problem), CRCs and chunk lengths of PNG files, optionally stripping ancillary chunks and re-chunking IDAT.
//!
//! Structure follows the C: a normal libpng read (`Png::read_info` ... `read_end`) whose *read callback* parses the
//! input file itself and hands libpng a corrected byte stream, which it also writes to the optional output file.
//! `longjmp` (`stop()`) is `Err(Jump(code))`; inside libpng it travels as `PngError::longjmp_val`.
//!
//! Stdio emulation: the input file is read into memory when opened (`fgetpos`/`fsetpos` are byte offsets); the
//! output file is written through a 4096-byte buffer like a glibc `FILE`, so write errors surface at the same points.
// C: contrib/tools/pngfix.c

use crate::cutil::*;
use crate::pngfix_usage::USAGE;
use rs_libpng::{ErrorFn, Png, PngError, WarnFn};
use rs_zlib::{
    Inflater, Z_BUF_ERROR, Z_DATA_ERROR, Z_ERRNO, Z_MEM_ERROR, Z_NEED_DICT, Z_NO_FLUSH, Z_OK,
    Z_STREAM_END, Z_STREAM_ERROR, Z_SYNC_FLUSH, Z_VERSION_ERROR,
};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------------------------
// Chunk tags
// ---------------------------------------------------------------------------------------------------------------

const fn tag(a: u8, b: u8, c: u8, d: u8) -> u32 {
    ((a as u32) << 24) | ((b as u32) << 16) | ((c as u32) << 8) | (d as u32)
}

const PNG_IDAT: u32 = tag(73, 68, 65, 84);
const PNG_IEND: u32 = tag(73, 69, 78, 68);
const PNG_IHDR: u32 = tag(73, 72, 68, 82);
const PNG_B_KGD: u32 = tag(98, 75, 71, 68);
const PNG_C_HRM: u32 = tag(99, 72, 82, 77);
const PNG_F_RAC: u32 = tag(102, 82, 65, 99);
const PNG_G_AMA: u32 = tag(103, 65, 77, 65);
const PNG_G_IFG: u32 = tag(103, 73, 70, 103);
const PNG_G_IFT: u32 = tag(103, 73, 70, 116);
const PNG_G_IFX: u32 = tag(103, 73, 70, 120);
const PNG_H_IST: u32 = tag(104, 73, 83, 84);
const PNG_I_CCP: u32 = tag(105, 67, 67, 80);
const PNG_I_TXT: u32 = tag(105, 84, 88, 116);
const PNG_O_FFS: u32 = tag(111, 70, 70, 115);
const PNG_P_CAL: u32 = tag(112, 67, 65, 76);
const PNG_P_HYS: u32 = tag(112, 72, 89, 115);
const PNG_S_BIT: u32 = tag(115, 66, 73, 84);
const PNG_S_CAL: u32 = tag(115, 67, 65, 76);
const PNG_S_PLT: u32 = tag(115, 80, 76, 84);
const PNG_S_RGB: u32 = tag(115, 82, 71, 66);
const PNG_S_TER: u32 = tag(115, 84, 69, 82);
const PNG_T_EXT: u32 = tag(116, 69, 88, 116);
const PNG_T_IME: u32 = tag(116, 73, 77, 69);
const PNG_T_RNS: u32 = tag(116, 82, 78, 83);
const PNG_Z_TXT: u32 = tag(122, 84, 88, 116);

const SIG1: u32 = tag(137, 80, 78, 71);
const SIG2: u32 = tag(13, 10, 26, 10);

fn critical(chunk: u32) -> bool {
    chunk & tag(32, 0, 0, 0) == 0
}

fn safe_to_copy(chunk: u32) -> bool {
    chunk & tag(0, 0, 0, 32) != 0
}

// ---------------------------------------------------------------------------------------------------------------
// 80-bit number handling (arrays of 16-bit digits, little endian)
// ---------------------------------------------------------------------------------------------------------------

// C: pngfix.c:uarb_set
fn uarb_set(result: &mut [u16], mut val: u64) -> i32 {
    let mut ndigits = 0usize;
    while val > 0 {
        result[ndigits] = (val & 0xffff) as u16;
        ndigits += 1;
        val >>= 16;
    }
    ndigits as i32
}

// C: pngfix.c:uarb_copy
fn uarb_copy(to: &mut [u16], from: &[u16], idigits: i32) -> i32 {
    let mut odigits = 0;
    for d in 0..idigits.max(0) as usize {
        to[d] = from[d];
        if to[d] != 0 {
            odigits = d as i32 + 1;
        }
    }
    odigits
}

// C: pngfix.c:uarb_inc
fn uarb_inc(num: &mut [u16], in_digits: i32, add: i32) -> i32 {
    let mut add = add;
    let mut out_digits: i32 = 0;

    while out_digits < in_digits {
        add = add.wrapping_add(i32::from(num[out_digits as usize]));
        num[out_digits as usize] = (add & 0xffff) as u16;
        out_digits += 1;
        add >>= 16;
    }

    while add != 0 && add != -1 {
        num[out_digits as usize] = (add & 0xffff) as u16;
        out_digits += 1;
        add >>= 16;
    }

    if add == 0 {
        while out_digits > 0 && num[out_digits as usize - 1] == 0 {
            out_digits -= 1;
        }
        out_digits // may be 0
    } else {
        // negative result
        while out_digits > 1 && num[out_digits as usize - 1] == 0xffff {
            out_digits -= 1;
        }
        -out_digits
    }
}

// C: pngfix.c:uarb_add32
fn uarb_add32(num: &mut [u16], in_digits: i32, add: u32) -> i32 {
    if in_digits > 0 {
        let d = uarb_inc(num, in_digits, (add & 0xffff) as i32);
        uarb_inc(&mut num[1..], d - 1, (add >> 16) as i32) + 1
    } else {
        uarb_set(num, u64::from(add))
    }
}

// C: pngfix.c:uarb_mult_digit
fn uarb_mult_digit(acc: &mut [u16], a_digits: i32, num: &[u16], n_digits: i32, val: u16) -> i32 {
    if val > 0 && n_digits > 0 {
        let mut carry: u32 = 0;
        let mut out_digits: i32 = 0;

        while out_digits < n_digits || carry > 0 {
            if out_digits < a_digits {
                carry = carry.wrapping_add(u32::from(acc[out_digits as usize]));
            }
            if out_digits < n_digits {
                carry = carry.wrapping_add(u32::from(num[out_digits as usize]) * u32::from(val));
            }
            acc[out_digits as usize] = (carry & 0xffff) as u16;
            out_digits += 1;
            carry >>= 16;
        }

        if out_digits > a_digits {
            return out_digits;
        }
    }
    a_digits
}

// C: pngfix.c:uarb_mult32
fn uarb_mult32(acc: &mut [u16], a_digits: i32, num: &[u16], n_digits: i32, val: u32) -> i32 {
    let mut a_digits = a_digits;
    let mut val = val;
    if n_digits > 0 && val > 0 {
        a_digits = uarb_mult_digit(acc, a_digits, num, n_digits, (val & 0xffff) as u16);
        val >>= 16;
        if val > 0 {
            a_digits = uarb_mult_digit(&mut acc[1..], a_digits - 1, num, n_digits, val as u16) + 1;
        }
        assert!(a_digits > 0);
    }
    a_digits
}

// C: pngfix.c:uarb_shift
fn uarb_shift(inout: &mut [u16], ndigits: i32, right_shift: u32) -> i32 {
    let mut ndigits = ndigits;
    let mut i = ndigits;
    let mut carry: u16 = 0;

    assert!((1..=15).contains(&right_shift));

    loop {
        i -= 1;
        if i < 0 {
            break;
        }
        let v = u32::from(inout[i as usize]);
        let temp = (u32::from(carry) | (v >> right_shift)) as u16;
        carry = ((v << (16 - right_shift)) & 0xffff) as u16;
        inout[i as usize] = temp;
        if i + 1 == ndigits && temp == 0 {
            ndigits = i;
        }
    }
    ndigits
}

// C: pngfix.c:uarb_cmp
fn uarb_cmp(a: &[u16], adigits: i32, b: &[u16], bdigits: i32) -> i32 {
    if adigits < bdigits {
        return -1;
    }
    if adigits > bdigits {
        return 1;
    }
    let mut d = adigits;
    while d > 0 {
        d -= 1;
        if a[d as usize] < b[d as usize] {
            return -1;
        } else if a[d as usize] > b[d as usize] {
            return 1;
        }
    }
    0
}

/// `uarb_printx`
fn uarb_printx(num: &[u16], digits: i32, out: &mut Vec<u8>) {
    let mut digits = digits;
    while digits > 0 {
        digits -= 1;
        if num[digits as usize] > 0 {
            out.extend_from_slice(format!("0x{:x}", num[digits as usize]).as_bytes());
            while digits > 0 {
                digits -= 1;
                out.extend_from_slice(format!("{:04x}", num[digits as usize]).as_bytes());
            }
        } else if digits == 0 {
            out.extend_from_slice(b"0x0");
        }
    }
}

/// `uarb_print`
fn uarb_print(num: &[u16], digits: i32, out: &mut Vec<u8>) {
    // sizeof (unsigned long) == 8 on the reference platform (LP64)
    if digits as usize * 2 > 8 {
        uarb_printx(num, digits, out);
    } else {
        let mut n: u64 = 0;
        let mut d = digits;
        while d > 0 {
            d -= 1;
            n = (n << 16).wrapping_add(u64::from(num[d as usize]));
        }
        out.extend_from_slice(n.to_string().as_bytes());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// CRC (the conditioned-value table implementation of the C)
// ---------------------------------------------------------------------------------------------------------------

const fn make_crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
}

static CRC_TABLE: [u32; 256] = make_crc_table();

// C: pngfix.c:crc_one_byte
fn crc_one_byte(crc: u32, b: i32) -> u32 {
    CRC_TABLE[((crc ^ (b as u32)) & 0xff) as usize] ^ (crc >> 8)
}

// C: pngfix.c:crc_init_4
fn crc_init_4(value: u32) -> u32 {
    let mut crc = CRC_TABLE[(!value >> 24) as usize] ^ 0xff_ffff;
    crc = CRC_TABLE[((crc ^ (value >> 16)) & 0xff) as usize] ^ (crc >> 8);
    crc = CRC_TABLE[((crc ^ (value >> 8)) & 0xff) as usize] ^ (crc >> 8);
    CRC_TABLE[((crc ^ value) & 0xff) as usize] ^ (crc >> 8)
}

// C: pngfix.c:chunk_type_valid
fn chunk_type_valid(c: u32) -> bool {
    let mut c = c;
    c &= !tag(32, 32, 0, 32);
    let mut t = (c & !0x1f1f_1f1fu32) ^ 0x4040_4040;
    c = c.wrapping_sub(tag(65, 65, 65, 65));
    t |= c;
    c = c.wrapping_sub(tag(25, 25, 25, 26));
    t |= !c;
    t & 0xe0e0_e0e0 == 0
}

// ---------------------------------------------------------------------------------------------------------------
// CLEAR() emulation
//
// The C program overwrites every control structure with a deterministic pseudo-random byte sequence (`CLEAR`) when
// it is initialised and when it is finished, to catch uses of dead/uninitialised memory.  A few paths print
// fields that were never set (the chunk type of a file shorter than 8 bytes, the zlib header of a zero-length
// stream), so the *text* of those messages is that sequence.  The generator state is global to the process and
// advances with every CLEAR; every CLEAR site of the C is mirrored here with the C structure's size
// (LP64 glibc layout; `jmp_buf` is 312 bytes on aarch64 and 200 on x86_64).
// ---------------------------------------------------------------------------------------------------------------

const JMP_BUF_SIZE: usize = if cfg!(target_arch = "aarch64") {
    312
} else {
    200
};
const SIZEOF_GLOBAL: usize = 96;
const SIZEOF_IDAT_LIST: usize = 80;
const SIZEOF_FILE: usize = JMP_BUF_SIZE + 152;
const OFFSETOF_FILE_TYPE: usize = JMP_BUF_SIZE + 100;
const SIZEOF_CHUNK: usize = 88;
const SIZEOF_IDAT: usize = 56;
const SIZEOF_ZLIB: usize = 216;
const OFFSETOF_ZLIB_HEADER: usize = 208;

thread_local! {
    static CLEAR_SEED: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0x1234_5678, 0x9abc_def0]) };
    /// IDAT_list blocks allocated so far (the global cache): the embedded head block plus malloc'ed ones.
    static IDAT_NODES: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

/// `make_random_bytes(clear_seed, ...)` for `size` bytes, optionally returning them.
// C: pngfix.c:make_random_bytes / clear
fn clear_impl(size: usize, keep: bool) -> Vec<u8> {
    let mut seed = CLEAR_SEED.with(|c| c.get());
    let (mut u0, mut u1) = (seed[0], seed[1]);
    let mut out = if keep {
        Vec::with_capacity(size)
    } else {
        Vec::new()
    };
    for _ in 0..size {
        let u = ((u0 >> (20 - 8)) ^ ((u1 << 7) | (u0 >> (32 - 7)))) & 0xff;
        u1 <<= 8;
        u1 |= u0 >> 24;
        u0 <<= 8;
        u0 |= u;
        if keep {
            out.push(u as u8);
        }
    }
    seed[0] = u0;
    seed[1] = u1;
    CLEAR_SEED.with(|c| c.set(seed));
    out
}

/// `CLEAR(object)` of an object of `size` bytes (state advance only).
fn clear(size: usize) {
    clear_impl(size, false);
}

/// `CLEAR(object)` when the garbage is going to be inspected.
fn clear_bytes(size: usize) -> Vec<u8> {
    clear_impl(size, true)
}

/// `IDAT_list_extend` for the block holding entry index `n` (the C allocates and CLEARs a block the first time the
/// cache has to grow that far).
fn idat_list_grow_for(n: usize) {
    // blocks 0..k hold 16, 32, 64, ... entries; entry n lives in block k when 16*(2^k-1) <= n < 16*(2^(k+1)-1)
    let mut k = 0usize;
    while n >= 16 * ((1usize << (k + 1)) - 1) {
        k += 1;
    }
    IDAT_NODES.with(|c| {
        while c.get() <= k {
            clear(SIZEOF_IDAT_LIST);
            c.set(c.get() + 1);
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Control information
// ---------------------------------------------------------------------------------------------------------------

const SKIP_NONE: u32 = 0;
const SKIP_BAD_CRC: u32 = 1;
const SKIP_UNSAFE: u32 = 2;
const SKIP_UNUSED: u32 = 3;
const SKIP_TRANSFORM: u32 = 4;
const SKIP_COLOR: u32 = 5;
const SKIP_ALL: u32 = 6;

const TOO_FAR_BACK: i32 = 0x01;
const CRC_ERROR: i32 = 0x02;
const STREAM_ERROR: i32 = 0x04;
const TRUNCATED: i32 = 0x08;
const FILE_ERROR: i32 = 0x10;
const WRITE_ERROR: i32 = 0x20;
const INTERNAL_ERROR: i32 = 0x40;

/// `struct global` (the option part; the IDAT list cache is not needed here)
#[derive(Clone, Default)]
struct Global {
    errors: bool,
    warnings: bool,
    optimize_zlib: bool,
    quiet: u32,   // 2-bit field
    verbose: u32, // 3-bit field
    skip: u32,
    idat_max: u32,
    status_code: i32,
}

// C: pngfix.c:skip_chunk_type
fn skip_chunk_type(global: &Global, type_: u32) -> bool {
    if critical(type_) {
        return false;
    }
    match type_ {
        PNG_T_RNS | PNG_S_BIT => false,
        PNG_G_AMA | PNG_S_RGB => global.skip >= SKIP_ALL,
        PNG_C_HRM | PNG_I_CCP => global.skip >= SKIP_COLOR,
        PNG_B_KGD => global.skip >= SKIP_TRANSFORM,
        PNG_F_RAC | PNG_G_IFG | PNG_G_IFT | PNG_G_IFX | PNG_H_IST | PNG_I_TXT | PNG_O_FFS
        | PNG_P_CAL | PNG_P_HYS | PNG_S_CAL | PNG_S_PLT | PNG_S_TER | PNG_T_EXT | PNG_T_IME
        | PNG_Z_TXT => global.skip >= SKIP_UNUSED,
        _ => {
            if safe_to_copy(type_) {
                global.skip >= SKIP_UNUSED
            } else {
                global.skip >= SKIP_UNSAFE
            }
        }
    }
}

const STATE_SIGNATURE: i32 = 0;
const STATE_CHUNKS: i32 = 1;
const STATE_IDAT: i32 = 2;

// Valid stop codes
const LIBPNG_WARNING_CODE: i32 = 1;
const LIBPNG_ERROR_CODE: i32 = 2;
const ZLIB_ERROR_CODE: i32 = 3;
const INVALID_ERROR_CODE: i32 = 4;
const READ_ERROR_CODE: i32 = 5;
const WRITE_ERROR_CODE: i32 = 6;
const UNEXPECTED_ERROR_CODE: i32 = 7;

/// A `longjmp` to `file->jmpbuf` with the given code.
#[derive(Debug, Clone, Copy)]
struct Jump(i32);

type R<T> = Result<T, Jump>;

const EPIPE_ESPIPE: i32 = 29; // ESPIPE
const ERANGE: i32 = 34;
const EDOM: i32 = 33;
const _: (i32, i32) = (ERANGE, EDOM);

/// `fwrite(.., stdout)`
fn put_out(b: &[u8]) {
    stdout_write(b);
}

// C: pngfix.c:type_char
fn type_char(v: u32) -> u8 {
    if v & 32 != 0 {
        b"!abcdefghijklmnopqrstuvwxyz56789"[(v.wrapping_sub(96) & 31) as usize]
    } else {
        b"@ABCDEFGHIJKLMNOPQRSTUVWXYZ01234"[(v.wrapping_sub(64) & 31) as usize]
    }
}

// C: pngfix.c:type_name
fn type_name_into(type_: u32, out: &mut Vec<u8>) {
    out.push(type_char(type_ >> 24));
    out.push(type_char(type_ >> 16));
    out.push(type_char(type_ >> 8));
    out.push(type_char(type_));
}

/// `emit_string`: spaces become '_', non-printing characters an octal escape (of the *signed* char, as C promotes
/// it to int and `%o` prints it as unsigned).
// C: pngfix.c:emit_string
fn emit_string_into(s: &[u8], out: &mut Vec<u8>) {
    for &c in s {
        if c == 0 {
            break;
        }
        if (33..=126).contains(&c) {
            out.push(c);
        } else if c == b' ' || (9..=13).contains(&c) {
            out.push(b'_');
        } else {
            out.extend_from_slice(format!("\\{:03o}", (c as i8) as i32 as u32).as_bytes());
        }
    }
}

// C: pngfix.c:strcode
fn strcode(code: i32) -> &'static str {
    match code {
        LIBPNG_WARNING_CODE => "warning",
        LIBPNG_ERROR_CODE => "libpng",
        ZLIB_ERROR_CODE => "zlib",
        INVALID_ERROR_CODE => "invalid",
        READ_ERROR_CODE => "read",
        WRITE_ERROR_CODE => "write",
        UNEXPECTED_ERROR_CODE => "unexpected",
        _ => "INVALID",
    }
}

/// `perror(name)` with the given errno
fn perror(name: &[u8], errno: i32) {
    // glibc perror: an empty string prints no prefix
    let mut m = name.to_vec();
    if !name.is_empty() {
        m.extend_from_slice(b": ");
    }
    m.extend_from_slice(strerror_code(errno).as_bytes());
    m.push(b'\n');
    stderr_write(&m);
}

fn errno_of(e: &std::io::Error) -> i32 {
    e.raw_os_error().unwrap_or(5)
}

// ---------------------------------------------------------------------------------------------------------------
// stdio emulation
// ---------------------------------------------------------------------------------------------------------------

/// The input `FILE`: contents slurped at open.
struct InFile {
    data: Vec<u8>,
    pos: usize,
    /// errno of the read failure that ended `data` early (e.g. EISDIR for a directory)
    err: Option<i32>,
    seekable: bool,
}

/// The output `FILE` (4096-byte fully buffered stream).
struct OutFile {
    f: std::fs::File,
    buf: Vec<u8>,
    error: bool,
    errno: i32,
}

const OUT_BUFSIZ: usize = 4096;

impl OutFile {
    fn flush(&mut self) -> Result<(), i32> {
        if !self.buf.is_empty() {
            match self.f.write_all(&self.buf) {
                Ok(()) => self.buf.clear(),
                Err(e) => {
                    self.error = true;
                    self.errno = errno_of(&e);
                    return Err(self.errno);
                }
            }
        }
        Ok(())
    }

    /// `putc`
    fn putc(&mut self, b: u8) -> Result<(), i32> {
        if self.buf.len() >= OUT_BUFSIZ {
            self.flush()?;
        }
        self.buf.push(b);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Per-chunk / IDAT / file structures
// ---------------------------------------------------------------------------------------------------------------

struct Chunk {
    uncompressed_bytes: [u16; 5],
    uncompressed_digits: i32,
    compressed_bytes: [u16; 5],
    compressed_digits: i32,
    chunk_data_pos: u64,
    chunk_length: u32,
    chunk_type: u32,
    write_crc: u32,
    rewrite_offset: u32,
    rewrite_length: i32,
    rewrite_buffer: [u8; 2],
}

/// `struct IDAT`: the C's linked list of length arrays is one flat vector here; `idat_cur`/`idat_count` are the
/// single index `cur`.
struct Idat {
    lengths: Vec<u32>,
    cur: usize,
    idat_index: u32,
    idat_length: u32,
}

struct File {
    global: Global,
    file_name: Vec<u8>,
    out_name: Option<Vec<u8>>,
    status_code: i32,
    read_errno: i32,
    write_errno: i32,
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    compression_method: u8,
    filter_method: u8,
    interlace_method: u8,
    image_bytes: [u16; 5],
    image_digits: i32,
    input: Option<InFile>,
    out: Option<OutFile>,
    data_pos: u64,
    length: u32,
    type_: u32,
    crc: u32,
    read_count: u32,
    write_count: u32,
    state: i32,
    chunk: Option<Chunk>,
    idat: Option<Idat>,
}

/// What `process_chunk` (and so `read_chunk`) decided.
enum Action {
    /// A chunk is ready to be written (the C's `return` out of `process_chunk`).
    Done,
    /// The chunk was skipped; read the next one (the C's tail call to `read_chunk`).
    Again,
}

// C: pngfix.c:pass macros
fn pass_start_row(pass: u32) -> u32 {
    ((1 & !pass) << (3 - (pass >> 1))) & 7
}
fn pass_start_col(pass: u32) -> u32 {
    ((1 & pass) << (3 - ((pass + 1) >> 1))) & 7
}
fn pass_row_shift(pass: u32) -> u32 {
    if pass > 2 {
        (8 - pass) >> 1
    } else {
        3
    }
}
fn pass_col_shift(pass: u32) -> u32 {
    if pass > 1 {
        (7 - pass) >> 1
    } else {
        3
    }
}
fn pass_rows(height: u32, pass: u32) -> u32 {
    (height + (((1 << pass_row_shift(pass)) - 1) - pass_start_row(pass))) >> pass_row_shift(pass)
}
fn pass_cols(width: u32, pass: u32) -> u32 {
    (width + (((1 << pass_col_shift(pass)) - 1) - pass_start_col(pass))) >> pass_col_shift(pass)
}

impl File {
    // C: pngfix.c:file_init (the open part; returns the status code)
    fn open(global: &Global, file_name: &[u8], out_name: Option<&[u8]>) -> (File, i32) {
        let garbage = clear_bytes(SIZEOF_FILE); // CLEAR(*file)
        let gu32 = |off: usize| {
            u32::from_le_bytes([
                garbage[off],
                garbage[off + 1],
                garbage[off + 2],
                garbage[off + 3],
            ])
        };
        let mut file = File {
            global: global.clone(),
            file_name: file_name.to_vec(),
            out_name: out_name.map(|s| s.to_vec()),
            status_code: 0,
            read_errno: 0,
            write_errno: 0,
            width: 0,
            height: 0,
            bit_depth: 0,
            color_type: 0,
            compression_method: 0,
            filter_method: 0,
            interlace_method: 0,
            image_bytes: [0; 5],
            image_digits: 0,
            input: None,
            out: None,
            data_pos: 0,
            length: gu32(OFFSETOF_FILE_TYPE - 4),
            type_: gu32(OFFSETOF_FILE_TYPE),
            crc: gu32(OFFSETOF_FILE_TYPE + 4),
            read_count: 0,
            write_count: gu32(OFFSETOF_FILE_TYPE + 12),
            state: STATE_SIGNATURE,
            chunk: None,
            idat: None,
        };

        let mut infile = match std::fs::File::open(path_of(file_name)) {
            Err(e) => {
                file.read_errno = errno_of(&e);
                file.status_code |= FILE_ERROR;
                perror(file_name, file.read_errno);
                return (file, FILE_ERROR);
            }
            Ok(f) => f,
        };

        if let Some(on) = out_name {
            match std::fs::File::create(path_of(on)) {
                Err(e) => {
                    file.write_errno = errno_of(&e);
                    file.status_code |= WRITE_ERROR;
                    perror(on, file.write_errno);
                    // the input stays open (closed by file_end); nothing is ever read from it
                    file.input = Some(InFile {
                        data: Vec::new(),
                        pos: 0,
                        err: None,
                        seekable: false,
                    });
                    return (file, WRITE_ERROR);
                }
                Ok(f) => {
                    file.out = Some(OutFile {
                        f,
                        buf: Vec::with_capacity(OUT_BUFSIZ),
                        error: false,
                        errno: 0,
                    });
                }
            }
        }

        // The C reads the input lazily, i.e. after the output file was created (and so truncated, if it is the
        // same file).
        let seekable = infile.metadata().map(|m| m.is_file()).unwrap_or(false);
        let mut data = Vec::new();
        let mut err = None;
        if let Err(e) = infile.read_to_end(&mut data) {
            err = Some(errno_of(&e));
        }
        file.input = Some(InFile {
            data,
            pos: 0,
            err,
            seekable,
        });

        (file, 0)
    }

    // C: pngfix.c:file_end
    fn end(&mut self) -> i32 {
        if self.idat.is_some() {
            self.idat_end();
        }
        if self.chunk.is_some() {
            self.chunk_end();
        }

        let mut rc = self.status_code;

        self.input = None;

        if let Some(mut out) = self.out.take() {
            let err = out.flush().is_err() || out.error;
            // fclose: a final flush attempt (nothing left unless the flush above failed)
            let cerr = out.flush().is_err();
            drop(out.f);
            if cerr || err {
                let on = self.out_name.clone().unwrap_or_default();
                perror(&on, out.errno);
                self.emit_error(READ_ERROR_CODE, b"output write error");
                rc |= WRITE_ERROR;
            }
        }
        clear(SIZEOF_FILE); // CLEAR(*file)
        rc
    }

    // C: pngfix.c:emit_error
    fn emit_error(&self, code: i32, what: &[u8]) {
        let (reason, err) = match code {
            LIBPNG_WARNING_CODE => ("libpng warning:", 0),
            LIBPNG_ERROR_CODE => ("libpng error:", 0),
            ZLIB_ERROR_CODE => ("zlib error:", 0),
            INVALID_ERROR_CODE => ("invalid", 0),
            READ_ERROR_CODE => ("read failure:", self.read_errno),
            WRITE_ERROR_CODE => ("write error", self.write_errno),
            UNEXPECTED_ERROR_CODE => (
                "unexpected error:",
                if self.read_errno == 0 {
                    self.write_errno
                } else {
                    self.read_errno
                },
            ),
            _ => ("INVALID (internal error):", 0),
        };
        let mut m = self.file_name.clone();
        m.extend_from_slice(b": ");
        m.extend_from_slice(reason.as_bytes());
        m.push(b' ');
        m.extend_from_slice(what);
        if err != 0 {
            m.extend_from_slice(b" [");
            m.extend_from_slice(strerror_code(err).as_bytes());
            m.push(b']');
        }
        m.push(b'\n');
        stderr_write(&m);
    }

    // C: pngfix.c:log_error
    fn log_error(&self, code: i32, what: &[u8]) {
        if self.global.errors {
            self.emit_error(code, what);
        }
    }

    // C: pngfix.c:current_type
    fn current_type(&self, code: i32) -> u32 {
        if let Some(c) = &self.chunk {
            let mut type_ = c.chunk_type;
            if code <= LIBPNG_ERROR_CODE && type_ == PNG_IDAT && self.write_count == 8 {
                type_ = 0;
            }
            type_
        } else {
            self.type_
        }
    }

    // C: pngfix.c:stop
    fn stop(&mut self, code: i32, what: &[u8]) -> Jump {
        self.log_error(code, what);

        if self.global.quiet < 2 {
            let type_ = if self.chunk.is_some() {
                self.current_type(code)
            } else {
                self.type_
            };
            let mut o = Vec::new();
            if type_ != 0 {
                type_name_into(type_, &mut o);
            } else {
                o.extend_from_slice(b"HEAD");
            }
            o.extend_from_slice(
                format!(" ERR {:02x} {} ", self.status_code, strcode(code)).as_bytes(),
            );
            emit_string_into(strerror_code(self.read_errno).as_bytes(), &mut o);
            o.push(b' ');
            emit_string_into(strerror_code(self.write_errno).as_bytes(), &mut o);
            o.push(b' ');
            emit_string_into(what, &mut o);
            o.push(b' ');
            o.extend_from_slice(&self.file_name);
            o.push(b'\n');
            put_out(&o);
        }

        self.status_code |= FILE_ERROR;
        Jump(code)
    }

    fn stop_invalid(&mut self, what: &[u8]) -> Jump {
        self.stop(INVALID_ERROR_CODE, what)
    }

    // C: pngfix.c:type_message
    fn type_message(&self, type_: u32, what: &[u8]) {
        if self.global.errors {
            let mut o = self.file_name.clone();
            o.extend_from_slice(b": ");
            type_name_into(type_, &mut o);
            o.extend_from_slice(b": ");
            o.extend_from_slice(what);
            o.push(b'\n');
            stderr_write(&o);
        }
    }

    fn chunk_message(&self, what: &[u8]) {
        let t = self.chunk.as_ref().map(|c| c.chunk_type).unwrap_or(0);
        self.type_message(t, what);
    }

    // C: pngfix.c:file_getpos
    fn file_getpos(&mut self) -> R<u64> {
        let inp = self.input.as_ref().expect("input open");
        if !inp.seekable {
            // fgetpos on a pipe fails with ESPIPE; "This is unexpected, so perror it"
            perror(&self.file_name, EPIPE_ESPIPE);
            return Err(self.stop(READ_ERROR_CODE, b"fgetpos"));
        }
        Ok(inp.pos as u64)
    }

    // C: pngfix.c:file_setpos
    fn file_setpos(&mut self, pos: u64) -> R<()> {
        let inp = self.input.as_mut().expect("input open");
        if !inp.seekable {
            perror(&self.file_name, EPIPE_ESPIPE);
            return Err(self.stop(READ_ERROR_CODE, b"fsetpos"));
        }
        inp.pos = pos as usize;
        Ok(())
    }

    // C: pngfix.c:getpos
    fn getpos(&mut self) -> R<()> {
        self.data_pos = self.file_getpos()?;
        Ok(())
    }

    /// `read_byte`: 0..=255 or -1 (EOF) with the status updated.
    // C: pngfix.c:read_byte
    fn read_byte(&mut self) -> i32 {
        let inp = self.input.as_mut().expect("input open");
        if inp.pos < inp.data.len() {
            let b = inp.data[inp.pos];
            inp.pos += 1;
            self.read_count = self.read_count.wrapping_add(1);
            return i32::from(b);
        }
        match inp.err {
            Some(e) => self.read_errno = e,
            None => self.read_errno = 0, // a regular EOF
        }
        self.status_code |= TRUNCATED;
        -1
    }

    // C: pngfix.c:reread_byte
    fn reread_byte(&mut self) -> R<u8> {
        let inp = self.input.as_mut().expect("input open");
        if inp.pos < inp.data.len() {
            let b = inp.data[inp.pos];
            inp.pos += 1;
            Ok(b)
        } else {
            Err(self.stop(UNEXPECTED_ERROR_CODE, b"reread"))
        }
    }

    // C: pngfix.c:reread_4
    fn reread_4(&mut self) -> R<u32> {
        let mut result = 0u32;
        for _ in 0..4 {
            result = (result << 8).wrapping_add(u32::from(self.reread_byte()?));
        }
        Ok(result)
    }

    // C: pngfix.c:skip_12
    fn skip_12(&mut self) -> R<()> {
        let inp = self.input.as_mut().expect("input open");
        if !inp.seekable {
            return Err(self.stop(UNEXPECTED_ERROR_CODE, b"reskip"));
        }
        inp.pos += 12;
        Ok(())
    }

    // C: pngfix.c:write_byte
    fn write_byte(&mut self, b: u8) -> R<()> {
        if let Some(out) = self.out.as_mut() {
            if let Err(errno) = out.putc(b) {
                self.write_errno = errno;
                self.status_code |= WRITE_ERROR;
                return Err(self.stop(WRITE_ERROR_CODE, b"write byte"));
            }
        }
        self.write_count = self.write_count.wrapping_add(1);
        Ok(())
    }

    // C: pngfix.c:read_4
    fn read_4(&mut self, pu: &mut u32) -> u32 {
        let mut i = 0u32;
        let mut val = 0u32;
        loop {
            let ch = self.read_byte();
            if ch == -1 {
                return i;
            }
            val = (val << 8).wrapping_add(ch as u32);
            i += 1;
            if i >= 4 {
                break;
            }
        }
        *pu = val;
        i
    }

    // C: pngfix.c:crc_read_many
    fn crc_read_many(&mut self, length: u32) -> bool {
        let mut length = length;
        if length > 0 {
            let mut crc = self.crc;
            loop {
                let ch = self.read_byte();
                if ch == -1 {
                    return false;
                }
                crc = crc_one_byte(crc, ch);
                length -= 1;
                if length == 0 {
                    break;
                }
            }
            self.crc = crc;
        }
        true
    }

    // C: pngfix.c:calc_image_size
    fn calc_image_size(&mut self) -> R<()> {
        let mut pd = u16::from(self.bit_depth);

        let bad_depth = match self.color_type {
            0 => !matches!(pd, 1 | 2 | 4 | 8 | 16),
            3 => !matches!(pd, 1 | 2 | 4 | 8),
            2 => {
                let bad = pd != 8 && pd != 16;
                if !bad {
                    pd = pd.wrapping_mul(3);
                }
                bad
            }
            4 => {
                let bad = pd != 8 && pd != 16;
                if !bad {
                    pd = pd.wrapping_mul(2);
                }
                bad
            }
            6 => {
                let bad = pd != 8 && pd != 16;
                if !bad {
                    pd = pd.wrapping_mul(4);
                }
                bad
            }
            _ => return Err(self.stop_invalid(b"IHDR: colour type")),
        };
        if bad_depth {
            return Err(self.stop_invalid(b"IHDR: bit depth"));
        }

        if self.width < 1 || self.width > 0x7fff_ffff {
            return Err(self.stop_invalid(b"IHDR: width"));
        } else if self.height < 1 || self.height > 0x7fff_ffff {
            return Err(self.stop_invalid(b"IHDR: height"));
        } else if self.compression_method != 0 {
            return Err(self.stop_invalid(b"IHDR: compression method"));
        } else if self.filter_method != 0 {
            return Err(self.stop_invalid(b"IHDR: filter method"));
        }

        match self.interlace_method {
            1 => {
                // PNG_INTERLACE_ADAM7
                let mut image_digits = 0;
                let mut row_width = [0u16; 2];
                let mut row_bytes = [0u16; 3];
                for pass in 0..=6u32 {
                    let pw = pass_cols(self.width, pass);
                    if pw > 0 {
                        // calculate 1+((pw*pd+7)>>3) in row_bytes
                        let a = uarb_set(&mut row_bytes, 7);
                        let n = uarb_set(&mut row_width, u64::from(pw));
                        let mut digits = uarb_mult_digit(&mut row_bytes, a, &row_width, n, pd);
                        digits = uarb_shift(&mut row_bytes, digits, 3);
                        digits = uarb_inc(&mut row_bytes, digits, 1);

                        image_digits = uarb_mult32(
                            &mut self.image_bytes,
                            image_digits,
                            &row_bytes,
                            digits,
                            pass_rows(self.height, pass),
                        );
                    }
                }
                self.image_digits = image_digits;
            }
            0 => {
                // PNG_INTERLACE_NONE
                let mut row_width = [0u16; 2];
                let mut row_bytes = [0u16; 3];
                let a = uarb_set(&mut row_bytes, 7);
                let n = uarb_set(&mut row_width, u64::from(self.width));
                let mut digits = uarb_mult_digit(&mut row_bytes, a, &row_width, n, pd);
                digits = uarb_shift(&mut row_bytes, digits, 3);
                digits = uarb_inc(&mut row_bytes, digits, 1);
                self.image_digits =
                    uarb_mult32(&mut self.image_bytes, 0, &row_bytes, digits, self.height);
            }
            _ => return Err(self.stop_invalid(b"IHDR: interlace method")),
        }

        assert!(self.image_digits >= 1 && self.image_digits <= 5);
        Ok(())
    }

    // C: pngfix.c:chunk_init (via the allocator)
    fn chunk_init(&mut self) {
        assert!(self.chunk.is_none());
        clear(SIZEOF_CHUNK);
        self.chunk = Some(Chunk {
            uncompressed_bytes: [0; 5],
            uncompressed_digits: 0,
            compressed_bytes: [0; 5],
            compressed_digits: 0,
            chunk_data_pos: self.data_pos,
            chunk_length: self.length,
            chunk_type: self.type_,
            write_crc: 0,
            rewrite_offset: 0,
            rewrite_length: 0,
            rewrite_buffer: [0; 2],
        });
    }

    // C: pngfix.c:IDAT_init
    fn idat_init(&mut self) {
        assert!(self.chunk.is_none());
        assert!(self.idat.is_none());
        clear(SIZEOF_IDAT);
        self.chunk_init();
        self.idat = Some(Idat {
            lengths: Vec::new(),
            cur: 0,
            idat_index: 0,
            idat_length: 0,
        });
    }

    // C: pngfix.c:IDAT_end
    fn idat_end(&mut self) {
        self.idat = None;
        clear(SIZEOF_IDAT);
        assert!(self.chunk.is_some());
        self.chunk_end();
        self.state = STATE_CHUNKS;
    }

    // C: pngfix.c:chunk_end
    fn chunk_end(&mut self) {
        self.chunk = None;
        clear(SIZEOF_CHUNK);
    }

    // C: pngfix.c:setpos
    fn setpos(&mut self) -> R<()> {
        self.read_count = 8;
        let pos = self.chunk.as_ref().expect("chunk").chunk_data_pos;
        self.file_setpos(pos)
    }

    // C: pngfix.c:process_zTXt_iCCP
    fn process_ztxt_iccp(&mut self) -> R<bool> {
        assert!(self.chunk.is_some() && self.idat.is_none());
        let mut length = self.chunk.as_ref().expect("chunk").chunk_length;
        let mut index = 0u32;
        self.setpos()?;

        while length >= 9 {
            length -= 1;
            index += 1;
            if self.reread_byte()? == 0 {
                // keyword null terminator
                index += 1;
                self.reread_byte()?; // compression method
                return self.zlib_check(index);
            }
        }

        self.chunk_message(b"too short");
        Ok(false) // skip
    }

    // C: pngfix.c:process_iTXt
    fn process_itxt(&mut self) -> R<bool> {
        assert!(self.chunk.is_some() && self.idat.is_none());
        let mut length = self.chunk.as_ref().expect("chunk").chunk_length;
        let mut index = 0u32;
        self.setpos()?;

        'outer: while length >= 5 {
            length -= 1;
            index += 1;
            if self.reread_byte()? == 0 {
                // keyword null terminator
                length -= 1;
                index += 1;
                if self.reread_byte()? == 0 {
                    return Ok(true); // uncompressed text: nothing to check
                }

                length -= 1;
                index += 1;
                self.reread_byte()?; // compression method

                // Skip the language tag (null terminated).
                while length >= 9 {
                    length -= 1;
                    index += 1;
                    if self.reread_byte()? == 0 {
                        // Skip the translated keyword
                        while length >= 8 {
                            length -= 1;
                            index += 1;
                            if self.reread_byte()? == 0 {
                                return self.zlib_check(index);
                            }
                        }
                    }
                }

                // Ran out of bytes in the compressed case.
                break 'outer;
            }
        }

        self.log_error(INVALID_ERROR_CODE, b"iTXt chunk length");
        Ok(false) // skip
    }

    /// `rechunk_length`
    // C: pngfix.c:rechunk_length
    fn rechunk_length(&self, start: bool) -> u32 {
        let idat = self.idat.as_ref().expect("idat");
        let len = self.global.idat_max;

        if len == 0 {
            // use original chunk lengths
            if start {
                return idat.idat_length; // use the cache
            }
            assert!(
                idat.idat_index == idat.idat_length && idat.idat_length == idat.lengths[idat.cur]
            );
            // Return length of the *next* chunk
            let next = idat.cur + 1;
            assert!(next < idat.lengths.len());
            idat.lengths[next]
        } else {
            // The chunk size is the lesser of idat_max and the number of remaining bytes.
            let mut have = idat.idat_length.wrapping_sub(idat.idat_index);
            if len > have {
                for &l in &idat.lengths[idat.cur + 1..] {
                    have = have.wrapping_add(l);
                    if len <= have {
                        return len;
                    }
                }
                return have;
            }
            len
        }
    }

    // C: pngfix.c:process_IDAT
    fn process_idat(&mut self) -> R<bool> {
        assert!(self.idat.is_some() && self.chunk.is_some());

        let clen = self.chunk.as_ref().expect("chunk").chunk_length;
        idat_list_grow_for(self.idat.as_ref().expect("idat").lengths.len());
        self.idat.as_mut().expect("idat").lengths.push(clen);

        // The type of the next chunk was recorded in the file control structure by the caller.
        if self.type_ == PNG_IDAT {
            return Ok(false); // skip this for the moment
        }

        // This is the final IDAT chunk, so run the tests.
        self.setpos()?;

        if self.zlib_check(0)? {
            let ch = self.chunk.as_ref().expect("chunk");
            let cmp = uarb_cmp(
                &self.image_bytes,
                self.image_digits,
                &ch.uncompressed_bytes,
                ch.uncompressed_digits,
            );

            if cmp < 0 {
                self.type_message(PNG_IDAT, b"extra uncompressed data");
            } else if cmp > 0 {
                return Err(self.stop(LIBPNG_ERROR_CODE, b"IDAT: uncompressed data too small"));
            }

            // Return the stream to the start of the first IDAT chunk.
            self.setpos()?;

            {
                let idat = self.idat.as_mut().expect("idat");
                idat.cur = 0;
                idat.idat_length = idat.lengths[0];
                idat.idat_index = 0;
            }

            // Update the chunk length to the correct value for the IDAT chunk:
            let l = self.rechunk_length(true);
            self.chunk.as_mut().expect("chunk").chunk_length = l;

            // Change the state to writing IDAT chunks
            self.state = STATE_IDAT;
            Ok(true)
        } else {
            // Failure to decompress the IDAT stream; give up.
            Err(self.stop(ZLIB_ERROR_CODE, b"could not uncompress IDAT"))
        }
    }

    // C: pngfix.c:zlib_check
    fn zlib_check(&mut self, offset: u32) -> R<bool> {
        // Record the start of the LZ data to allow a re-read.
        let start_pos = self.file_getpos()?;

        // First test the existing (file) window bits:
        let (mut zlib, ok) = Zlib::init(self, 0, offset);
        if ok {
            let mut min_bits;
            let mut max_bits;

            // The first run using the existing window bits.
            let mut rc = zlib.run(self)?;

            match rc {
                ZLIB_TOO_FAR_BACK => {
                    self.status_code |= TOO_FAR_BACK;
                    min_bits = zlib.window_bits + 1;
                    max_bits = 15;
                }
                ZLIB_STREAM_END_RC => {
                    if !self.global.optimize_zlib
                        && zlib.window_bits == zlib.file_bits
                        && !zlib.cksum
                    {
                        // The trivial case where the stream is ok and optimization was not requested.
                        zlib.end(self);
                        return Ok(true);
                    }

                    max_bits = max_window_bits(&zlib.uncompressed_bytes, zlib.uncompressed_digits);
                    if zlib.ok_bits < max_bits {
                        max_bits = zlib.ok_bits;
                    }
                    min_bits = 8;

                    if zlib.cksum {
                        self.chunk_message(b"zlib checksum");
                    }
                }
                ZLIB_OK_RC => {
                    // Truncated stream; unrecoverable
                    zlib.msg = Some("[truncated]".to_string());
                    zlib.message(self, false);
                    zlib.end(self);
                    return Ok(false);
                }
                _ => {
                    zlib.end(self);
                    return Ok(false);
                }
            }

            // Optimize window bits or fix a too-far-back error.
            while min_bits < max_bits || max_bits < zlib.ok_bits {
                let test_bits = (min_bits + max_bits) >> 1;

                if zlib.reset(self, test_bits) {
                    self.file_setpos(start_pos)?;
                    rc = zlib.run(self)?;

                    match rc {
                        ZLIB_TOO_FAR_BACK => {
                            min_bits = test_bits + 1;
                            if min_bits > max_bits {
                                // The stream really is damaged: a distance code addresses bytes before the start.
                                assert!(test_bits == 15);
                                if zlib.msg.is_none() {
                                    zlib.msg = Some("invalid distance too far back".to_string());
                                }
                                zlib.message(self, false);
                                zlib.end(self);
                                return Ok(false);
                            }
                        }
                        ZLIB_STREAM_END_RC => {
                            max_bits = test_bits;
                        }
                        _ => {
                            zlib.end(self);
                            return Ok(false);
                        }
                    }
                } else {
                    zlib.end(self);
                    return Ok(false);
                }
            }

            assert!(zlib.ok_bits == max_bits);
            zlib.end(self);
            Ok(true)
        } else {
            zlib.end(self);
            Ok(false)
        }
    }

    // C: pngfix.c:process_chunk
    fn process_chunk(&mut self, file_crc: u32, next_length: u32, next_type: u32) -> R<Action> {
        let type_ = self.type_;

        if self.global.verbose > 1 {
            let mut o = b"  ".to_vec();
            type_name_into(self.type_, &mut o);
            o.extend_from_slice(
                format!(
                    " {} 0x{:08x} 0x{:08x}\n",
                    self.length,
                    self.crc ^ 0xffff_ffff,
                    file_crc
                )
                .as_bytes(),
            );
            stderr_write(&o);
        }

        // The basic structure seems correct but the CRC may not match
        if (self.crc ^ 0xffff_ffff) != file_crc {
            self.status_code |= CRC_ERROR;

            if self.global.skip != SKIP_BAD_CRC {
                self.type_message(type_, b"bad CRC");
            } else if critical(type_) {
                return Err(self.stop(READ_ERROR_CODE, b"bad CRC in critical chunk"));
            } else {
                self.type_message(type_, b"skipped: bad CRC");
                return self.skip_chunk(next_length, next_type);
            }
        }

        // Check for other 'skip' cases
        if skip_chunk_type(&self.global, type_) {
            return self.skip_chunk(next_length, next_type);
        }

        if type_ != PNG_IDAT {
            self.chunk_init();
        } else if self.idat.is_none() {
            self.idat_init();
        } else {
            // The chunk length must be updated for process_IDAT
            let l = self.length;
            let ch = self.chunk.as_mut().expect("chunk");
            assert!(ch.chunk_type == PNG_IDAT);
            ch.chunk_length = l;
        }

        // Record the 'next' information too
        self.length = next_length;
        self.type_ = next_type;
        self.getpos()?;

        {
            let ch = self.chunk.as_mut().expect("chunk");
            ch.rewrite_length = 0;
            ch.rewrite_offset = 0;
        }
        match type_ {
            PNG_IHDR => {
                let chunk_length = self.chunk.as_ref().expect("chunk").chunk_length;
                if chunk_length != 13 {
                    return Err(self.stop_invalid(b"IHDR length"));
                }

                self.setpos()?;
                self.width = self.reread_4()?;
                self.height = self.reread_4()?;
                self.bit_depth = self.reread_byte()?;
                self.color_type = self.reread_byte()?;
                self.compression_method = self.reread_byte()?;
                self.filter_method = self.reread_byte()?;
                self.interlace_method = self.reread_byte()?;

                self.calc_image_size()?;
                return Ok(Action::Done);
            }
            PNG_Z_TXT | PNG_I_CCP => {
                if self.process_ztxt_iccp()? {
                    return Ok(Action::Done);
                }
                self.chunk_end();
                let p = self.data_pos;
                self.file_setpos(p)?;
            }
            PNG_I_TXT => {
                if self.process_itxt()? {
                    return Ok(Action::Done);
                }
                self.chunk_end();
                let p = self.data_pos;
                self.file_setpos(p)?;
            }
            PNG_IDAT => {
                if self.process_idat()? {
                    return Ok(Action::Done);
                }
                assert!(next_type == PNG_IDAT);
            }
            _ => return Ok(Action::Done),
        }

        // Control reaches this point if the chunk must be skipped.
        Ok(Action::Again)
    }

    fn skip_chunk(&mut self, next_length: u32, next_type: u32) -> R<Action> {
        self.length = next_length;
        self.type_ = next_type;
        self.getpos()?;
        Ok(Action::Again)
    }

    // C: pngfix.c:sync_stream
    fn sync_stream(&mut self) -> R<Action> {
        self.status_code |= STREAM_ERROR;

        if self.global.verbose != 0 {
            let mut o = b" SYNC ".to_vec();
            type_name_into(self.type_, &mut o);
            o.push(b'\n');
            stderr_write(&o);
        }

        // Return to the start of the chunk data
        let p = self.data_pos;
        self.file_setpos(p)?;
        self.read_count = 8;

        let mut file_crc = 0u32;
        if self.read_4(&mut file_crc) == 4 {
            // else completely truncated
            let type_ = self.type_;
            let mut crc = crc_init_4(type_);
            let mut buffer = [0u8; 8];
            let mut nread = 0u32;
            let mut nused = 0u32;

            let mut length = 0u32;
            while length <= 0x7fff_ffff {
                if (crc ^ 0xffff_ffff) == file_crc {
                    if type_ == PNG_IEND {
                        self.length = length;
                        return self.process_chunk(file_crc, 0, 0);
                    } else {
                        // Need 8 bytes
                        while nread < 8 + nused {
                            let ch = self.read_byte();
                            if ch == -1 {
                                return Err(self.stop(READ_ERROR_CODE, b"damaged PNG stream"));
                            }
                            buffer[(nread & 7) as usize] = ch as u8;
                            nread += 1;
                        }

                        // Prevent overflow
                        nread -= nused & !7;
                        nused -= nused & !7;

                        // Examine the 8 bytes for a valid chunk header.
                        let next_length = get32(&buffer, nused);
                        if next_length < 0x7fff_ffff {
                            let next_type = get32(&buffer, nused + 4);
                            if chunk_type_valid(next_type) {
                                self.read_count = self.read_count.wrapping_sub(8);
                                return self.process_chunk(file_crc, next_length, next_type);
                            }
                        }
                    }
                }

                let ch: u32 = if nread <= nused {
                    let c = self.read_byte();
                    if c == -1 {
                        return Err(self.stop(READ_ERROR_CODE, b"damaged PNG stream"));
                    }
                    c as u32
                } else {
                    nused += 1;
                    u32::from(buffer[(nused & 7) as usize])
                };

                crc = crc_one_byte(crc, (file_crc >> 24) as i32);
                file_crc = (file_crc << 8).wrapping_add(ch);
                length += 1;
            }
        }

        Err(self.stop(READ_ERROR_CODE, b"damaged PNG stream"))
    }

    // C: pngfix.c:read_chunk
    fn read_chunk(&mut self) -> R<()> {
        loop {
            match self.read_chunk_once()? {
                Action::Done => return Ok(()),
                Action::Again => continue,
            }
        }
    }

    fn read_chunk_once(&mut self) -> R<Action> {
        let length = self.length;
        let type_ = self.type_;

        if type_ == 0 {
            return Err(self.stop(UNEXPECTED_ERROR_CODE, b"read beyond IEND"));
        }

        if self.global.verbose > 2 {
            let mut o = b"   ".to_vec();
            type_name_into(type_, &mut o);
            o.extend_from_slice(format!(" {}\n", length).as_bytes());
            stderr_write(&o);
        }

        self.crc = crc_init_4(type_);
        if self.crc_read_many(length) {
            let mut file_crc = 0u32;
            let mut nread = self.read_4(&mut file_crc);

            if nread == 4 {
                if type_ != PNG_IEND {
                    let mut next_length = 0u32;
                    nread += self.read_4(&mut next_length);
                    if nread == 8 && next_length <= 0x7fff_ffff {
                        let mut next_type = 0u32;
                        nread += self.read_4(&mut next_type);

                        if nread == 12 && chunk_type_valid(next_type) {
                            self.read_count = self.read_count.wrapping_sub(8);
                            return self.process_chunk(file_crc, next_length, next_type);
                        }
                    }
                } else {
                    return self.process_chunk(file_crc, 0, 0);
                }
            }
        }

        // The stream seems invalid or damaged in some way.
        self.sync_stream()
    }

    /// The libpng read callback: return `buf.len()` bytes of the corrected stream.
    // C: pngfix.c:read_callback
    fn read_callback(&mut self, buf: &mut [u8]) -> R<()> {
        let mut count = buf.len();
        let mut idx = 0usize;

        if count == 0 {
            return Err(self.stop(UNEXPECTED_ERROR_CODE, b"read callback for 0 bytes"));
        }

        // The callback always reads ahead by 8 bytes - the signature or chunk header.
        if self.read_count < 8 {
            assert!(self.read_count == 0);
            assert!(self.status_code & TRUNCATED == 0);

            let mut l = self.length;
            self.read_4(&mut l);
            self.length = l;

            if self.read_count == 4 {
                let mut t = self.type_;
                self.read_4(&mut t);
                self.type_ = t;
            }

            if self.read_count < 8 {
                assert!(self.status_code & TRUNCATED != 0);
                return Err(self.stop(READ_ERROR_CODE, b"not a PNG (too short)"));
            }

            if self.state == STATE_SIGNATURE {
                if self.length != SIG1 || self.type_ != SIG2 {
                    return Err(self.stop(LIBPNG_ERROR_CODE, b"not a PNG (signature)"));
                }
                self.write_count = 0;
            } else {
                assert!(self.state == STATE_CHUNKS);
                if self.length != 13 || self.type_ != PNG_IHDR {
                    return Err(self.stop(LIBPNG_ERROR_CODE, b"not a PNG (IHDR)"));
                }
                self.getpos()?;
            }
        }

        // Retrieve previous state
        let mut have_chunk = self.chunk.is_some();
        let (mut length, mut type_) = match &self.chunk {
            Some(c) => (c.chunk_length, c.chunk_type),
            None => (self.length, self.type_),
        };

        loop {
            let mut b: u32;

            // Complete the read of a chunk
            if self.state != STATE_SIGNATURE && !have_chunk {
                assert!(self.read_count == 8);
                assert!(self.idat.is_none());
                self.read_chunk()?;
                let c = self
                    .chunk
                    .as_ref()
                    .expect("read_chunk instantiates a chunk");
                have_chunk = true;
                length = c.chunk_length;
                type_ = c.chunk_type;

                // And start writing the new chunk.
                self.write_count = 0;
            }

            let wc = self.write_count;
            if wc <= 7 {
                b = match wc {
                    0 => length >> 24,
                    1 => length >> 16,
                    2 => length >> 8,
                    3 => length,
                    4 => type_ >> 24,
                    5 => type_ >> 16,
                    6 => type_ >> 8,
                    _ => type_,
                };
            } else {
                if wc == 8 {
                    // The header has been written.
                    if self.state == STATE_SIGNATURE {
                        assert!(length == SIG1 && type_ == SIG2);
                        self.read_count = 0; // Forces a header read
                        self.state = STATE_CHUNKS; // IHDR: checked above
                        return self.read_callback(&mut buf[idx..]);
                    } else {
                        assert!(have_chunk);
                        self.chunk.as_mut().expect("chunk").write_crc = crc_init_4(type_);
                        if self.state != STATE_IDAT && length > 0 {
                            self.setpos()?;
                        }
                    }
                }

                assert!(have_chunk);

                match self.write_count.wrapping_sub(length) {
                    8..=10 => {
                        let wcrc = self.chunk.as_ref().expect("chunk").write_crc;
                        b = match self.write_count.wrapping_sub(length) {
                            8 => wcrc >> 24,
                            9 => wcrc >> 16,
                            _ => wcrc >> 8,
                        };
                        b ^= 0xff; // conditioning
                    }
                    11 => {
                        let wcrc = self.chunk.as_ref().expect("chunk").write_crc;
                        b = wcrc;

                        if self.global.verbose > 2 {
                            let mut o = b"   ".to_vec();
                            type_name_into(type_, &mut o);
                            o.extend_from_slice(
                                format!(" {} 0x{:08x}\n", length, wcrc ^ 0xffff_ffff).as_bytes(),
                            );
                            stderr_write(&o);
                        }

                        let more_idat = self.state == STATE_IDAT && {
                            let idat = self.idat.as_ref().expect("idat");
                            idat.idat_index < idat.idat_length || idat.cur + 1 < idat.lengths.len()
                        };
                        if more_idat {
                            // Write another IDAT chunk.
                            let l = self.rechunk_length(false);
                            length = l;
                            self.chunk.as_mut().expect("chunk").chunk_length = l;
                            assert!(type_ == PNG_IDAT);
                            self.write_count = 0;
                            self.write_count = self.write_count.wrapping_sub(1);
                        // fake out the increment below
                        } else {
                            let ch = self.chunk.as_ref().expect("chunk");
                            if ch.rewrite_length > 0 || ch.rewrite_offset > 0 {
                                return Err(self.stop(UNEXPECTED_ERROR_CODE, b"pending rewrite"));
                            }

                            self.read_count = 8;
                            let p = self.data_pos;
                            self.file_setpos(p)?;

                            if self.idat.is_none() {
                                self.chunk_end();
                            } else {
                                self.idat_end();
                            }
                            have_chunk = false;
                        }
                        b ^= 0xff;
                    }
                    _ => {
                        if self.state == STATE_IDAT {
                            // Read an IDAT byte from the input stream of IDAT chunks.
                            loop {
                                let idat = self.idat.as_mut().expect("idat");
                                if idat.idat_index < idat.idat_length {
                                    break;
                                }
                                assert!(idat.idat_index == idat.idat_length);
                                idat.cur += 1;
                                if idat.cur >= idat.lengths.len() {
                                    return Err(self
                                        .stop(UNEXPECTED_ERROR_CODE, b"read beyond end of IDAT"));
                                }
                                idat.idat_index = 0;
                                idat.idat_length = idat.lengths[idat.cur];
                                self.skip_12()?;
                            }
                            self.idat.as_mut().expect("idat").idat_index += 1;
                        }

                        // Read the byte from the stream.
                        b = u32::from(self.reread_byte()?);

                        // If the byte must be rewritten handle that here
                        let ch = self.chunk.as_mut().expect("chunk");
                        if ch.rewrite_length > 0 {
                            if ch.rewrite_offset > 0 {
                                ch.rewrite_offset -= 1;
                            } else {
                                b = u32::from(ch.rewrite_buffer[0]);
                                ch.rewrite_buffer[0] = ch.rewrite_buffer[1];
                                ch.rewrite_length -= 1;
                            }
                        }

                        ch.write_crc = crc_one_byte(ch.write_crc, b as i32);
                    }
                }
            }

            // Write one byte
            b &= 0xff;
            buf[idx] = b as u8;
            idx += 1;
            count -= 1;
            self.write_byte(b as u8)?;
            if count == 0 {
                break;
            }
        }
        Ok(())
    }
}

// C: pngfix.c:get32
fn get32(buffer: &[u8; 8], offset: u32) -> u32 {
    (u32::from(buffer[(offset & 7) as usize]) << 24)
        .wrapping_add(u32::from(buffer[((offset + 1) & 7) as usize]) << 16)
        .wrapping_add(u32::from(buffer[((offset + 2) & 7) as usize]) << 8)
        .wrapping_add(u32::from(buffer[((offset + 3) & 7) as usize]))
}

// ---------------------------------------------------------------------------------------------------------------
// zlib control
// ---------------------------------------------------------------------------------------------------------------

const ZLIB_TOO_FAR_BACK: i32 = -1;
const ZLIB_OK_RC: i32 = 0;
const ZLIB_STREAM_END_RC: i32 = 1;
const ZLIB_FATAL: i32 = 2;

struct Zlib {
    rewrite_offset: u32,
    compressed_bytes: [u16; 5],
    compressed_digits: i32,
    uncompressed_bytes: [u16; 5],
    uncompressed_digits: i32,
    file_bits: i32,
    ok_bits: i32,
    cksum: bool,
    inf: Option<Inflater>,
    msg: Option<String>,
    extra_bytes: u32,
    state: i32,
    rc: i32,
    window_bits: i32,
    header: [u8; 2],
}

// C: pngfix.c:max_window_bits
fn max_window_bits(size: &[u16], ndigits: i32) -> i32 {
    if ndigits > 1 {
        return 15;
    }
    let cb = size[0];
    if cb > 16384 {
        return 15;
    }
    if cb > 8192 {
        return 14;
    }
    if cb > 4096 {
        return 13;
    }
    if cb > 2048 {
        return 12;
    }
    if cb > 1024 {
        return 11;
    }
    if cb > 512 {
        return 10;
    }
    if cb > 256 {
        return 9;
    }
    8
}

impl Zlib {
    // C: pngfix.c:zlib_init
    fn init(file: &File, window_bits: i32, offset: u32) -> (Zlib, bool) {
        let garbage = clear_bytes(SIZEOF_ZLIB); // CLEAR(*zlib)
        let mut z = Zlib {
            rewrite_offset: offset,
            compressed_bytes: [0; 5],
            compressed_digits: 0,
            uncompressed_bytes: [0; 5],
            uncompressed_digits: 0,
            file_bits: 24,
            ok_bits: 16, // unset
            cksum: false,
            inf: None,
            msg: None,
            extra_bytes: 0,
            state: -1,
            rc: 0,
            window_bits,
            header: [
                garbage[OFFSETOF_ZLIB_HEADER],
                garbage[OFFSETOF_ZLIB_HEADER + 1],
            ],
        };

        match Inflater::new(0) {
            Ok(i) => {
                z.inf = Some(i);
                z.rc = Z_OK;
                z.state = 0; // initialized
                (z, true)
            }
            Err(rc) => {
                z.rc = rc;
                z.message(file, true);
                (z, false)
            }
        }
    }

    fn flevel(&self) -> &'static str {
        match self.header[1] >> 6 {
            0 => "supfast",
            1 => "stdfast",
            2 => "default",
            _ => "maximum",
        }
    }

    // C: pngfix.c:zlib_rc
    fn rc_str(&self) -> &'static str {
        match self.rc {
            Z_OK => "Z_OK",
            Z_STREAM_END => "Z_STREAM_END",
            Z_NEED_DICT => "Z_NEED_DICT",
            Z_ERRNO => "Z_ERRNO",
            Z_STREAM_ERROR => "Z_STREAM_ERROR",
            Z_DATA_ERROR => "Z_DATA_ERROR",
            Z_MEM_ERROR => "Z_MEM_ERROR",
            Z_BUF_ERROR => "Z_BUF_ERROR",
            Z_VERSION_ERROR => "Z_VERSION_ERROR",
            _ => "Z_*INVALID_RC*",
        }
    }

    // C: pngfix.c:zlib_message
    fn message(&self, file: &File, unexpected: bool) {
        if file.global.errors {
            let reason = self
                .msg
                .clone()
                .unwrap_or_else(|| "[no message]".to_string());
            let mut o = file.file_name.clone();
            o.extend_from_slice(b": ");
            type_name_into(
                file.chunk.as_ref().map(|c| c.chunk_type).unwrap_or(0),
                &mut o,
            );
            o.extend_from_slice(
                format!(
                    ": {}zlib error: {} ({}) ({})\n",
                    if unexpected { "unexpected " } else { "" },
                    self.rc,
                    self.rc_str(),
                    reason
                )
                .as_bytes(),
            );
            stderr_write(&o);
        }
    }

    // C: pngfix.c:zlib_end
    fn end(&mut self, file: &File) {
        if file.global.quiet == 0 {
            let chunk_type = file.chunk.as_ref().map(|c| c.chunk_type).unwrap_or(0);
            let mut o = Vec::new();
            if self.ok_bits < 16 {
                let reason = if self.cksum {
                    "CHK"
                } else if self.ok_bits > self.file_bits {
                    "TFB"
                } else if self.ok_bits == self.file_bits {
                    "OK "
                } else {
                    "OPT"
                };
                type_name_into(chunk_type, &mut o);
                o.extend_from_slice(
                    format!(
                        " {} {} {} {} ",
                        reason,
                        self.flevel(),
                        self.file_bits,
                        self.ok_bits
                    )
                    .as_bytes(),
                );
                uarb_print(&self.compressed_bytes, self.compressed_digits, &mut o);
                o.push(b' ');
                uarb_print(&self.uncompressed_bytes, self.uncompressed_digits, &mut o);
                o.push(b' ');
                o.extend_from_slice(&file.file_name);
                o.push(b'\n');
            } else {
                type_name_into(chunk_type, &mut o);
                o.extend_from_slice(
                    format!(
                        " SKP {} {} {} ",
                        self.flevel(),
                        self.file_bits,
                        self.rc_str()
                    )
                    .as_bytes(),
                );
                uarb_print(&self.compressed_bytes, self.compressed_digits, &mut o);
                o.push(b' ');
                emit_string_into(
                    self.msg.as_deref().unwrap_or("[no_message]").as_bytes(),
                    &mut o,
                );
                o.push(b' ');
                o.extend_from_slice(&file.file_name);
                o.push(b'\n');
            }
            put_out(&o);
        }

        if self.state >= 0 {
            self.rc = self.inf.take().map(|i| i.end()).unwrap_or(Z_OK);
            if self.rc != Z_OK {
                self.message(file, true);
            }
        }
        clear(SIZEOF_ZLIB); // CLEAR(*zlib)
    }

    // C: pngfix.c:zlib_reset
    fn reset(&mut self, file: &File, window_bits: i32) -> bool {
        assert!(self.state >= 0);
        self.window_bits = window_bits;
        self.compressed_digits = 0;
        self.uncompressed_digits = 0;
        self.state = 0;
        self.rc = self.inf.as_mut().expect("inflater").reset2(0);
        self.msg = None; // inflateReset clears strm->msg
        if self.rc != Z_OK {
            self.message(file, true);
            return false;
        }
        true
    }

    // C: pngfix.c:zlib_advance
    fn advance(&mut self, file: &mut File, nbytes: u32) -> R<i32> {
        let mut state = self.state;
        let mut endrc = ZLIB_OK_RC;
        let mut in_bytes = 0u32;

        assert!(state >= 0);

        // z.avail_in after the last call (the C reads it after the loop)
        let mut avail_in: u32 = 0;

        while in_bytes < nbytes && endrc == ZLIB_OK_RC {
            let mut b_in = file.reread_byte()?;

            match state {
                0 => {
                    // first header byte
                    let file_bits = 8 + i32::from(b_in >> 4);
                    let new_bits = self.window_bits;

                    self.file_bits = file_bits;

                    if new_bits == 0 {
                        self.window_bits = if file_bits > 15 { 15 } else { file_bits };
                    } else if new_bits != file_bits {
                        // rewrite required
                        b_in = ((i32::from(b_in & 0xf)) + ((new_bits - 8) << 4)) as u8;
                    }

                    self.header[0] = b_in;
                    self.state = 1;
                    state = 1;
                }
                1 => {
                    // second header byte
                    let mut b2 = i32::from(b_in & 0xe0);
                    b2 += 0x1f - ((i32::from(self.header[0]) << 8) + b2) % 0x1f;

                    if i32::from(b_in) != b2 {
                        if self.file_bits == self.window_bits {
                            self.cksum = true;
                        }
                        b_in = b2 as u8;
                    }

                    self.header[1] = b_in;
                    self.state = 2;
                    state = 2;
                }
                _ => {}
            }

            // z.next_in = &bIn; avail_in = 1; next_out = &bOut; avail_out = 0
            avail_in = 1;
            let mut avail_out: u32 = 0;
            let mut flush = Z_NO_FLUSH;
            let mut out_bytes: u32 = 0;
            let mut b_out = [0u8; 1];

            loop {
                if endrc != ZLIB_OK_RC {
                    break;
                }
                let input: &[u8] = if avail_in == 1 {
                    std::slice::from_ref(&b_in)
                } else {
                    &[]
                };
                let (rc, consumed, produced) = {
                    let inf = self.inf.as_mut().expect("inflater");
                    let out: &mut [u8] = &mut b_out[..avail_out as usize];
                    let r = inf.inflate(input, out, flush);
                    self.msg = inf.msg();
                    r
                };
                self.rc = rc;
                avail_in -= consumed as u32;
                avail_out -= produced as u32;
                out_bytes = out_bytes.wrapping_sub(avail_out);

                let mut cont = false;
                match self.rc {
                    Z_BUF_ERROR => {
                        if avail_out == 0 {
                            cont = true; // Try another output byte.
                        } else if avail_in == 0 {
                            // Try another input byte
                        } else {
                            // Both avail_out and avail_in are 1 yet zlib returned no progress.
                            self.message(file, true);
                            endrc = ZLIB_FATAL;
                        }
                    }
                    Z_OK => {
                        assert!(avail_out == 0 || avail_in == 0);
                        cont = true;
                    }
                    Z_STREAM_END => {
                        self.state = 3; // end of stream
                        endrc = ZLIB_STREAM_END_RC;
                    }
                    Z_NEED_DICT => {
                        self.message(file, false);
                        endrc = ZLIB_FATAL;
                    }
                    Z_DATA_ERROR
                        if self.msg.as_deref() == Some("invalid distance too far back") =>
                    {
                        endrc = ZLIB_TOO_FAR_BACK;
                    }
                    _ => {
                        self.message(file, false);
                        endrc = ZLIB_FATAL;
                    }
                }

                if cont && endrc == ZLIB_OK_RC {
                    // for-loop step: flush = Z_SYNC_FLUSH, next_out = &bOut, avail_out = 1, ++out_bytes
                    flush = Z_SYNC_FLUSH;
                    avail_out = 1;
                    out_bytes = out_bytes.wrapping_add(1);
                    continue;
                }
                break;
            }

            // Keep a running count of output byte produced:
            self.uncompressed_digits = uarb_add32(
                &mut self.uncompressed_bytes,
                self.uncompressed_digits,
                out_bytes,
            );

            assert!(avail_in == 0 || endrc != ZLIB_OK_RC);

            in_bytes = in_bytes.wrapping_add(1 - avail_in);
        }

        assert!(in_bytes == nbytes || endrc != ZLIB_OK_RC);

        // Update the running total of input bytes consumed
        self.compressed_digits = uarb_add32(
            &mut self.compressed_bytes,
            self.compressed_digits,
            in_bytes.wrapping_sub(avail_in),
        );

        // At the end of the stream update the chunk with the accumulated information if it is an improvement:
        if endrc == ZLIB_STREAM_END_RC && self.window_bits < self.ok_bits {
            let chunk_ref = file.chunk.as_mut().expect("chunk");
            chunk_ref.uncompressed_digits = uarb_copy(
                &mut chunk_ref.uncompressed_bytes,
                &self.uncompressed_bytes,
                self.uncompressed_digits,
            );
            chunk_ref.compressed_digits = uarb_copy(
                &mut chunk_ref.compressed_bytes,
                &self.compressed_bytes,
                self.compressed_digits,
            );
            chunk_ref.rewrite_buffer[0] = self.header[0];
            chunk_ref.rewrite_buffer[1] = self.header[1];

            if self.window_bits != self.file_bits || self.cksum {
                chunk_ref.rewrite_offset = self.rewrite_offset;
                chunk_ref.rewrite_length = 2;
            } else {
                chunk_ref.rewrite_offset = 0;
                chunk_ref.rewrite_length = 0;
            }

            if in_bytes < nbytes {
                file.chunk_message(b"extra compressed data");
            }

            self.extra_bytes = nbytes.wrapping_sub(in_bytes);
            self.ok_bits = self.window_bits;
        }

        Ok(endrc)
    }

    // C: pngfix.c:zlib_run
    fn run(&mut self, file: &mut File) -> R<i32> {
        self.extra_bytes = 0;

        if file.idat.is_some() {
            assert!(self.rewrite_offset == 0);
            let mut skip = false;
            let mut i = 0usize;

            loop {
                let n = file.idat.as_ref().expect("idat").lengths.len();
                if i >= n {
                    // At the end of the compressed data and Z_STREAM_END was not seen.
                    return Ok(ZLIB_OK_RC);
                }

                if skip {
                    // Skip CRC and next IDAT header
                    file.skip_12()?;
                }
                skip = true;

                let len = file.idat.as_ref().expect("idat").lengths[i];
                let rc = self.advance(file, len)?;

                match rc {
                    ZLIB_OK_RC => {}
                    ZLIB_STREAM_END_RC => {
                        // There may be extra chunks; if one of them is not zero length output a message.
                        if file.global.errors && self.extra_bytes == 0 {
                            let any = file.idat.as_ref().expect("idat").lengths[i + 1..]
                                .iter()
                                .any(|&l| l > 0);
                            if any {
                                file.chunk_message(b"extra compressed data");
                            }
                        }

                        // Terminate the list at the current position, reducing the length of the last IDAT too.
                        let idat = file.idat.as_mut().expect("idat");
                        idat.lengths[i] = idat.lengths[i].wrapping_sub(self.extra_bytes);
                        idat.lengths.truncate(i + 1);
                        return Ok(rc);
                    }
                    _ => return Ok(rc),
                }
                i += 1;
            }
        } else {
            let (clen, _) = {
                let c = file.chunk.as_ref().expect("chunk");
                (c.chunk_length, ())
            };
            assert!(self.rewrite_offset < clen);

            let rc = self.advance(file, clen - self.rewrite_offset)?;

            let c = file.chunk.as_mut().expect("chunk");
            c.chunk_length = c.chunk_length.wrapping_sub(self.extra_bytes);
            Ok(rc)
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// libpng glue
// ---------------------------------------------------------------------------------------------------------------

// C: pngfix.c:read_png
fn read_png(ctl: &Rc<RefCell<File>>) -> i32 {
    let c_err = Rc::clone(ctl);
    let c_warn = Rc::clone(ctl);
    let c_read = Rc::clone(ctl);

    let error_fn: ErrorFn = Box::new(move |_png: &mut Png, msg: &[u8]| -> Option<i32> {
        let mut f = c_err.borrow_mut();
        let j = f.stop(LIBPNG_ERROR_CODE, msg);
        Some(j.0)
    });
    let warn_fn: WarnFn = Box::new(move |_png: &mut Png, msg: &[u8]| -> Option<i32> {
        let f = c_warn.borrow();
        if f.global.warnings {
            f.emit_error(LIBPNG_WARNING_CODE, msg);
        }
        None
    });

    let mut png = match Png::create_read_struct("1.6.59", 0, Some(error_fn), Some(warn_fn)) {
        Some(p) => p,
        None => {
            let mut f = ctl.borrow_mut();
            f.log_error(LIBPNG_ERROR_CODE, b"OOM allocating png_struct");
            f.status_code |= INTERNAL_ERROR;
            return LIBPNG_ERROR_CODE;
        }
    };

    let verbose = ctl.borrow().global.verbose != 0;

    let result: Result<(), PngError> = (|| {
        png.set_user_limits(0x7fff_ffff, 0x7fff_ffff);
        png.set_chunk_cache_max(0);
        png.set_chunk_malloc_max(0);

        png.set_read_fn(
            0,
            Some(Box::new(
                move |_png: &mut Png, data: &mut [u8]| -> rs_libpng::Result<()> {
                    let mut f = c_read.borrow_mut();
                    f.read_callback(data).map_err(|j| PngError {
                        message: Vec::new(),
                        longjmp_val: j.0,
                    })
                },
            )),
        );

        let mut info = match png.create_info_struct() {
            Some(i) => i,
            None => return Err(png.error("OOM allocating info structure")),
        };

        if verbose {
            stderr_write(b" INFO\n");
        }

        png.read_info(&mut info)?;

        {
            let height = png.get_image_height(&info);
            let passes = png.set_interlace_handling();

            png.start_read_image()?;

            for _pass in 0..passes {
                let mut y = height;
                // NOTE: this skips asking libpng to return either version of the image row, but libpng still
                // reads the rows.
                while y > 0 {
                    y -= 1;
                    png.read_row(None, None)?;
                }
            }
        }

        if verbose {
            stderr_write(b" END\n");
        }

        // Make sure to read to the end of the file:
        png.read_end(Some(&mut info))?;
        Ok(())
    })();

    match result {
        Ok(()) => 0,
        Err(e) => e.longjmp_val,
    }
}

// C: pngfix.c:one_file
fn one_file(global: &Global, file_name: &[u8], out_name: Option<&[u8]>) -> i32 {
    if global.verbose != 0 {
        let mut m = b"FILE ".to_vec();
        m.extend_from_slice(file_name);
        m.extend_from_slice(b" -> ");
        m.extend_from_slice(out_name.unwrap_or(b"<none>"));
        m.push(b'\n');
        stderr_write(&m);
    }

    let (file, mut rc) = File::open(global, file_name, out_name);
    let ctl = Rc::new(RefCell::new(file));

    if rc == 0 {
        rc = read_png(&ctl);
    }

    let mut f = ctl.borrow_mut();
    let end_rc = f.end();
    rc |= end_rc;
    let _ = rc;
    // file_end accumulates the file's status into the global status code
    end_rc
}

// C: pngfix.c:usage
fn usage(prog: &[u8]) -> ! {
    let mut o = b"Usage: ".to_vec();
    o.extend_from_slice(prog);
    o.extend_from_slice(b" {[options] png-file}\n");
    for l in USAGE {
        if let Some(s) = l {
            o.extend_from_slice(s.as_bytes());
        }
        o.push(b'\n');
    }
    stderr_write(&o);
    exit(255)
}

/// `atol` (base 10, leading white space, sign, saturating like glibc's `strtol`)
fn atol(s: &[u8]) -> i64 {
    let mut i = 0;
    while i < s.len() && (s[i] == b' ' || (9..=13).contains(&s[i])) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut v: i128 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = v * 10 + i128::from(s[i] - b'0');
        if v > i128::from(i64::MAX) + 1 {
            v = i128::from(i64::MAX) + 1;
        }
        i += 1;
    }
    if neg {
        v = -v;
    }
    v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

const FILENAME_MAX: usize = 4096;

fn cstr(b: &[u8]) -> &[u8] {
    match b.iter().position(|&c| c == 0) {
        Some(p) => &b[..p],
        None => b,
    }
}

/// `main`: returns the exit code.
// C: pngfix.c:main
pub fn main_with_args(args: &[Vec<u8>]) -> i32 {
    let prog: &[u8] = args.first().map(|v| v.as_slice()).unwrap_or(b"");
    let mut global = Global::default();
    clear(SIZEOF_GLOBAL); // global_init: CLEAR(*global)
    clear(SIZEOF_IDAT_LIST); // IDAT_list_init: CLEAR(*list)

    // Output name selection state of the C `main`.
    #[derive(Clone)]
    enum Out {
        None,
        Explicit(Vec<u8>),
        Temp,
    }
    let mut outfile = Out::None;
    let mut suffix: Option<Vec<u8>> = None;
    let mut prefix: Option<Vec<u8>> = None;
    let mut temp_name = vec![0u8; FILENAME_MAX + 1];
    let mut done = 0;

    let too_long =
        |prefix: &Option<Vec<u8>>, arg: &[u8], suffix: &Option<Vec<u8>>, with_prefix: bool| {
            let mut m = prog.to_vec();
            m.extend_from_slice(b": output file name too long: ");
            if with_prefix {
                m.extend_from_slice(prefix.as_deref().unwrap_or(b"(null)"));
            }
            m.extend_from_slice(arg);
            m.extend_from_slice(suffix.as_deref().unwrap_or(b""));
            m.push(b'\n');
            stderr_write(&m);
        };

    for arg in args.iter().skip(1) {
        let a: &[u8] = arg;

        if a == b"--debug" {
            global.errors = true;
            global.warnings = true;
            global.quiet = 0;
            global.verbose = 7;
        } else if a.starts_with(b"--max=") {
            global.idat_max = atol(&a[6..]) as u32;
            if global.skip < SKIP_UNSAFE {
                global.skip = SKIP_UNSAFE;
            }
        } else if a == b"--max" {
            global.idat_max = 0x7fff_ffff;
            if global.skip < SKIP_UNSAFE {
                global.skip = SKIP_UNSAFE;
            }
        } else if a == b"--optimize" || a == b"-o" {
            global.optimize_zlib = true;
        } else if a.starts_with(b"--out=") {
            outfile = Out::Explicit(cstr(&a[6..]).to_vec());
        } else if a.starts_with(b"--suffix=") {
            suffix = Some(cstr(&a[9..]).to_vec());
        } else if a.starts_with(b"--prefix=") {
            prefix = Some(cstr(&a[9..]).to_vec());
        } else if a == b"--strip=none" {
            global.skip = SKIP_NONE;
        } else if a == b"--strip=crc" {
            global.skip = SKIP_BAD_CRC;
        } else if a == b"--strip=unsafe" {
            global.skip = SKIP_UNSAFE;
        } else if a == b"--strip=unused" {
            global.skip = SKIP_UNUSED;
        } else if a == b"--strip=transform" {
            global.skip = SKIP_TRANSFORM;
        } else if a == b"--strip=color" {
            global.skip = SKIP_COLOR;
        } else if a == b"--strip=all" {
            global.skip = SKIP_ALL;
        } else if a == b"--errors" || a == b"-e" {
            global.errors = true;
        } else if a == b"--warnings" || a == b"-w" {
            global.warnings = true;
        } else if a == b"--quiet" || a == b"-q" {
            global.quiet = if global.quiet != 0 { 2 } else { 1 };
        } else if a == b"--verbose" || a == b"-v" {
            global.verbose = (global.verbose + 1) & 7; // 3-bit field
        } else if a.first() == Some(&b'-') {
            usage(prog);
        } else {
            let a = cstr(a);
            let mut outlen = a.len();

            if outlen > FILENAME_MAX {
                too_long(&prefix, a, &suffix, true);
                global.status_code |= WRITE_ERROR;
                continue;
            }

            if matches!(outfile, Out::None) {
                // else this takes precedence: consider the prefix/suffix options
                if let Some(p) = &prefix {
                    let prefixlen = p.len();
                    if prefixlen + outlen > FILENAME_MAX {
                        too_long(&prefix, a, &suffix, true);
                        global.status_code |= WRITE_ERROR;
                        continue;
                    }
                    temp_name[..prefixlen].copy_from_slice(p);
                    temp_name[prefixlen..prefixlen + outlen].copy_from_slice(a);
                    outlen += prefixlen;
                    outfile = Out::Temp;
                } else if suffix.is_some() {
                    temp_name[..outlen].copy_from_slice(a);
                }

                temp_name[outlen] = 0;

                if let Some(s) = &suffix {
                    let suffixlen = s.len();
                    if outlen + suffixlen > FILENAME_MAX {
                        too_long(&prefix, a, &suffix, false);
                        global.status_code |= WRITE_ERROR;
                        continue;
                    }
                    temp_name[outlen..outlen + suffixlen].copy_from_slice(s);
                    outlen += suffixlen;
                    temp_name[outlen] = 0;
                    outfile = Out::Temp;
                }
            }

            let out_bytes: Option<Vec<u8>> = match &outfile {
                Out::None => None,
                Out::Explicit(v) => Some(v.clone()),
                Out::Temp => Some(cstr(&temp_name).to_vec()),
            };
            global.status_code |= one_file(&global, a, out_bytes.as_deref());
            done += 1;
            outfile = Out::None;
        }
    }

    if done == 0 {
        usage(prog);
    }

    global.status_code
}
