//! Rust port of `contrib/libtests/pngimage.c`: test the `png_read_png` / `png_write_png` interfaces. Each file given
//! on the command line is cached in memory, read with no transform, written back, read again and compared; then every
//! "active" transform (or, with `--exhaustive`, every combination of them) is applied on read, undone on write where
//! possible and the result is compared with the original.
//!
//! The C error handling (`display_log` -> `longjmp` to `do_test`) is a `Result<_, Jump>` propagated with `?`; libpng's
//! `png_error()` reaches it through the error callback, which returns the jump level (the Rust core then returns the
//! `PngError` carrying that value up to the call site).
//!
//! Two points where the C reads uninitialised memory are given defined values here (documented; the C results are
//! only reproducible when malloc returns zeroed memory, which the diff test arranges for the C side):
//! * the cached-file buffers are 1024-byte blocks that are kept between files, a read that straddles the end of the
//!   file returns whatever the rest of the last block holds (zero for a fresh block, stale bytes of an earlier, bigger
//!   file otherwise): the same block structure is modelled by [`Buf`];
//! * `sig_bits[8]` in the SHIFT check is indexed up to 9 for 16-bit RGBA and read uninitialised for the other 16-bit
//!   types: it is a zero-initialised 16-byte array here.
// C: contrib/libtests/pngimage.c
#![allow(
    clippy::too_many_arguments,
    clippy::needless_late_init,
    clippy::needless_range_loop
)] // mirrors the C

use png_progs::common::{self, err_bytes};
use png_progs::out;
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::io::Read;
use std::rc::Rc;

// ---- the transform table -----------------------------------------------------------------------------------------

const CHUNK_NONE: u32 = 0;
const CHUNK_SBIT: u32 = PNG_INFO_sBIT;
const CHUNK_TRNS: u32 = PNG_INFO_tRNS;
const COLOR_MASK_X: u8 = 0;
const COLOR_MASK_P: u8 = PNG_COLOR_MASK_PALETTE;
const COLOR_MASK_C: u8 = PNG_COLOR_MASK_COLOR;
const COLOR_MASK_A: u8 = PNG_COLOR_MASK_ALPHA;
const BD_ALL: u8 = 1 + 2 + 4 + 8 + 16;
const BD_PAL: u8 = 1 + 2 + 4 + 8;
const BD_LOW: u8 = 1 + 2 + 4;
const BD_16: u8 = 16;
const BD_TRUE: u8 = 8 + 16;
const TRANSFORM_R: u8 = 1;
const TRANSFORM_W: u8 = 2;
const TRANSFORM_RW: u8 = 3;

// C: pngimage.c:struct transform_info
struct TransformInfo {
    name: &'static str,
    transform: i32,
    valid_chunks: u32,
    color_mask_required: u8,
    color_mask_absent: u8,
    bit_depths: u8,
    when: u8,
}

const fn t(
    name: &'static str,
    transform: i32,
    chunk: u32,
    req: u8,
    absent: u8,
    bd: u8,
    when: u8,
) -> TransformInfo {
    TransformInfo {
        name,
        transform,
        valid_chunks: chunk,
        color_mask_required: req,
        color_mask_absent: absent,
        bit_depths: bd,
        when,
    }
}

/// Every `PNG_READ_*` / `PNG_WRITE_*` transform option is supported in both configurations.
static TRANSFORM_INFO: [TransformInfo; 20] = [
    t(
        "STRIP_16",
        PNG_TRANSFORM_STRIP_16,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_X,
        BD_16,
        TRANSFORM_R,
    ),
    t(
        "STRIP_ALPHA",
        PNG_TRANSFORM_STRIP_ALPHA,
        CHUNK_NONE,
        COLOR_MASK_A,
        COLOR_MASK_X,
        BD_ALL,
        TRANSFORM_R,
    ),
    t(
        "PACKING",
        PNG_TRANSFORM_PACKING,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_X,
        BD_LOW,
        TRANSFORM_RW,
    ),
    t(
        "PACKSWAP",
        PNG_TRANSFORM_PACKSWAP,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_X,
        BD_LOW,
        TRANSFORM_RW,
    ),
    t(
        "EXPAND",
        PNG_TRANSFORM_EXPAND,
        CHUNK_NONE,
        COLOR_MASK_P,
        COLOR_MASK_X,
        BD_ALL,
        TRANSFORM_R,
    ),
    t(
        "EXPAND",
        PNG_TRANSFORM_EXPAND,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_C,
        BD_ALL,
        TRANSFORM_R,
    ),
    t(
        "EXPAND",
        PNG_TRANSFORM_EXPAND,
        CHUNK_TRNS,
        COLOR_MASK_X,
        COLOR_MASK_A,
        BD_ALL,
        TRANSFORM_R,
    ),
    t(
        "INVERT_MONO",
        PNG_TRANSFORM_INVERT_MONO,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_C,
        BD_ALL,
        TRANSFORM_RW,
    ),
    t(
        "SHIFT",
        PNG_TRANSFORM_SHIFT,
        CHUNK_SBIT,
        COLOR_MASK_X,
        COLOR_MASK_X,
        BD_ALL,
        TRANSFORM_RW,
    ),
    t(
        "BGR",
        PNG_TRANSFORM_BGR,
        CHUNK_NONE,
        COLOR_MASK_C,
        COLOR_MASK_P,
        BD_TRUE,
        TRANSFORM_RW,
    ),
    t(
        "SWAP_ALPHA",
        PNG_TRANSFORM_SWAP_ALPHA,
        CHUNK_NONE,
        COLOR_MASK_A,
        COLOR_MASK_X,
        BD_TRUE,
        TRANSFORM_RW,
    ),
    t(
        "SWAP_ENDIAN",
        PNG_TRANSFORM_SWAP_ENDIAN,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_P,
        BD_16,
        TRANSFORM_RW,
    ),
    t(
        "INVERT_ALPHA",
        PNG_TRANSFORM_INVERT_ALPHA,
        CHUNK_NONE,
        COLOR_MASK_A,
        COLOR_MASK_X,
        BD_TRUE,
        TRANSFORM_RW,
    ),
    t(
        "STRIP_FILLER_BEFORE",
        PNG_TRANSFORM_STRIP_FILLER_BEFORE,
        CHUNK_NONE,
        COLOR_MASK_A,
        COLOR_MASK_P,
        BD_TRUE,
        TRANSFORM_W,
    ),
    t(
        "STRIP_FILLER_AFTER",
        PNG_TRANSFORM_STRIP_FILLER_AFTER,
        CHUNK_NONE,
        COLOR_MASK_A,
        COLOR_MASK_P,
        BD_TRUE,
        TRANSFORM_W,
    ),
    t(
        "GRAY_TO_RGB",
        PNG_TRANSFORM_GRAY_TO_RGB,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_C,
        BD_ALL,
        TRANSFORM_R,
    ),
    t(
        "GRAY_TO_RGB",
        PNG_TRANSFORM_GRAY_TO_RGB,
        CHUNK_NONE,
        COLOR_MASK_P,
        COLOR_MASK_X,
        BD_ALL,
        TRANSFORM_R,
    ),
    t(
        "EXPAND_16",
        PNG_TRANSFORM_EXPAND_16,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_X,
        BD_PAL,
        TRANSFORM_R,
    ),
    t(
        "EXPAND_16",
        PNG_TRANSFORM_EXPAND_16,
        CHUNK_TRNS,
        COLOR_MASK_X,
        COLOR_MASK_A,
        BD_16,
        TRANSFORM_R,
    ),
    t(
        "SCALE_16",
        PNG_TRANSFORM_SCALE_16,
        CHUNK_NONE,
        COLOR_MASK_X,
        COLOR_MASK_X,
        BD_16,
        TRANSFORM_R,
    ),
];

