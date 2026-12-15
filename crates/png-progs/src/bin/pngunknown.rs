//! Rust port of `contrib/libtests/pngunknown.c`: test the read side unknown chunk handling by interpreting
//! arguments to save or discard combinations of chunks.
//!
//! Configuration: the default prebuilt `pnglibconf.h` (every `PNG_READ_xxx_SUPPORTED`, `PNG_SAVE_UNKNOWN_CHUNKS_SUPPORTED`
//! and `PNG_READ_USER_CHUNKS_SUPPORTED` defined), so both the "save" pass (`set_callback == 0`) and the "callback"
//! pass (`set_callback == 1`) are run.
//!
//! libpng errors: the C `error` callback calls `display_exit`, which `longjmp`s to the per-test `setjmp` (or `exit(1)`
//! during initialization / for a single command line test); here the handler returns `Some(1)` (the "longjmp") and the
//! resulting `Err` is propagated to `perform_one_test_safe`, which plays the role of the `setjmp`.
// C: contrib/libtests/pngunknown.c
#![allow(
    clippy::unnecessary_cast,
    clippy::needless_range_loop,
    clippy::field_reassign_with_default,
    clippy::needless_late_init
)] // mirrors the C

use png_progs::common::{self, cstr_lossy};
use png_progs::{err, out};
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;

// Types of chunks not known to libpng; chunk information flags.
const PNG_INFO_TEXT: u32 = 0x10000000;
const PNG_INFO_ITXT: u32 = 0x20000000;
const PNG_INFO_ZTXT: u32 = 0x40000000;

const PNG_INFO_STER: u32 = 0x01000000;
const PNG_INFO_VPAG: u32 = 0x02000000;

/// One row of the C `chunk_info[]` table (the `tag` and `position` columns are unused by the program's logic).
#[derive(Clone)]
struct ChunkInfo {
    name: [u8; 4],
    flag: u32,
    unknown: bool, // Chunk not known to libpng
    all: bool,     // Chunk set by the '-1' option
    keep: i32,     // unknown handling setting
}

fn ci(name: &str, flag: u32, unknown: bool, all: bool) -> ChunkInfo {
    let mut n = [0u8; 4];
    n.copy_from_slice(name.as_bytes());
    ChunkInfo {
        name: n,
        flag,
        unknown,
        all,
        keep: 0,
    }
}

/// C: pngunknown.c:chunk_info (all PNG_READ_xxx_SUPPORTED are defined in the default configuration)
fn chunk_info_table() -> Vec<ChunkInfo> {
    vec![
        // Critical chunks
        ci("IDAT", PNG_INFO_IDAT, false, false), // must be [0]
        ci("PLTE", PNG_INFO_PLTE, false, false),
        // Non-critical chunks that libpng handles
        ci("bKGD", PNG_INFO_bKGD, false, true),
        ci("cHRM", PNG_INFO_cHRM, false, true),
        ci("cICP", PNG_INFO_cICP, false, true),
        ci("cLLI", PNG_INFO_cLLI, false, true),
        ci("eXIf", PNG_INFO_eXIf, false, true),
        ci("gAMA", PNG_INFO_gAMA, false, true),
        ci("hIST", PNG_INFO_hIST, false, true),
        ci("iCCP", PNG_INFO_iCCP, false, true),
        ci("iTXt", PNG_INFO_ITXT, false, true),
        ci("mDCV", PNG_INFO_mDCV, false, true),
        ci("oFFs", PNG_INFO_oFFs, false, true),
        ci("pCAL", PNG_INFO_pCAL, false, true),
        ci("pHYs", PNG_INFO_pHYs, false, true),
        ci("sBIT", PNG_INFO_sBIT, false, true),
        ci("sCAL", PNG_INFO_sCAL, false, true),
        ci("sPLT", PNG_INFO_sPLT, false, true),
        ci("sRGB", PNG_INFO_sRGB, false, true),
        ci("tEXt", PNG_INFO_TEXT, false, true),
        ci("tIME", PNG_INFO_tIME, false, true),
        ci("tRNS", PNG_INFO_tRNS, false, false),
        ci("zTXt", PNG_INFO_ZTXT, false, true),
        // No libpng handling
        ci("sTER", PNG_INFO_STER, true, true),
        ci("vpAg", PNG_INFO_VPAG, true, false),
    ]
}