fn tinfo() -> &'static [TransformInfo] {
    &TRANSFORM_INFO
}

// C: pngimage.c:known_bad_combos
const KNOWN_BAD_COMBOS: [[i32; 2]; 1] = [[PNG_TRANSFORM_SHIFT | PNG_TRANSFORM_INVERT_ALPHA, 0]];

fn is_combo(transforms: i32) -> bool {
    (transforms & transforms.wrapping_sub(1)) != 0
}

fn first_transform(transforms: i32) -> i32 {
    transforms.isolate_lowest_one()
}

// C: pngimage.c:is_bad_combo
fn is_bad_combo(transforms: i32) -> bool {
    for k in KNOWN_BAD_COMBOS.iter() {
        let combo = k[0];
        if (combo & transforms) == combo && (transforms & k[1]) == 0 {
            return true;
        }
    }
    false
}

// C: pngimage.c:transform_name
fn transform_name(t: i32) -> &'static str {
    let t = t.isolate_lowest_one();
    for ti in tinfo() {
        if (ti.transform & t) != 0 {
            return ti.name;
        }
    }
    "invalid transform"
}

/// `(read_transforms, write_transforms, rw_transforms)` of `validate_T`.
// C: pngimage.c:validate_T
fn validate_t() -> (u32, u32, u32) {
    let (mut r, mut w) = (0u32, 0u32);
    for ti in tinfo() {
        if ti.when & TRANSFORM_R != 0 {
            r |= ti.transform as u32;
        }
        if ti.when & TRANSFORM_W != 0 {
            w |= ti.transform as u32;
        }
    }
    (r, w, r & w)
}

// ---- file data handling ---------------------------------------------------------------------------------------

const BUFSZ: usize = 1024;

/// The block list of the C (`struct buffer`): 1024-byte blocks that survive from one file to the next, the file data
/// is the first `total` bytes; bytes after `total` in the last block are whatever an earlier file left there.
// C: pngimage.c:struct buffer
#[derive(Default)]
struct Buf {
    store: Vec<u8>,
    total: usize,
    pos: usize,
}

impl Buf {
    /// `buffer_start_write`
    fn start_write(&mut self) {
        self.total = 0;
    }
    /// `buffer_start_read`
    fn start_read(&mut self) {
        self.pos = 0;
    }
    /// `buffer_from_file` once the file is in memory (does the equivalent of `buffer_start_write`).
    fn load(&mut self, data: &[u8]) {
        let need = (data.len() / BUFSZ + 1) * BUFSZ;
        if self.store.len() < need {
            self.store.resize(need, 0);
        }
        self.store[..data.len()].copy_from_slice(data);
        self.total = data.len();
    }
    /// `buffer_write`
    fn write(&mut self, data: &[u8]) {
        let end = self.total + data.len();
        let need = end.div_ceil(BUFSZ) * BUFSZ;
        if self.store.len() < need {
            self.store.resize(need, 0);
        }
        self.store[self.total..end].copy_from_slice(data);
        self.total = end;
    }
    /// `buffer_read`: `Err(remaining)` is "file truncated (%lu bytes)".
    fn read(&mut self, data: &mut [u8]) -> std::result::Result<(), usize> {
        let mut done = 0usize;
        let mut size = data.len();
        while size > 0 {
            if self.pos >= self.total {
                return Err(size);
            }
            let mut avail = BUFSZ - (self.pos % BUFSZ);
            if avail > size {
                avail = size;
            }
            for k in 0..avail {
                data[done + k] = self.store.get(self.pos + k).copied().unwrap_or(0);
            }
            self.pos += avail;
            size -= avail;
            done += avail;
        }
        Ok(())
    }
}

// ---- error levels and display_log -------------------------------------------------------------------------------

const VERBOSE: i32 = 0;
const INFORMATION: i32 = 1;
const WARNINGS: i32 = 2;
const LIBPNG_WARNING: i32 = 3;
const APP_WARNING: i32 = 4;
const ERRORS: i32 = 5;
const APP_FAIL: i32 = 6;
const LIBPNG_ERROR: i32 = 7;
const LIBPNG_BUG: i32 = 8;
const APP_ERROR: i32 = 9;
const QUIET: i32 = 10;
const USER_ERROR: i32 = 11;
const INTERNAL_ERROR: i32 = 12;
const LEVEL_MASK: u32 = 0xf;

const EXHAUSTIVE: u32 = 0x010;
const STRICT: u32 = 0x020;
const LOG: u32 = 0x040;
const CONTINUE: u32 = 0x080;
const SKIP_BUGS: u32 = 0x100;
const LOG_SKIPPED: u32 = 0x200;
const FIND_BAD_COMBOS: u32 = 0x400;
const LIST_COMBOS: u32 = 0x800;

fn result_strict(r: u32) -> bool {
    (r & !((1u32 << WARNINGS) - 1)) == 0
}
fn result_relaxed(r: u32) -> bool {
    (r & !((1u32 << ERRORS) - 1)) == 0
}

/// The `longjmp(dp->error_return, level)`.
#[derive(Debug, Clone, Copy)]
struct Jump(i32);

impl From<PngError> for Jump {
    fn from(e: PngError) -> Jump {
        Jump(e.longjmp_val)
    }
}

type R<T> = std::result::Result<T, Jump>;

/// The parts of `struct display` that `display_log` and the libpng callbacks use.
struct Log {
    error_code: i32,
    filename: String,
    operation: String,
    transforms: i32,
    options: u32,
    results: u32,
}

type Shared = Rc<RefCell<Log>>;

/// `display_log`: `Err(Jump(level))` stands for the `longjmp`.
// C: pngimage.c:display_log
fn display_log(dp: &Shared, level: i32, msg: impl AsRef<[u8]>) -> R<()> {
    let mut d = dp.borrow_mut();
    d.results |= 1u32 << level;

    if level > (d.options & LEVEL_MASK) as i32 {
        let lp = match level {
            INFORMATION => "information",
            LIBPNG_WARNING => "warning(libpng)",
            APP_WARNING => "warning(pngimage)",
            APP_FAIL => "error(continuable)",
            LIBPNG_ERROR => "error(libpng)",
            LIBPNG_BUG => "bug(libpng)",
            APP_ERROR => "error(pngimage)",
            USER_ERROR => "error(user)",
            _ => "bug(pngimage)",
        };
        let mut o: Vec<u8> = Vec::new();
        o.extend_from_slice(format!("{}: {}: {}", d.filename, lp, d.operation).as_bytes());
        if d.transforms != 0 {
            let tr = d.transforms;
            if is_combo(tr) {
                if d.options & LIST_COMBOS != 0 {
                    let mut trx = tr;
                    o.extend_from_slice(b"(");
                    let mut start = false;
                    while trx != 0 {
                        let trz = trx.isolate_lowest_one();
                        if start {
                            o.extend_from_slice(b"+");
                        }
                        o.extend_from_slice(transform_name(trz).as_bytes());
                        start = true;
                        trx &= !trz;
                    }
                    o.extend_from_slice(b")");
                } else {
                    o.extend_from_slice(format!("(0x{:x})", tr as u32).as_bytes());
                }
            } else {
                o.extend_from_slice(format!("({})", transform_name(tr)).as_bytes());
            }
        }
        o.extend_from_slice(b": ");
        o.extend_from_slice(msg.as_ref());
        o.push(b'\n');
        err_bytes(&o);
    }
    // else do not output any message

    // Errors cause this routine to exit to the fail code
    if level > APP_FAIL || (level > ERRORS && (d.options & CONTINUE) == 0) {
        d.error_code = level;
        return Err(Jump(level));
    }
    Ok(())
}

/// `display_error` / `display_warning` as libpng callbacks.
fn callbacks(dp: &Shared) -> (ErrorFn, WarnFn) {
    let e = dp.clone();
    let w = dp.clone();
    (
        Box::new(
            move |_p: &mut Png, m: &[u8]| match display_log(&e, LIBPNG_ERROR, m) {
                Err(Jump(l)) => Some(l),
                Ok(()) => None,
            },
        ),
        Box::new(
            move |_p: &mut Png, m: &[u8]| match display_log(&w, LIBPNG_WARNING, m) {
                Err(Jump(l)) => Some(l),
                Ok(()) => None,
            },
        ),
    )
}

/// A callback failure carrying the jump level through libpng.
fn jump_err(j: Jump) -> PngError {
    PngError {
        message: Vec::new(),
        longjmp_val: j.0,
    }
}

// ---- struct display -----------------------------------------------------------------------------------------------

struct Display {
    log: Shared,
    original_file: Rc<RefCell<Buf>>,
    written_file: Rc<RefCell<Buf>>,
    original: Option<(Box<Png>, Box<Info>)>,
    read: Option<(Box<Png>, Box<Info>)>,
    write_pp: Option<Box<Png>>,
    original_rowbytes: usize,
    chunks: u32,
    width: u32,
    height: u32,
    bit_depth: i32,
    color_type: i32,
    interlace_method: i32,
    compression_method: i32,
    filter_method: i32,
    active_transforms: i32,
    ignored_transforms: i32,
    read_transforms: u32,
    write_transforms: u32,
    rw_transforms: u32,
}

impl Display {
    // C: pngimage.c:display_init
    fn new() -> Display {
        let (r, w, rw) = validate_t();
        Display {
            log: Rc::new(RefCell::new(Log {
                error_code: VERBOSE,
                filename: String::new(),
                operation: String::new(),
                transforms: 0,
                options: WARNINGS as u32,
                results: 0,
            })),
            original_file: Rc::new(RefCell::new(Buf::default())),
            written_file: Rc::new(RefCell::new(Buf::default())),
            original: None,
            read: None,
            write_pp: None,
            original_rowbytes: 0,
            chunks: 0,
            width: 0,
            height: 0,
            bit_depth: 0,
            color_type: 0,
            interlace_method: 0,
            compression_method: 0,
            filter_method: 0,
            active_transforms: 0,
            ignored_transforms: 0,
            read_transforms: r,
            write_transforms: w,
            rw_transforms: rw,
        }
    }