/// What `d->test` points at in C (`init`, `cmd` or a test name).
#[derive(Clone, PartialEq)]
enum TestName {
    Init,
    Cmd,
    Named(String),
}

impl TestName {
    fn text(&self) -> &str {
        match self {
            TestName::Init => "initialization",
            TestName::Cmd => "command line",
            TestName::Named(s) => s,
        }
    }
}

/// C: pngunknown.c:display (the `error_return` jmp_buf is the `Err` propagation; the png pointers are locals of
/// `check`).
struct Display {
    chunk_info: Vec<ChunkInfo>,
    before_idat: u32,
    after_idat: u32,
    error_count: i32,
    warning_count: i32,
    keep: i32,    // the default value
    file: String, // (the C `program` field is only read in main, where argv[0] is still at hand)
    test: TestName,
}

type Dp = Rc<RefCell<Display>>;

// C: pngunknown.c:init_display
fn init_display(program: &str) -> Dp {
    Rc::new(RefCell::new(Display {
        chunk_info: chunk_info_table(),
        before_idat: 0,
        after_idat: 0,
        error_count: 0,
        warning_count: 0,
        keep: 0,
        file: program.to_string(),
        test: TestName::Init,
    }))
}

// C: pngunknown.c:clear_keep
fn clear_keep(d: &Dp) {
    for c in d.borrow_mut().chunk_info.iter_mut() {
        c.keep = 0;
    }
}

/// `find`: lowest... highest index with a matching 4-byte name, -1 when absent (the C loop runs downwards).
// C: pngunknown.c:find, findb
fn find(d: &Display, name: &[u8]) -> i32 {
    let mut i = d.chunk_info.len() as i32;
    loop {
        i -= 1;
        if i < 0 {
            break;
        }
        if name.len() >= 4 && d.chunk_info[i as usize].name[..] == name[..4] {
            break;
        }
    }
    i
}

// C: pngunknown.c:find_by_flag
fn find_by_flag(d: &Display, flag: u32) -> usize {
    let mut i = d.chunk_info.len() as i32;
    loop {
        i -= 1;
        if i < 0 {
            break;
        }
        if d.chunk_info[i as usize].flag == flag {
            return i as usize;
        }
    }
    err!("pngunknown: internal error\n");
    common::exit(4);
}

/// `PNG_CHUNK_ANCILLARY(PNG_U32(name[0], ...))`: bit 5 of the first name byte.
// C: pngunknown.c:ancillary, ancillaryb
fn ancillary(name: &[u8]) -> bool {
    (1 & ((name[0] as u32) >> 5)) != 0
}

/// `display_exit`: ++error_count; during initialization and for a single command line test `exit(1)`, otherwise
/// "longjmp" to the next test, which here is the returned error.
// C: pngunknown.c:display_exit
fn display_exit(d: &Dp) -> PngError {
    let exit_now = {
        let mut dd = d.borrow_mut();
        dd.error_count += 1;
        dd.test == TestName::Init || dd.test == TestName::Cmd
    };
    if exit_now {
        common::exit(1);
    }
    PngError::new("pngunknown: longjmp to the next test")
}

// C: pngunknown.c:display_rc
fn display_rc(d: &Dp, strict: bool) -> i32 {
    let dd = d.borrow();
    dd.error_count + if strict { dd.warning_count } else { 0 }
}

// C: pngunknown.c:get_valid
fn get_valid(d: &Dp, png: &Png, info: &Info) -> Result<u32> {
    let mut flags = png.get_valid(info, !0u32);

    // Map the text chunks back into the flags
    let text = png.get_text(info);
    let mut ntext = text.len();
    while ntext > 0 {
        ntext -= 1;
        match text[ntext].compression {
            -1 => flags |= PNG_INFO_TEXT,
            0 => flags |= PNG_INFO_ZTXT,
            1 | 2 => flags |= PNG_INFO_ITXT,
            c => {
                let dd = d.borrow();
                err!(
                    "{}({}): unknown text compression {}\n",
                    dd.file,
                    dd.test.text(),
                    c
                );
                drop(dd);
                return Err(display_exit(d));
            }
        }
    }
    Ok(flags)
}

// C: pngunknown.c:get_unknown (PNG_SAVE_UNKNOWN_CHUNKS_SUPPORTED variant)
fn get_unknown(d: &Dp, png: &Png, info: &Info, _after_idat: bool) -> u32 {
    // Create corresponding 'unknown' flags
    let mut flags = 0u32;

    let unknown = png.get_unknown_chunks(info);
    let mut num_unknown = unknown.len() as i32;
    loop {
        num_unknown -= 1;
        if num_unknown < 0 {
            break;
        }
        let u = &unknown[num_unknown as usize];
        let chunk = find(&d.borrow(), &u.name);

        // Chunks not known to pngunknown must be validated here; since they must also be unknown to libpng the
        // 'display->keep' behavior should have been used.
        if chunk < 0 {
            let mut dd = d.borrow_mut();
            match dd.keep {
                PNG_HANDLE_CHUNK_IF_SAFE => {
                    if !ancillary(&u.name) {
                        err!("{}({}): if-safe: {}: unknown critical chunk saved\n", dd.file, dd.test.text(), cstr_lossy(&u.name));
                        dd.error_count += 1;
                    }
                    // else FALLTHROUGH (safe)
                }
                PNG_HANDLE_CHUNK_ALWAYS => {}
                _ /* impossible / AS_DEFAULT / NEVER */ => {
                    err!(
                        "{}({}): {}: {}: unknown chunk saved\n",
                        dd.file,
                        dd.test.text(),
                        if dd.keep != 0 { "discard" } else { "default" },
                        cstr_lossy(&u.name)
                    );
                    dd.error_count += 1;
                }
            }
        } else {
            let f = d.borrow().chunk_info[chunk as usize].flag;
            flags |= f;
        }
    }

    flags
}

/// `read_callback`: mimics the behavior of png_set_keep_unknown_chunks by returning '0' to keep the chunk and '1' to
/// discard it.
// C: pngunknown.c:read_callback
fn make_read_callback(d: &Dp) -> UserChunkFn {
    let dp = Rc::clone(d);
    Box::new(move |png: &mut Png, pc: &mut UnknownChunk| -> Result<i32> {
        let d = &dp;
        // png_get_user_chunk_ptr(pp) is the display; the closure owns it.
        let _ = png.get_user_chunk_ptr();
        let chunk = find(&d.borrow(), &pc.name);
        let keep;

        if chunk < 0 {
            // not one in our list, so not a known chunk
            keep = d.borrow().keep;
        } else {
            let (k, unknown) = {
                let dd = d.borrow();
                (
                    dd.chunk_info[chunk as usize].keep,
                    dd.chunk_info[chunk as usize].unknown,
                )
            };
            if k == PNG_HANDLE_CHUNK_AS_DEFAULT {
                // See the comments in png.h - use the default for unknown chunks, do not keep known chunks.
                if unknown {
                    keep = d.borrow().keep;
                } else {
                    keep = PNG_HANDLE_CHUNK_NEVER;
                }
            } else {
                keep = k;
            }
        }

        let discard: i32;
        match keep {
            PNG_HANDLE_CHUNK_AS_DEFAULT | PNG_HANDLE_CHUNK_NEVER => discard = 1, // handled; discard
            PNG_HANDLE_CHUNK_IF_SAFE | PNG_HANDLE_CHUNK_ALWAYS => discard = 0, // not handled; keep
            _ => {
                {
                    let dd = d.borrow();
                    let k = if chunk >= 0 {
                        dd.chunk_info[chunk as usize].keep
                    } else {
                        0
                    };
                    err!(
                        "{}({}): {}: unrecognized chunk option\n",
                        dd.file,
                        dd.test.text(),
                        k
                    );
                }
                return Err(display_exit(d));
            }
        }

        // Also store information about this chunk in the display, the relevant flag is set if the chunk is to be kept
        // ('not handled'.)
        if chunk >= 0 && discard == 0 {
            let mut dd = d.borrow_mut();
            let flag = dd.chunk_info[chunk as usize].flag;
            if (pc.location as u32) & PNG_AFTER_IDAT != 0 {
                dd.after_idat |= flag;
            } else {
                dd.before_idat |= flag;
            }
        }

        // PNG_SAVE_UNKNOWN_CHUNKS_SUPPORTED: ask libpng to store what we keep.
        Ok(discard)
    })
}