    fn log(&self, level: i32, msg: impl AsRef<[u8]>) -> R<()> {
        display_log(&self.log, level, msg)
    }
    fn options(&self) -> u32 {
        self.log.borrow().options
    }

    // C: pngimage.c:display_clean_read
    fn clean_read(&mut self) {
        if let Some((pp, ip)) = self.read.take() {
            Png::destroy_read_struct(pp, Some(ip), None);
        }
    }

    // C: pngimage.c:display_clean_write
    fn clean_write(&mut self) {
        if let Some(pp) = self.write_pp.take() {
            pp.destroy_write_struct(None);
        }
    }

    // C: pngimage.c:display_clean
    fn clean(&mut self) {
        self.clean_write();
        self.clean_read();
        self.original_rowbytes = 0;
        self.chunks = 0;
        if let Some((pp, ip)) = self.original.take() {
            Png::destroy_read_struct(pp, Some(ip), None);
        }
        // leave the filename for error detection
        self.log.borrow_mut().results = 0; // reset for next time
    }
}

/// `strerror(errno)` text of an I/O error.
fn strerror(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

// C: pngimage.c:display_cache_file
fn display_cache_file(dp: &mut Display, filename: &str) -> R<()> {
    dp.log.borrow_mut().filename = filename.to_string();

    let mut fp = match std::fs::File::open(filename) {
        Ok(f) => f,
        Err(e) => {
            dp.log(USER_ERROR, format!("open failed: {}", strerror(&e)))?;
            return Ok(());
        }
    };

    let mut data = Vec::new();
    let ret = fp.read_to_end(&mut data).err();
    drop(fp);
    match ret {
        None => {
            dp.original_file.borrow_mut().load(&data);
            Ok(())
        }
        Some(e) => {
            // the data read before the error is part of the cache in the C too (irrelevant: the test stops)
            dp.original_file.borrow_mut().load(&data);
            dp.log(APP_ERROR, format!("read failed: {}", strerror(&e)))
        }
    }
}

// C: pngimage.c:read_png
fn read_png(
    dp: &mut Display,
    from_written: bool,
    operation: Option<&str>,
    transforms: i32,
) -> R<()> {
    // This cleans out any previous read and sets operation and transforms to empty.
    dp.clean_read();

    if let Some(op) = operation {
        // else this is a verify and do not overwrite info
        let mut l = dp.log.borrow_mut();
        l.operation = op.to_string();
        l.transforms = transforms;
    }

    let (ef, wf) = callbacks(&dp.log);
    let mut pp = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 1, Some(ef), Some(wf)) {
        Some(p) => p,
        None => {
            dp.log(LIBPNG_ERROR, "failed to create read struct")?;
            return Ok(());
        }
    };

    // The png_read_png API requires us to make the info struct, but it does the call to png_read_info.
    let ip = match pp.create_info_struct() {
        Some(i) => i,
        None => {
            dp.read = Some((pp, Box::new(Info::new())));
            dp.log(LIBPNG_ERROR, "failed to create info struct")?;
            return Ok(());
        }
    };

    // Remove the user limits, if any
    pp.set_user_limits(0x7fffffff, 0x7fffffff);

    // Set the IO handling
    let buf = if from_written {
        dp.written_file.clone()
    } else {
        dp.original_file.clone()
    };
    buf.borrow_mut().start_read();
    let log = dp.log.clone();
    pp.set_read_fn(
        1,
        Some(Box::new(
            move |_p: &mut Png, data: &mut [u8]| -> Result<()> {
                // read_function -> buffer_read
                let r = buf.borrow_mut().read(data);
                match r {
                    Ok(()) => Ok(()),
                    Err(size) => match display_log(
                        &log,
                        USER_ERROR,
                        format!("file truncated ({} bytes)", size),
                    ) {
                        Err(j) => Err(jump_err(j)),
                        Ok(()) => Ok(()),
                    },
                }
            },
        )),
    );

    dp.read = Some((pp, ip));
    let (pp, ip) = dp.read.as_mut().expect("read struct");
    pp.read_png(ip, transforms)?;
    Ok(())
}

// C: pngimage.c:update_display
fn update_display(dp: &mut Display) -> R<()> {
    // Now perform the initial read with a 0 transform.
    read_png(dp, false, Some("original read"), 0 /*no transform*/)?;

    // Move the result to the 'original' fields
    dp.original = dp.read.take();

    let (valid, rowbytes, ihdr, have_rows);
    {
        let (pp, ip) = dp.original.as_mut().expect("original");
        rowbytes = pp.get_rowbytes(ip);
        valid = pp.get_valid(ip, 0xffffffff);
        have_rows = pp.get_rows(ip).is_some();
        ihdr = pp.get_IHDR(ip)?;
    }
    dp.original_rowbytes = rowbytes;
    if dp.original_rowbytes == 0 {
        dp.log(LIBPNG_BUG, "png_get_rowbytes returned 0")?;
    }

    dp.chunks = valid;
    if (dp.chunks & PNG_INFO_IDAT) == 0 {
        // set by png_read_png
        dp.log(LIBPNG_BUG, "png_read_png did not set IDAT flag")?;
    }
    if !have_rows {
        dp.log(LIBPNG_BUG, "png_read_png did not create row buffers")?;
    }

    dp.width = ihdr.width;
    dp.height = ihdr.height;
    dp.bit_depth = ihdr.bit_depth;
    dp.color_type = ihdr.color_type;
    dp.interlace_method = ihdr.interlace_type;
    dp.compression_method = ihdr.compression_type;
    dp.filter_method = ihdr.filter_type;

    // 'active' transforms are discovered based on the original image format; running one active transform can
    // activate others.  At present the code does not attempt to determine the closure.
    {
        let chunks = dp.chunks;
        let (mut active, mut inactive) = (0i32, 0i32);
        let ct = dp.color_type;
        let bd = dp.bit_depth;
        for ti in tinfo() {
            let transform = ti.transform;
            if (ti.valid_chunks == 0 || (ti.valid_chunks & chunks) != 0)
                && (ti.color_mask_required as i32 & ct) == ti.color_mask_required as i32
                && (ti.color_mask_absent as i32 & ct) == 0
                && (ti.bit_depths as i32 & bd) != 0
                && (ti.when & TRANSFORM_R) != 0
            {
                active |= transform;
            } else if (ti.when & TRANSFORM_R) != 0 {
                inactive |= transform;
            }
        }
        // Some transforms appear multiple times in the table; the 'active' status is the logical OR of these and the
        // inactive status must be adjusted to take this into account.
        inactive &= !active;
        dp.active_transforms = active;
        dp.ignored_transforms = inactive; // excluding write-only transforms
    }
    Ok(())
}