/// A `FILE*` that can be rewound: reads from a shared in-memory copy of the file.
struct SharedReader {
    data: Rc<Vec<u8>>,
    pos: usize,
}

impl Read for SharedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// `check`: read the file with the handling selected by `argv`; fills `flags[0..4]` and returns `d->keep`.
// C: pngunknown.c:check
fn check(
    fp: &Rc<Vec<u8>>,
    argv: &[&str],
    flags: &mut [u32; 4],
    d: &Dp,
    set_callback: bool,
) -> Result<i32> {
    {
        let mut dd = d.borrow_mut();
        dd.keep = PNG_HANDLE_CHUNK_AS_DEFAULT;
        dd.before_idat = 0;
        dd.after_idat = 0;
    }

    // libpng error and warning callbacks
    let de = Rc::clone(d);
    let error: ErrorFn = Box::new(move |_png: &mut Png, message: &[u8]| -> Option<i32> {
        {
            let dd = de.borrow();
            err!(
                "{}({}): libpng error: {}\n",
                dd.file,
                dd.test.text(),
                String::from_utf8_lossy(message)
            );
        }
        display_exit(&de);
        Some(1)
    });
    let dw = Rc::clone(d);
    let warning: WarnFn = Box::new(move |_png: &mut Png, message: &[u8]| -> Option<i32> {
        let mut dd = dw.borrow_mut();
        err!(
            "{}({}): libpng warning: {}\n",
            dd.file,
            dd.test.text(),
            String::from_utf8_lossy(message)
        );
        dd.warning_count += 1;
        None
    });

    // Some of these errors are permanently fatal and cause an exit here, others are per-test and cause an error
    // return.
    let mut png =
        match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, Some(error), Some(warning)) {
            Some(p) => p,
            None => {
                let dd = d.borrow();
                err!(
                    "{}({}): could not allocate png struct\n",
                    dd.file,
                    dd.test.text()
                );
                // Terminate here, this error is not test specific.
                common::exit(1);
            }
        };

    let info = png.create_info_struct();
    let end = png.create_info_struct();
    let (mut info, mut end_info) = match (info, end) {
        (Some(i), Some(e)) => (i, e),
        _ => {
            let dd = d.borrow();
            err!(
                "{}({}): could not allocate png info\n",
                dd.file,
                dd.test.text()
            );
            common::exit(1);
        }
    };

    png.init_io_read(Box::new(SharedReader {
        data: Rc::clone(fp),
        pos: 0,
    }));

    // This is only done if requested by the caller; it interferes with the standard store/save mechanism.
    if set_callback {
        png.set_read_user_chunk_fn(1, Some(make_read_callback(d)));
    }

    // Handle each argument in turn; multiple settings are possible for the same chunk and multiple calls will occur
    // (the last one should override all preceding ones).
    for arg in argv.iter() {
        let equals = arg.find('=');

        if let Some(eq) = equals {
            let value = &arg[eq + 1..];
            let option = match value {
                "default" => PNG_HANDLE_CHUNK_AS_DEFAULT,
                "discard" => PNG_HANDLE_CHUNK_NEVER,
                "if-safe" => PNG_HANDLE_CHUNK_IF_SAFE,
                "save" => PNG_HANDLE_CHUNK_ALWAYS,
                _ => {
                    {
                        let dd = d.borrow();
                        err!(
                            "{}({}): {}: unrecognized chunk option\n",
                            dd.file,
                            dd.test.text(),
                            arg
                        );
                    }
                    return Err(display_exit(d));
                }
            };

            match eq {
                4 => {
                    // chunk name
                    let chunk = find(&d.borrow(), arg.as_bytes());
                    if chunk >= 0 {
                        let mut name = [0u8; 5];
                        name[..4].copy_from_slice(&d.borrow().chunk_info[chunk as usize].name);
                        png.set_keep_unknown_chunks(option, Some(&name), 1)?;
                        d.borrow_mut().chunk_info[chunk as usize].keep = option;
                        continue;
                    }
                }
                7 => {
                    // default
                    if &arg[..7] == "default" {
                        png.set_keep_unknown_chunks(option, None, 0)?;
                        d.borrow_mut().keep = option;
                        continue;
                    }
                }
                3 => {
                    // all
                    if &arg[..3] == "all" {
                        png.set_keep_unknown_chunks(option, None, -1)?;
                        let mut dd = d.borrow_mut();
                        dd.keep = option;
                        for c in dd.chunk_info.iter_mut() {
                            if c.all {
                                c.keep = option;
                            }
                        }
                        continue;
                    }
                }
                _ => {} // some misplaced =
            }
        }

        {
            let dd = d.borrow();
            err!(
                "{}({}): {}: unrecognized chunk argument\n",
                dd.file,
                dd.test.text(),
                arg
            );
        }
        return Err(display_exit(d));
    }

    png.read_info(&mut info)?;

    let npasses: i32;
    match png.get_interlace_type(&info) as i32 {
        x if x == PNG_INTERLACE_NONE as i32 => npasses = 1,
        x if x == PNG_INTERLACE_ADAM7 as i32 => npasses = PNG_INTERLACE_ADAM7_PASSES,
        _ => {
            // Hard error because it is not test specific
            let dd = d.borrow();
            err!("{}({}): invalid interlace type\n", dd.file, dd.test.text());
            common::exit(1);
        }
    }

    // Skip the image data, if IDAT is not being handled then don't do this because it will cause a CRC error.
    if d.borrow().chunk_info[0].keep == PNG_HANDLE_CHUNK_AS_DEFAULT {
        png.start_read_image()?;
        let height = png.get_image_height(&info);

        if npasses > 1 {
            let width = png.get_image_width(&info);

            for ipass in 0..npasses {
                let w_pass = png_pass_cols(width, ipass as u32);

                if w_pass > 0 {
                    for y in 0..height {
                        if common::png_row_in_interlace_pass(y, ipass as u32) {
                            png.read_row(None, None)?;
                        }
                    }
                }
            }
        } else {
            // not interlaced
            for _y in 0..height {
                png.read_row(None, None)?;
            }
        }
    }

    png.read_end(Some(&mut end_info))?;

    flags[0] = get_valid(d, &png, &info)?;
    flags[1] = get_unknown(d, &png, &info, false /* before IDAT */);

    // Only png_read_png sets PNG_INFO_IDAT!
    let idat_keep = d.borrow().chunk_info[0].keep;
    flags[(idat_keep != PNG_HANDLE_CHUNK_AS_DEFAULT) as usize] |= PNG_INFO_IDAT;

    flags[2] = get_valid(d, &png, &end_info)?;
    flags[3] = get_unknown(d, &png, &end_info, true /* after IDAT */);

    // clean_display(d)
    Png::destroy_read_struct(png, Some(info), Some(end_info));

    let keep = d.borrow().keep;
    Ok(keep)
}

// C: pngunknown.c:check_error
fn check_error(d: &Dp, flags: u32, message: &str) {
    let mut flags = flags;
    while flags != 0 {
        let flag = flags & (flags as i32).wrapping_neg() as u32;
        let mut dd = d.borrow_mut();
        let i = find_by_flag(&dd, flag);

        err!(
            "{}({}): chunk {}: {}\n",
            dd.file,
            dd.test.text(),
            String::from_utf8_lossy(&dd.chunk_info[i].name),
            message
        );
        dd.error_count += 1;

        flags &= !flag;
    }
}

// C: pngunknown.c:check_handling
fn check_handling(
    d: &Dp,
    def: i32,
    chunks: u32,
    known: u32,
    unknown: u32,
    position: &str,
    set_callback: bool,
) {
    let mut chunks = chunks;
    while chunks != 0 {
        let flag = chunks & (chunks as i32).wrapping_neg() as u32;
        let (i, mut keep, is_unknown, name) = {
            let dd = d.borrow();
            let i = find_by_flag(&dd, flag);
            (
                i,
                dd.chunk_info[i].keep,
                dd.chunk_info[i].unknown,
                dd.chunk_info[i].name,
            )
        };
        let typ: &str;
        let mut errorx: Option<&str> = None;
        let _ = i;

        if is_unknown {
            if keep == PNG_HANDLE_CHUNK_AS_DEFAULT {
                typ = "UNKNOWN (default)";
                keep = def;
            } else {
                typ = "UNKNOWN (specified)";
            }

            if flag & known != 0 {
                errorx = Some("chunk processed");
            } else {
                match keep {
                    PNG_HANDLE_CHUNK_AS_DEFAULT => {
                        if flag & unknown != 0 {
                            errorx = Some("DEFAULT: unknown chunk saved");
                        }
                    }
                    PNG_HANDLE_CHUNK_NEVER => {
                        if flag & unknown != 0 {
                            errorx = Some("DISCARD: unknown chunk saved");
                        }
                    }
                    PNG_HANDLE_CHUNK_IF_SAFE => {
                        if ancillary(&name) {
                            if flag & unknown == 0 {
                                errorx = Some("IF-SAFE: unknown ancillary chunk lost");
                            }
                        } else if flag & unknown != 0 {
                            errorx = Some("IF-SAFE: unknown critical chunk saved");
                        }
                    }
                    PNG_HANDLE_CHUNK_ALWAYS => {
                        if flag & unknown == 0 {
                            errorx = Some("SAVE: unknown chunk lost");
                        }
                    }
                    _ => errorx = Some("internal error: bad keep"),
                }
            }
        } else {
            // known chunk
            typ = "KNOWN";

            if flag & known != 0 {
                // chunk was processed, it won't have been saved because that is caught below when checking for
                // inconsistent processing.
                if keep != PNG_HANDLE_CHUNK_AS_DEFAULT {
                    errorx = Some("!DEFAULT: known chunk processed");
                }
            } else {
                // not processed
                match keep {
                    PNG_HANDLE_CHUNK_AS_DEFAULT => {
                        errorx = Some("DEFAULT: known chunk not processed")
                    }
                    PNG_HANDLE_CHUNK_NEVER => {
                        if flag & unknown != 0 {
                            errorx = Some("DISCARD: known chunk saved");
                        }
                    }
                    PNG_HANDLE_CHUNK_IF_SAFE => {
                        if ancillary(&name) {
                            if flag & unknown == 0 {
                                errorx = Some("IF-SAFE: known ancillary chunk lost");
                            }
                        } else if flag & unknown != 0 {
                            errorx = Some("IF-SAFE: known critical chunk saved");
                        }
                    }
                    PNG_HANDLE_CHUNK_ALWAYS => {
                        if flag & unknown == 0 {
                            errorx = Some("SAVE: known chunk lost");
                        }
                    }
                    _ => errorx = Some("internal error: bad keep (2)"),
                }
            }
        }

        if let Some(e) = errorx {
            let mut dd = d.borrow_mut();
            dd.error_count += 1;
            err!(
                "{}({}{}): {} {} {}: {}\n",
                dd.file,
                dd.test.text(),
                if set_callback { ",callback" } else { "" },
                typ,
                String::from_utf8_lossy(&name),
                position,
                e
            );
        }

        chunks &= !flag;
    }
}