/// The significant-bits comparison of `compare_read` (`#ifdef PNG_sBIT_SUPPORTED`).
// C: pngimage.c:compare_read (shift branch)
fn compare_shift(
    dp: &Display,
    rpp: &mut Png,
    rip: &Info,
    oip: &Info,
    rows: &[Vec<u8>],
    mask_in: u32,
    bit_depth: i32,
    color_type: i32,
    width: u32,
    height: u32,
) -> R<bool> {
    let mut mask = mask_in;
    let mut sig_bits = [0u8; 16];
    let bpp_bits: i32;

    let sbit = match rpp.get_sBIT(rip) {
        Some(s) => *s,
        None => {
            dp.log(INTERNAL_ERROR, "active shift transform but no sBIT in file")?;
            Color8::default()
        }
    };

    match color_type {
        x if x == PNG_COLOR_TYPE_GRAY as i32 => {
            sig_bits[0] = sbit.gray;
            bpp_bits = bit_depth;
        }
        x if x == PNG_COLOR_TYPE_GA as i32 => {
            sig_bits[0] = sbit.gray;
            sig_bits[1] = sbit.alpha;
            bpp_bits = 2 * bit_depth;
        }
        x if x == PNG_COLOR_TYPE_RGB as i32 => {
            sig_bits[0] = sbit.red;
            sig_bits[1] = sbit.green;
            sig_bits[2] = sbit.blue;
            bpp_bits = 3 * bit_depth;
        }
        x if x == PNG_COLOR_TYPE_RGBA as i32 => {
            sig_bits[0] = sbit.red;
            sig_bits[1] = sbit.green;
            sig_bits[2] = sbit.blue;
            sig_bits[3] = sbit.alpha;
            bpp_bits = 4 * bit_depth;
        }
        _ => {
            dp.log(LIBPNG_ERROR, format!("invalid colour type {}", color_type))?;
            bpp_bits = 0;
        }
    }
    let mut bpp = bpp_bits;

    {
        let mut b = 0i32;
        while 8 * b < bpp {
            // libpng should catch this; if not there is a security issue because an app (like this one) may overflow
            // an array. In fact libpng doesn't catch this at present.
            let sb = sig_bits[b as usize];
            if sb == 0 || sb as i32 > bit_depth {
                dp.log(
                    LIBPNG_BUG,
                    format!(
                        "invalid sBIT[{}]  value {} returned for PNG bit depth {}",
                        b, sb, bit_depth
                    ),
                )?;
            }
            b += 1;
        }
    }

    if bpp < 8 && bpp != bit_depth {
        // sanity check; this is a grayscale PNG; something is wrong in the code above.
        dp.log(
            INTERNAL_ERROR,
            format!(
                "invalid bpp {} for bit_depth {}",
                bpp as u32, bit_depth as u32
            ),
        )?;
    }

    match bit_depth {
        16 => {
            // Two bytes per component, big-endian
            let mut b = bpp >> 4;
            while b > 0 {
                let sig = 0xffff0000u32.wrapping_shr(sig_bits[b as usize] as u32);
                sig_bits[(2 * b + 1) as usize] = sig as u8;
                sig_bits[(2 * b) as usize] = (sig >> 8) as u8; // big-endian
                b -= 1;
            }
        }
        8 => {
            // One byte per component
            let mut b = 0i32;
            while b * 8 < bpp {
                sig_bits[b as usize] = (0xff00u32.wrapping_shr(sig_bits[b as usize] as u32)) as u8;
                b += 1;
            }
        }
        1 => {
            // allowed, but dumb; Value is 1
            sig_bits[0] = 0xff;
        }
        2 => {
            // Replicate 4 times; Value is 1 or 2
            let mut b = 0x3u32 & ((0x3u32 << 2).wrapping_shr(sig_bits[0] as u32));
            b |= b << 2;
            b |= b << 4;
            sig_bits[0] = b as u8;
        }
        4 => {
            // Replicate twice; Value is 1, 2, 3 or 4
            let mut b = 0xfu32 & ((0xfu32 << 4).wrapping_shr(sig_bits[0] as u32));
            b |= b << 4;
            sig_bits[0] = b as u8;
        }
        _ => {
            dp.log(LIBPNG_BUG, format!("invalid bit depth {}", bit_depth))?;
        }
    }

    // Convert bpp to bytes; this gives '1' for low-bit depth grayscale, where there are multiple pixels per byte.
    bpp = (bpp + 7) >> 3;

    // The mask can be combined with sig_bits[0]
    if mask != 0 {
        mask &= sig_bits[0] as u32;
        if bpp != 1 || mask == 0 {
            dp.log(
                INTERNAL_ERROR,
                format!("mask calculation error {}, {}", bpp as u32, mask),
            )?;
        }
    }

    let orows = pp_rows(oip);
    for y in 0..height as usize {
        let row = rows.get(y).map(|v| v.as_slice()).unwrap_or(&[]);
        let orig = orows.get(y).map(|v| v.as_slice()).unwrap_or(&[]);
        let (mut ri, mut oi) = (0usize, 0usize);
        let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
        let xend = width.wrapping_sub((mask != 0) as u32) as u64;
        let mut x = 0u64;
        while x < xend {
            for b in 0..bpp as usize {
                let (rb, ob) = (at(row, ri), at(orig, oi));
                ri += 1;
                oi += 1;
                if (rb & sig_bits[b]) != (ob & sig_bits[b]) {
                    dp.log(
                        APP_FAIL,
                        format!(
                            "significant bits at ({}[{}],{}) changed {:02x}->{:02x}",
                            x, b, y, ob, rb
                        ),
                    )?;
                    return Ok(false);
                }
            }
            x += 1;
        }
        if mask != 0 && (at(row, ri) as u32 & mask) != (at(orig, oi) as u32 & mask) {
            dp.log(
                APP_FAIL,
                format!("significant bits at ({}[end],{}) changed", x, y),
            )?;
            return Ok(false);
        }
    }
    Ok(true)
}