// C: pngunknown.c:perform_one_test
fn perform_one_test(
    fp: &Rc<Vec<u8>>,
    argv: &[&str],
    default_flags: &[u32; 4],
    d: &Dp,
    set_callback: bool,
) -> Result<()> {
    let mut flags = [[0u32; 4]; 2];

    // rewind(fp) is implicit: `check` reads from the start of the shared copy.
    clear_keep(d);
    flags[0] = *default_flags;

    let def = check(fp, argv, &mut flags[1], d, set_callback)?;

    // If IDAT is being handled as unknown the image read is skipped and all the IDATs after the first end up in the
    // end info struct, so in this case add IDAT to the list of unknowns.  (Do this after 'check' above sets the
    // chunk_info 'keep' fields.)
    //
    // Note that the flag setting has to be in the 'known' field to avoid triggering the consistency check below and
    // the flag must only be set if there are multiple IDATs, so if the check above did find an unknown IDAT after
    // IDAT.
    if d.borrow().chunk_info[0].keep != PNG_HANDLE_CHUNK_AS_DEFAULT
        && (flags[1][3] & PNG_INFO_IDAT) != 0
    {
        flags[0][2] |= PNG_INFO_IDAT;
    }

    // Chunks should either be known or unknown, never both and this should apply whether the chunk is before or
    // after the IDAT (actually, the app can probably change this by swapping the handling after the image, but this
    // test does not do that.)
    check_error(
        d,
        (flags[0][0] | flags[0][2]) & (flags[0][1] | flags[0][3]),
        "chunk handled inconsistently in count tests",
    );
    check_error(
        d,
        (flags[1][0] | flags[1][2]) & (flags[1][1] | flags[1][3]),
        "chunk handled inconsistently in option tests",
    );

    // Now find out what happened to each chunk before and after the IDAT and determine if the behavior was correct.
    // First some basic sanity checks, any known chunk should be known in the original count, any unknown chunk should
    // be either known or unknown in the original.
    {
        let test = flags[1][0] & !flags[0][0];
        check_error(d, test, "new known chunk before IDAT");
        let test = flags[1][1] & !(flags[0][0] | flags[0][1]);
        check_error(d, test, "new unknown chunk before IDAT");
        let test = flags[1][2] & !flags[0][2];
        check_error(d, test, "new known chunk after IDAT");
        let test = flags[1][3] & !(flags[0][2] | flags[0][3]);
        check_error(d, test, "new unknown chunk after IDAT");
    }

    // Now each chunk in the original list should have been handled according to the options set for that chunk,
    // regardless of whether libpng knows about it or not.
    check_handling(
        d,
        def,
        flags[0][0] | flags[0][1],
        flags[1][0],
        flags[1][1],
        "before IDAT",
        set_callback,
    );
    check_handling(
        d,
        def,
        flags[0][2] | flags[0][3],
        flags[1][2],
        flags[1][3],
        "after IDAT",
        set_callback,
    );
    Ok(())
}

// C: pngunknown.c:perform_one_test_safe
fn perform_one_test_safe(
    fp: &Rc<Vec<u8>>,
    argv: &[&str],
    default_flags: &[u32; 4],
    d: &Dp,
    test: &str,
) {
    // if (setjmp(d->error_return) == 0)
    d.borrow_mut().test = TestName::Named(test.to_string()); // allow use of d->error_return
    let r = (|| -> Result<()> {
        // PNG_SAVE_UNKNOWN_CHUNKS_SUPPORTED
        perform_one_test(fp, argv, default_flags, d, false)?;
        // PNG_READ_USER_CHUNKS_SUPPORTED
        perform_one_test(fp, argv, default_flags, d, true)?;
        Ok(())
    })();
    if r.is_ok() {
        d.borrow_mut().test = TestName::Init; // prevent use of d->error_return
    }
}

/// The C `standard_tests[]`: (test name, its arguments).
fn standard_tests() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        ("discard", vec!["default=discard"]),
        ("save", vec!["default=save"]),
        ("if-safe", vec!["default=if-safe"]),
        ("vpAg", vec!["vpAg=if-safe"]),
        ("sTER", vec!["sTER=if-safe"]),
        ("IDAT", vec!["default=discard", "IDAT=save"]),
        (
            "sAPI",
            vec![
                "bKGD=save",
                "cHRM=save",
                "gAMA=save",
                "all=discard",
                "iCCP=save",
                "sBIT=save",
                "sRGB=save",
                "eXIf=save",
            ],
        ),
    ]
}