fn pp_rows(ip: &Info) -> &[Vec<u8>] {
    ip.row_pointers.as_deref().unwrap_or(&[])
}

// C: pngimage.c:compare_read
fn compare_read(dp: &mut Display, applied_transforms: i32) -> R<bool> {
    let log = dp.log.clone();
    let lg = |level: i32, msg: String| display_log(&log, level, msg);

    // Compare the png_info from read_ip with original_info
    let (mut rd_pp, rd_ip) = dp.read.take().expect("read struct");
    let result = (|| -> R<bool> {
        let rpp: &mut Png = &mut rd_pp;
        let rip: &Info = &rd_ip;
        let (_opp, oip) = dp.original.as_ref().expect("original");
        let oip: &Info = oip;

        let ihdr = rpp.get_IHDR(rip)?;
        let (width, height, bit_depth, color_type) =
            (ihdr.width, ihdr.height, ihdr.bit_depth, ihdr.color_type);
        let mut e: Option<&str> = None;

        macro_rules! c_item {
            ($name:literal, $item:expr, $orig:expr) => {
                if $item as i64 != $orig as i64 {
                    lg(
                        APP_WARNING,
                        format!(
                            "IHDR {}({}) changed to {}",
                            $name, $orig as u64, $item as u64
                        ),
                    )?;
                    e = Some($name);
                }
            };
        }
        // The IHDR should be identical:
        c_item!("width", width, dp.width);
        c_item!("height", height, dp.height);
        c_item!("bit_depth", bit_depth, dp.bit_depth);
        c_item!("color_type", color_type, dp.color_type);
        // PNG_WRITE_INTERLACING_SUPPORTED
        c_item!("interlace_method", ihdr.interlace_type, dp.interlace_method);
        c_item!(
            "compression_method",
            ihdr.compression_type,
            dp.compression_method
        );
        c_item!("filter_method", ihdr.filter_type, dp.filter_method);

        // 'e' remains set to the name of the last thing changed:
        if let Some(e) = e {
            lg(APP_ERROR, format!("IHDR changed ({})", e))?;
        }

        // All the chunks from the original PNG should be preserved in the output PNG because the PNG format has not
        // been changed.
        {
            let chunks = rpp.get_valid(rip, 0xffffffff);
            if chunks != dp.chunks {
                lg(
                    APP_FAIL,
                    format!(
                        "PNG chunks changed from 0x{:x} to 0x{:x}",
                        dp.chunks, chunks
                    ),
                )?;
            }
        }

        // rowbytes should be the same
        let rowbytes = rpp.get_rowbytes(rip);
        if rowbytes != dp.original_rowbytes {
            lg(
                APP_ERROR,
                format!(
                    "PNG rowbytes changed from {} to {}",
                    dp.original_rowbytes, rowbytes
                ),
            )?;
        }

        // The rows should be the same too, unless the applied transforms includes the shift transform, in which case
        // low bits may have been lost.
        let rows_opt = rpp.get_rows(rip);
        let mask: u32 = if bit_depth < 8 {
            // Need the stray bits at the end, this depends only on the low bits of the image width; overflow does not
            // matter.  If the width is an exact multiple of 8 bits this gives a mask of 0, not 0xff.
            0xff & (0xff00u32 >> (((bit_depth as u32).wrapping_mul(width)) & 7))
        } else {
            0
        };
        let rows: &[Vec<u8>] = match rows_opt {
            Some(r) => r,
            None => {
                lg(LIBPNG_BUG, "png_get_rows returned NULL".to_string())?;
                &[]
            }
        };

        if (applied_transforms & PNG_TRANSFORM_SHIFT) == 0
            || (dp.active_transforms & PNG_TRANSFORM_SHIFT) == 0
            || color_type == PNG_COLOR_TYPE_PALETTE as i32
        {
            let orows = pp_rows(oip);
            let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
            for y in 0..height as usize {
                let row = rows.get(y).map(|v| v.as_slice()).unwrap_or(&[]);
                let orig = orows.get(y).map(|v| v.as_slice()).unwrap_or(&[]);
                let n = rowbytes - (mask != 0) as usize;
                let differs = (0..n).any(|i| at(row, i) != at(orig, i))
                    || (mask != 0
                        && ((at(row, rowbytes - 1) as u32 & mask)
                            != (at(orig, rowbytes - 1) as u32 & mask)));
                if differs {
                    // Find the first error
                    let mut x = 0usize;
                    while x + 1 < rowbytes {
                        if at(row, x) != at(orig, x) {
                            break;
                        }
                        x += 1;
                    }
                    lg(
                        APP_FAIL,
                        format!(
                            "byte({},{}) changed 0x{:02x} -> 0x{:02x}",
                            x,
                            y,
                            at(orig, x),
                            at(row, x)
                        ),
                    )?;
                    return Ok(false); // don't keep reporting failed rows on 'continue'
                }
            }
        } else {
            return compare_shift(
                dp, rpp, rip, oip, rows, mask, bit_depth, color_type, width, height,
            );
        }
        Ok(true) // compare succeeded
    })();
    dp.read = Some((rd_pp, rd_ip));
    result
}