// C: pngunknown.c:usage
fn usage(program: &str, reason: &str) -> ! {
    err!(
        "pngunknown: {}: usage:\n {} [--strict] --default|{{(CHNK|default|all)=(default|discard|if-safe|save)}} testfile.png\n",
        reason,
        program
    );
    common::exit(99);
}

/// `strerror(errno)` text of an I/O error (Rust appends " (os error N)").
fn strerror(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(p) => s[..p].to_string(),
        None => s,
    }
}

// C: pngunknown.c:main
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let program = args.first().cloned().unwrap_or_default();
    let d = init_display(&program);

    let mut strict = false;
    let mut default_tests = false;
    let count_argv = ["default=save"];
    let mut touch_file: Option<String> = None;

    // while (++argv, --argc > 0)
    let mut idx = 1usize;
    let mut argc = args.len() as i64 - 1; // after the first ++argv/--argc
    while argc > 0 {
        let a = args[idx].as_str();
        if a == "--strict" {
            strict = true;
        } else if a == "--default" {
            default_tests = true;
        } else if a == "--touch" {
            if argc > 1 {
                idx += 1;
                argc -= 1;
                touch_file = Some(args[idx].clone());
            } else {
                usage(&program, "--touch: missing file name");
            }
        } else {
            break;
        }
        idx += 1;
        argc -= 1;
    }

    // A file name is required, but there should be no other arguments if --default was specified.
    if argc <= 0 {
        usage(&program, "missing test file");
    } else if default_tests && argc != 1 {
        usage(&program, "extra arguments");
    }

    // The name of the test file is the last argument; remove it.
    let last = idx + argc as usize - 1;
    argc -= 1;
    let file_name = args[last].clone();
    d.borrow_mut().file = file_name.clone();
    let opt_args: Vec<&str> = args[idx..idx + argc as usize]
        .iter()
        .map(|s| s.as_str())
        .collect();

    let fp = match std::fs::read(&file_name) {
        Ok(v) => Rc::new(v),
        Err(e) => {
            // perror(d.file)
            err!("{}: {}\n", file_name, strerror(&e));
            common::exit(99);
        }
    };

    // First find all the chunks, known and unknown, in the test file, a failure here aborts the whole test.
    let mut default_flags = [0u32; 4]; // valid,unknown{before,after}
    let r = check(&fp, &count_argv, &mut default_flags, &d, false);
    if !matches!(r, Ok(k) if k == PNG_HANDLE_CHUNK_ALWAYS) {
        err!("{}: {}: internal error\n", program, file_name);
        common::exit(99);
    }

    // Now find what the various supplied options cause to change:
    if !default_tests {
        d.borrow_mut().test = TestName::Cmd; // acts as a flag to say exit, do not longjmp
        let _ = perform_one_test(&fp, &opt_args, &default_flags, &d, false);
        let _ = perform_one_test(&fp, &opt_args, &default_flags, &d, true);
        d.borrow_mut().test = TestName::Init;
    } else {
        // Set the exit_test pointer here so we can continue after a libpng error.
        for (this_test, targs) in standard_tests() {
            let count = display_rc(&d, strict);

            perform_one_test_safe(&fp, &targs, &default_flags, &d, this_test);

            let new_count = display_rc(&d, strict);

            let result = if new_count == count { "PASS" } else { "FAIL" };

            out!("{}: {} {}\n", result, program, this_test);
        }
    }

    if display_rc(&d, strict) == 0 {
        // Success, touch the success file if appropriate
        if let Some(tf) = touch_file {
            match std::fs::File::create(&tf) {
                Ok(mut f) => {
                    let ok =
                        f.write_all(b"PNG unknown tests succeeded\n").is_ok() && f.flush().is_ok();
                    if !ok {
                        err!("{}: write failed\n", tf);
                        common::exit(99);
                    }
                }
                Err(_) => {
                    err!("{}: open failed\n", tf);
                    common::exit(99);
                }
            }
        }

        common::exit(0);
    }

    common::exit(1);
}