// C: pngimage.c:write_png
fn write_png(dp: &mut Display, use_original_info: bool, transforms: i32) -> R<()> {
    dp.clean_write(); // safety

    dp.written_file.borrow_mut().start_write();
    {
        let mut l = dp.log.borrow_mut();
        l.operation = "write".to_string();
        l.transforms = transforms;
    }

    let (ef, wf) = callbacks(&dp.log);
    let mut wp = match Png::create_write_struct(PNG_LIBPNG_VER_STRING, 1, Some(ef), Some(wf)) {
        Some(p) => p,
        None => {
            dp.log(APP_ERROR, "failed to create write png_struct")?;
            return Ok(());
        }
    };

    let wbuf = dp.written_file.clone();
    wp.set_write_fn(
        1,
        Some(Box::new(move |_p: &mut Png, data: &[u8]| -> Result<()> {
            wbuf.borrow_mut().write(data);
            Ok(())
        })),
        None,
    );

    // Remove the user limits, if any
    wp.set_user_limits(0x7fffffff, 0x7fffffff);

    dp.write_pp = Some(wp);
    let (width, height, bit_depth, color_type, interlace, compression, filter) = (
        dp.width,
        dp.height,
        dp.bit_depth,
        dp.color_type,
        dp.interlace_method,
        dp.compression_method,
        dp.filter_method,
    );
    let wp = dp.write_pp.as_mut().expect("write struct");
    let ip: &mut Info = if use_original_info {
        &mut dp.original.as_mut().expect("original").1
    } else {
        &mut dp.read.as_mut().expect("read struct").1
    };

    // Certain transforms require the png_info to be zapped to allow the transform to work correctly.
    if transforms
        & (PNG_TRANSFORM_PACKING | PNG_TRANSFORM_STRIP_FILLER | PNG_TRANSFORM_STRIP_FILLER_BEFORE)
        != 0
    {
        let mut ct = color_type;
        if transforms & (PNG_TRANSFORM_STRIP_FILLER | PNG_TRANSFORM_STRIP_FILLER_BEFORE) != 0 {
            ct &= !(PNG_COLOR_MASK_ALPHA as i32);
        }
        wp.set_IHDR(
            ip,
            width,
            height,
            bit_depth,
            ct,
            interlace,
            compression,
            filter,
        )?;
    }

    wp.write_png(ip, transforms)?;

    // Clean it on the way out - if control returns to the caller then the written_file contains the required data.
    dp.clean_write();
    Ok(())
}

// C: pngimage.c:skip_transform
fn skip_transform(dp: &Display, tr: i32) -> R<bool> {
    // Helper to test for a bad combo and log it if it is skipped
    if (dp.options() & SKIP_BUGS) != 0 && is_bad_combo(tr) {
        // Log this to stdout if logging is on, otherwise just do an information display_log.
        if (dp.options() & LOG_SKIPPED) != 0 {
            let fname = dp.log.borrow().filename.clone();
            out!("SKIP: {} transforms ", fname);
            let mut tr = tr;
            while tr != 0 {
                let next = first_transform(tr);
                tr &= !next;
                out!("{}", transform_name(next));
                if tr != 0 {
                    out!("+");
                }
            }
            out!("\n");
        } else {
            let fname = dp.log.borrow().filename.clone();
            dp.log(
                INFORMATION,
                format!("{}: skipped known bad combo 0x{:x}", fname, tr as u32),
            )?;
        }
        return Ok(true); // skip
    }
    Ok(false) // don't skip
}

// C: pngimage.c:test_one_file
fn test_one_file(dp: &mut Display, filename: &str) -> R<()> {
    // First cache the file and update the display original file information for the new file.
    {
        let mut l = dp.log.borrow_mut();
        l.operation = "cache file".to_string();
        l.transforms = 0;
    }
    display_cache_file(dp, filename)?;
    update_display(dp)?;

    // First test: if there are options that should be ignored for this file verify that they really are ignored.
    if dp.ignored_transforms != 0 {
        let it = dp.ignored_transforms;
        read_png(dp, false, Some("ignored transforms"), it)?;

        // The result should be identical to the original_rows
        if !compare_read(dp, 0 /*transforms applied*/)? {
            return Ok(()); // no point testing more
        }
    }

    // Second test: write the original PNG data out to a new file (to test the write side) then read the result back
    // in and make sure that it hasn't changed.
    dp.log.borrow_mut().operation = "write".to_string();
    write_png(dp, true, 0 /*transforms*/)?;
    read_png(dp, true, None, 0 /*transforms*/)?;
    if !compare_read(dp, 0 /*transforms applied*/)? {
        return Ok(());
    }

    // Third test: the active options.  Test each in turn, or, with the EXHAUSTIVE option, test all possible
    // combinations.
    {
        let mut active = dp.active_transforms as u32;
        let exhaustive = (dp.options() & EXHAUSTIVE) != 0;
        let mut current = first_transform(active as i32) as u32;
        let mut bad_transforms = 0u32;
        let mut bad_combo = !0u32; // bitwise AND of failing transforms
        let mut bad_combo_list = 0u32; // bitwise OR of failures
        let (read_transforms, write_transforms, rw_transforms) =
            (dp.read_transforms, dp.write_transforms, dp.rw_transforms);

        'outer: loop {
            read_png(dp, false, Some("active transforms"), current as i32)?;

            // If this involved any irreversible transformations then if we write it out with just the reversible
            // transformations and read it in again with the same transforms we should get the same thing.
            if (current & write_transforms) == current {
                // All transforms reversible: write the PNG with the transformations reversed, then read it back in
                // with no transformations.  The result should be the same as the original apart from the loss of low
                // order bits because of the SHIFT/sBIT transform.
                dp.log.borrow_mut().operation = "reversible transforms".to_string();
                write_png(dp, false, current as i32)?;

                // And if this is read back in, because all the transformations were reversible, the result should be
                // the same.
                read_png(dp, true, None, 0)?;
                if !compare_read(dp, current as i32 /*for the SHIFT/sBIT transform*/)? {
                    // This set of transforms failed.  If a single bit is set - if there is just one transform - don't
                    // include this in further 'exhaustive' tests.  Notice that each transform is tested on its own
                    // before testing combos in the exhaustive case.
                    if is_combo(current as i32) {
                        bad_combo &= current;
                        bad_combo_list |= current;
                    } else {
                        bad_transforms |= current;
                    }
                }
            }

            // Now move to the next transform
            if exhaustive {
                // all combinations
                let mut next = current;
                loop {
                    if next == read_transforms {
                        // Everything tested
                        break 'outer;
                    }
                    next = next.wrapping_add(1);
                    // skip known bad combos if the relevant option is set; skip combos involving known bad single
                    // transforms in all cases.
                    let skip = (next & read_transforms) <= current
                        || (next & active) == 0 // skip cases that do nothing
                        || (next & bad_transforms) != 0
                        || skip_transform(dp, next as i32)?;
                    if !skip {
                        break;
                    }
                }
                debug_assert!((next & read_transforms) == next);
                current = next;
            } else {
                // one at a time
                active &= !current;
                if active == 0 {
                    break 'outer;
                }
                current = first_transform(active as i32) as u32;
            }
        }

        // combo:
        let opts = dp.options();
        if opts & FIND_BAD_COMBOS != 0 {
            // bad_combos identifies the combos that occur in all failing cases; bad_combo_list identifies transforms
            // that do not prevent the failure.
            let fname = dp.log.borrow().filename.clone();
            if bad_combo != !0u32 {
                out!(
                    "{}[0x{:x}]: PROBLEM: 0x{:x}[0x{:x}] ANTIDOTE: 0x{:x}\n",
                    fname,
                    active,
                    bad_combo,
                    bad_combo_list,
                    rw_transforms & !bad_combo_list
                );
            } else {
                out!(
                    "{}: no {}bad combos found\n",
                    fname,
                    if opts & SKIP_BUGS != 0 {
                        "additional "
                    } else {
                        ""
                    }
                );
            }
        }
    }
    Ok(())
}

// C: pngimage.c:do_test (exists solely to isolate the setjmp clobbers)
fn do_test(dp: &mut Display, file: &str) -> i32 {
    dp.log.borrow_mut().error_code = VERBOSE; // The "lowest" level

    match test_one_file(dp, file) {
        Ok(()) => 0,
        Err(_) => {
            let code = dp.log.borrow().error_code;
            if code < ERRORS {
                // shouldn't longjmp on warnings
                let _ = dp.log(INTERNAL_ERROR, format!("unexpected return code {}", code));
            }
            dp.log.borrow().error_code
        }
    }
}

// C: pngimage.c:main
fn main() {
    let args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let argc = args.len();
    let mut d = Display::new();
    let mut ilog = 0usize;

    let mut option_end = 1usize;
    while option_end < argc {
        let name = args[option_end].as_str();
        {
            let mut l = d.log.borrow_mut();
            match name {
                "--verbose" => l.options = (l.options & !LEVEL_MASK) | VERBOSE as u32,
                "--warnings" => l.options = (l.options & !LEVEL_MASK) | WARNINGS as u32,
                "--errors" => l.options = (l.options & !LEVEL_MASK) | ERRORS as u32,
                "--quiet" => l.options = (l.options & !LEVEL_MASK) | QUIET as u32,
                "--exhaustive" => l.options |= EXHAUSTIVE,
                "--fast" => l.options &= !EXHAUSTIVE,
                "--strict" => l.options |= STRICT,
                "--relaxed" => l.options &= !STRICT,
                "--log" => {
                    ilog = option_end; // prevent display
                    l.options |= LOG;
                }
                "--nolog" => l.options &= !LOG,
                "--continue" => l.options |= CONTINUE,
                "--stop" => l.options &= !CONTINUE,
                "--skip-bugs" => l.options |= SKIP_BUGS,
                "--test-all" => l.options &= !SKIP_BUGS,
                "--log-skipped" => l.options |= LOG_SKIPPED,
                "--nolog-skipped" => l.options &= !LOG_SKIPPED,
                "--find-bad-combos" => l.options |= FIND_BAD_COMBOS,
                "--nofind-bad-combos" => l.options &= !FIND_BAD_COMBOS,
                "--list-combos" => l.options |= LIST_COMBOS,
                "--nolist-combos" => l.options &= !LIST_COMBOS,
                _ => {
                    if name.starts_with("--") {
                        drop(l);
                        err_bytes(format!("pngimage: {}: unknown option\n", name).as_bytes());
                        common::exit(99);
                    }
                    break; // Not an option
                }
            }
        }
        option_end += 1;
    }

    let mut errors = 0;
    for i in option_end..argc {
        let ret = do_test(&mut d, &args[i]);

        if ret > QUIET {
            // abort on user or internal error
            d.clean();
            common::exit(99);
        }

        // Here on any return, including failures, except user/internal issues
        let (pass, log_on) = {
            let l = d.log.borrow();
            let pass = if l.options & STRICT != 0 {
                result_strict(l.results)
            } else {
                result_relaxed(l.results)
            };
            (pass, l.options & LOG != 0)
        };
        if !pass {
            errors += 1;
        }

        if log_on {
            out!("{}: pngimage ", if pass { "PASS" } else { "FAIL" });
            for j in 1..option_end {
                if j != ilog {
                    out!("{} ", args[j]);
                }
            }
            let fname = d.log.borrow().filename.clone();
            out!("{}\n", fname);
        }

        d.clean();
    }

    common::exit(if errors != 0 { 1 } else { 0 });
}
