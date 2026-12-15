//! Rust port of `pngtest.c`: read a PNG, write it out again through the library, compare the two files. Same options
//! (`-m`, `-mv`/`-vm`, `-v`, `--strict`, `--relaxed`, `--xfail`), same text (all of it goes to stdout: the C defines
//! `STDERR` as `stdout`), same exit codes, same written file bytes.
//!
//! Configuration: the C file is compiled against the default prebuilt `pnglibconf.h` (cargo feature `full-config`
//! mirrors the full-feature header: only `PNG_IGNORE_ADLER32` matters here; `fixed-arithmetic` mirrors a header
//! without `PNG_FLOATING_ARITHMETIC_SUPPORTED`). `PNG_DEBUG` is 0 in every build, so the "validate memory allocation"
//! block (`png_debug_malloc` / `png_debug_free`, guarded by `PNG_USER_MEM_SUPPORTED && PNG_DEBUG`) is not compiled in
//! the reference binary and has no counterpart here (rs-libpng has no user allocator hooks; allocation is `Vec`).
//!
//! DEVIATION: the C user-chunk callback asks `png_get_valid(png_ptr, info_ptr, PNG_INFO_PLTE)` on the info struct that
//! is being filled. A Rust callback cannot borrow that `Info` while `read_info` holds it, so it asks the equivalent
//! `png_ptr->mode & PNG_HAVE_PLTE`, which `png_handle_PLTE` sets in the same step as `png_set_PLTE` (valid PLTE only).
// C: pngtest.c
#![allow(non_upper_case_globals)] // the png.h constant names (`PNG_TEXT_COMPRESSION_zTXt`) are patterns below

use png_progs::common::{self, cstr_lossy, out_bytes};
use png_progs::out;
use rs_libpng::png::{self, PNG_HEADER_VERSION_STRING, PNG_LIBPNG_VER_STRING};
use rs_libpng::*;
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{BufWriter, Read};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// `Z_FILTERED` (zlib.h)
const Z_FILTERED: i32 = 1;

// ---- the file-scope variables of pngtest.c --------------------------------------------------------------------

static VERBOSE: AtomicI32 = AtomicI32::new(0);
static STRICT: AtomicI32 = AtomicI32::new(0);
static RELAXED: AtomicI32 = AtomicI32::new(0);
static XFAIL: AtomicI32 = AtomicI32::new(0);
static UNSUPPORTED_CHUNKS: AtomicI32 = AtomicI32::new(0);
static ERROR_COUNT: AtomicI32 = AtomicI32::new(0);
static WARNING_COUNT: AtomicI32 = AtomicI32::new(0);
static STATUS_PASS: AtomicI32 = AtomicI32::new(1);
static STATUS_DOTS_REQUESTED: AtomicI32 = AtomicI32::new(0);
static STATUS_DOTS: AtomicI32 = AtomicI32::new(1);
static ZERO_SAMPLES: AtomicU32 = AtomicU32::new(0);
static TIME_CHUNK_PRESENT: AtomicI32 = AtomicI32::new(0);
/// `tIME_string[29]` = "tIME chunk is not present"
static TIME_STRING: Mutex<[u8; 29]> = Mutex::new(*b"tIME chunk is not present\0\0\0\0");

fn verbose() -> i32 {
    VERBOSE.load(Relaxed)
}
fn strict() -> i32 {
    STRICT.load(Relaxed)
}

/// `fprintf(STDERR, ...)`: STDERR is stdout in pngtest.c.
macro_rules! serr {
    ($($arg:tt)*) => { out!($($arg)*) };
}

// ---- row callbacks ---------------------------------------------------------------------------------------------

// C: pngtest.c:read_row_callback
fn read_row_callback(png: &mut Png, row_number: u32, pass: i32) -> Result<()> {
    // The callback should always receive correct parameters.
    if row_number > PNG_UINT_31_MAX {
        return Err(png.error("read_row_callback: bad row number"));
    }
    if !(0..=7).contains(&pass) {
        return Err(png.error("read_row_callback: bad pass"));
    }
    if STATUS_PASS.load(Relaxed) != pass {
        serr!("\n Pass {}: ", pass);
        STATUS_PASS.store(pass, Relaxed);
        STATUS_DOTS.store(31, Relaxed);
    }
    let dots = STATUS_DOTS.load(Relaxed) - 1;
    STATUS_DOTS.store(dots, Relaxed);
    if dots == 0 {
        serr!("\n         ");
        STATUS_DOTS.store(30, Relaxed);
    }
    serr!("r");
    Ok(())
}

// C: pngtest.c:write_row_callback
fn write_row_callback(png: &mut Png, row_number: u32, pass: i32) -> Result<()> {
    if row_number > PNG_UINT_31_MAX {
        return Err(png.error("write_row_callback: bad row number"));
    }
    if !(0..=7).contains(&pass) {
        return Err(png.error("write_row_callback: bad pass"));
    }
    serr!("w");
    Ok(())
}

// C: pngtest.c:read_user_callback (does nothing; the checks of its arguments cannot fail here)
fn read_user_callback(_png: &mut Png, _row_info: &mut RowInfo, _data: &mut [u8]) -> Result<()> {
    Ok(())
}

// C: pngtest.c:count_zero_samples
fn count_zero_samples(_png: &mut Png, row_info: &mut RowInfo, data: &mut [u8]) -> Result<()> {
    let at = |i: usize| -> i32 { data.get(i).copied().unwrap_or(0) as i32 };
    let mut dp = 0usize;
    let mut zero = ZERO_SAMPLES.load(Relaxed);

    // Counts the number of zero samples (or zero pixels if color_type is 3
    if row_info.color_type == 0 || row_info.color_type == 3 {
        let mut pos: i32 = 0;
        for _n in 0..row_info.width {
            if row_info.bit_depth == 1 {
                let p = pos;
                pos += 1;
                if ((at(dp) << p) & 0x80) == 0 {
                    zero = zero.wrapping_add(1);
                }
                if pos == 8 {
                    pos = 0;
                    dp += 1;
                }
            }

            if row_info.bit_depth == 2 {
                pos += 2;
                if ((at(dp) << pos) & 0xc0) == 0 {
                    zero = zero.wrapping_add(1);
                }
                if pos == 8 {
                    pos = 0;
                    dp += 1;
                }
            }

            if row_info.bit_depth == 4 {
                pos += 4;
                if ((at(dp) << pos) & 0xf0) == 0 {
                    zero = zero.wrapping_add(1);
                }
                if pos == 8 {
                    pos = 0;
                    dp += 1;
                }
            }

            if row_info.bit_depth == 8 {
                let v = at(dp);
                dp += 1;
                if v == 0 {
                    zero = zero.wrapping_add(1);
                }
            }

            if row_info.bit_depth == 16 {
                if (at(dp) | at(dp + 1)) == 0 {
                    zero = zero.wrapping_add(1);
                }
                dp += 2;
            }
        }
    } else {
        // Other color types
        let mut color_channels = row_info.channels as i32;
        if row_info.color_type > 3 {
            color_channels -= 1;
        }
        for _n in 0..row_info.width {
            for _channel in 0..color_channels {
                if row_info.bit_depth == 8 {
                    let v = at(dp);
                    dp += 1;
                    if v == 0 {
                        zero = zero.wrapping_add(1);
                    }
                }
                if row_info.bit_depth == 16 {
                    if (at(dp) | at(dp + 1)) == 0 {
                        zero = zero.wrapping_add(1);
                    }
                    dp += 2;
                }
            }
            if row_info.color_type > 3 {
                dp += 1;
                if row_info.bit_depth == 16 {
                    dp += 1;
                }
            }
        }
    }
    ZERO_SAMPLES.store(zero, Relaxed);
    Ok(())
}

// ---- warning / error handlers ----------------------------------------------------------------------------------

/// `"\n%s: libpng warning: %s\n"` with the file name from `error_parameters` (`UNKNOWN (ERROR!)` when absent).
// C: pngtest.c:pngtest_warning
fn pngtest_warning(name: Option<&str>, message: &[u8]) {
    let name = name.unwrap_or("UNKNOWN (ERROR!)");
    WARNING_COUNT.fetch_add(1, Relaxed);
    let mut v = Vec::new();
    v.extend_from_slice(b"\n");
    v.extend_from_slice(name.as_bytes());
    v.extend_from_slice(b": libpng warning: ");
    v.extend_from_slice(message);
    v.extend_from_slice(b"\n");
    out_bytes(&v);
}

// C: pngtest.c:pngtest_error ("We can return because png_error calls the default handler" -> `None`)
fn pngtest_error(name: Option<&str>, message: &[u8]) {
    ERROR_COUNT.fetch_add(1, Relaxed);
    pngtest_warning(name, message);
}

// ---- user chunk support (sTER and vpAg) --------------------------------------------------------------------------

/// Used for location and order; zero means nothing.
const HAVE_STER: i32 = 0x01;
const HAVE_VPAG: i32 = 0x02;
const BEFORE_PLTE: i32 = 0x10;
const BEFORE_IDAT: i32 = 0x20;
const AFTER_IDAT: i32 = 0x40;

// C: pngtest.c:user_chunk_info
#[derive(Default)]
struct UserChunkInfo {
    vpag_width: u32,
    vpag_height: u32,
    vpag_units: u8,
    ster_mode: u8,
    location: [i32; 2],
}

type UserChunkShared = Rc<RefCell<UserChunkInfo>>;

// C: pngtest.c:set_chunk_location
fn set_chunk_location(png: &Png, data: &mut UserChunkInfo, info_present: bool, what: i32) -> bool {
    if (data.location[0] & what) != 0 || (data.location[1] & what) != 0 {
        return false; // we already have one of these
    }
    // Find where we are (the code below zeroes info_ptr to indicate that the chunks before the first IDAT have been
    // read.)
    let location = if !info_present {
        what | AFTER_IDAT // after IDAT
    } else if (png.mode & PNG_HAVE_PLTE) != 0 {
        what | BEFORE_IDAT // png_get_valid(png_ptr, info_ptr, PNG_INFO_PLTE)
    } else {
        what | BEFORE_PLTE
    };
    if data.location[0] == 0 {
        data.location[0] = location;
    } else {
        data.location[1] = location;
    }
    true // handled
}

// C: pngtest.c:read_user_chunk_callback
fn read_user_chunk_callback(
    png: &mut Png,
    chunk: &mut UnknownChunk,
    shared: &UserChunkShared,
    info_present: &Cell<bool>,
) -> Result<i32> {
    if png.get_user_chunk_ptr() == 0 {
        return Err(png.error("lost pointer to user chunk data"));
    }
    let mut my = shared.borrow_mut();

    // Return one of the following: -n chunk had an error, 0 did not recognize, n success.
    if chunk.name[0] == 115 && chunk.name[1] == 84 && chunk.name[2] == 69 && chunk.name[3] == 82 {
        // Found sTER chunk
        if chunk.data.len() != 1 {
            return Ok(-1); // Error return
        }
        if chunk.data[0] != 0 && chunk.data[0] != 1 {
            return Ok(-1); // Invalid mode
        }
        if set_chunk_location(png, &mut my, info_present.get(), HAVE_STER) {
            my.ster_mode = chunk.data[0];
            return Ok(1);
        } else {
            return Ok(0); // duplicate sTER - give it to libpng
        }
    }

    if chunk.name[0] != 118 || chunk.name[1] != 112 || chunk.name[2] != 65 || chunk.name[3] != 103 {
        return Ok(0); // Did not recognize
    }

    // Found ImageMagick vpAg chunk
    if chunk.data.len() != 9 {
        return Ok(-1); // Error return
    }
    if !set_chunk_location(png, &mut my, info_present.get(), HAVE_VPAG) {
        return Ok(0); // duplicate vpAg
    }
    my.vpag_width = png.get_uint_31(&chunk.data[0..4])?;
    my.vpag_height = png.get_uint_31(&chunk.data[4..8])?;
    my.vpag_units = chunk.data[8];
    Ok(1)
}

// C: pngtest.c:write_sTER_chunk
fn write_ster_chunk(write_ptr: &mut Png, data: &UserChunkInfo) -> Result<()> {
    if verbose() != 0 {
        serr!("\n stereo mode = {}\n", data.ster_mode as i32);
    }
    write_ptr.write_chunk(b"sTER", &[data.ster_mode])
}

// C: pngtest.c:write_vpAg_chunk
fn write_vpag_chunk(write_ptr: &mut Png, data: &UserChunkInfo) -> Result<()> {
    if verbose() != 0 {
        serr!(
            " vpAg = {} x {}, units = {}\n",
            data.vpag_width,
            data.vpag_height,
            data.vpag_units as i32
        );
    }
    let mut d = [0u8; 9];
    png::save_uint_32(&mut d[0..4], data.vpag_width);
    png::save_uint_32(&mut d[4..8], data.vpag_height);
    d[8] = data.vpag_units;
    write_ptr.write_chunk(b"vpAg", &d)
}

// C: pngtest.c:write_chunks
fn write_chunks(write_ptr: &mut Png, data: &UserChunkShared, location: i32) -> Result<()> {
    let data = data.borrow();
    // Notice that this preserves the original chunk order, however chunks intercepted by the callback will be
    // written *after* chunks passed to libpng.
    for i in 0..2 {
        if data.location[i] == (location | HAVE_STER) {
            write_ster_chunk(write_ptr, &data)?;
        } else if data.location[i] == (location | HAVE_VPAG) {
            write_vpag_chunk(write_ptr, &data)?;
        }
    }
    Ok(())
}

// ---- text support check -------------------------------------------------------------------------------------------

// C: pngtest.c:pngtest_check_text_support (every compression mode is supported by the write side in both configs)
fn pngtest_check_text_support(png: &mut Png, text: &[Text]) -> Result<()> {
    let mut num_text = text.len();
    while num_text > 0 {
        num_text -= 1;
        match text[num_text].compression {
            PNG_TEXT_COMPRESSION_NONE => {}
            PNG_TEXT_COMPRESSION_zTXt => {}
            PNG_ITXT_COMPRESSION_NONE | PNG_ITXT_COMPRESSION_zTXt => {}
            _ => {
                // This is an error
                return Err(png.error("invalid text chunk compression field"));
            }
        }
    }
    Ok(())
}

// ---- test_one_file ---------------------------------------------------------------------------------------------

/// Which `png_struct` raised the error: selects the `setjmp` branch of the C.
enum Side {
    Read,
    Write,
}

/// All the libpng objects of one `test_one_file` run.
struct Ctx {
    read_ptr: Option<Box<Png>>,
    read_info: Box<Info>,
    end_info: Box<Info>,
    write_ptr: Option<Box<Png>>,
    write_info: Box<Info>,
    write_end_info: Box<Info>,
}

/// `fread(buf, 1, buf.len(), f)`
fn fread(f: &mut File, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    n
}

/// `fprintf(STDERR, "%s", ...)` for a string that may come from the command line.
fn name_of(n: Option<&str>) -> String {
    n.unwrap_or("(null)").to_string()
}

// C: pngtest.c:test_one_file (everything between the two setjmp() calls and the destroy calls)
fn transfer(
    c: &mut Ctx,
    uc: &UserChunkShared,
    info_present: &Rc<Cell<bool>>,
) -> std::result::Result<(), Side> {
    let read_ptr: &mut Png = c.read_ptr.as_mut().expect("read struct");
    let write_ptr: &mut Png = c.write_ptr.as_mut().expect("write struct");
    let read_info = &mut c.read_info;
    let end_info = &mut c.end_info;
    let write_info = &mut c.write_info;
    let write_end_info = &mut c.write_end_info;

    macro_rules! r {
        ($e:expr) => {
            $e.map_err(|_| Side::Read)?
        };
    }
    macro_rules! w {
        ($e:expr) => {
            $e.map_err(|_| Side::Write)?
        };
    }

    // png_set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS) on both
    r!(read_ptr.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0));
    w!(write_ptr.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0));

    r!(read_ptr.read_info(read_info));

    // This is a bit of a hack; remove the info_ptr to indicate that we are after the IDAT.
    info_present.set(false);

    let num_passes: i32;
    let (width, height, bit_depth, color_type);
    {
        let ihdr = r!(read_ptr.get_IHDR(read_info));
        width = ihdr.width;
        height = ihdr.height;
        bit_depth = ihdr.bit_depth;
        color_type = ihdr.color_type;
        w!(write_ptr.set_IHDR(
            write_info,
            ihdr.width,
            ihdr.height,
            ihdr.bit_depth,
            ihdr.color_type,
            ihdr.interlace_type,
            ihdr.compression_type,
            ihdr.filter_type
        ));
        // num_passes may not be available below if interlace support is not provided by libpng for both read and
        // write.
        match ihdr.interlace_type {
            PNG_INTERLACE_NONE => num_passes = 1,
            PNG_INTERLACE_ADAM7 => num_passes = 7,
            _ => return Err(r_err(read_ptr.error("invalid interlace type"))),
        }
    }
    let _ = (width, color_type);

    // PNG_FIXED_POINT_SUPPORTED
    if let Some(x) = read_ptr.get_cHRM_fixed(read_info) {
        write_ptr.set_cHRM_fixed(
            write_info, x.whitex, x.whitey, x.redx, x.redy, x.greenx, x.greeny, x.bluex, x.bluey,
        );
    }
    if let Some(gamma) = read_ptr.get_gAMA_fixed(read_info) {
        write_ptr.set_gAMA_fixed(write_info, gamma);
    }
    if let Some((max_cll, max_fall)) = read_ptr.get_cLLI_fixed(read_info) {
        w!(write_ptr.set_cLLI_fixed(write_info, max_cll, max_fall));
    }
    if let Some(m) = read_ptr.get_mDCV_fixed(read_info) {
        w!(write_ptr.set_mDCV_fixed(
            write_info,
            m.white_x,
            m.white_y,
            m.red_x,
            m.red_y,
            m.green_x,
            m.green_y,
            m.blue_x,
            m.blue_y,
            m.mastering_max_dl,
            m.mastering_min_dl
        ));
    }
    if let Some((cp, tf, mc, fr)) = read_ptr.get_cICP(read_info) {
        write_ptr.set_cICP(write_info, cp, tf, mc, fr);
    }
    if let Some(i) = read_ptr.get_iCCP(read_info) {
        let (name, ct, prof) = (i.name.to_vec(), i.compression_type, i.profile.to_vec());
        w!(write_ptr.set_iCCP(write_info, &name, ct, &prof));
    }
    if let Some(intent) = read_ptr.get_sRGB(read_info) {
        write_ptr.set_sRGB(write_info, intent);
    }
    if let Some((palette, num_palette)) = read_ptr.get_PLTE(read_info) {
        w!(write_ptr.set_PLTE(write_info, palette, num_palette));
    }
    if let Some(background) = read_ptr.get_bKGD(read_info) {
        write_ptr.set_bKGD(write_info, background);
    }
    if let Some((exif_length, exif)) = read_ptr.get_eXIf_1(read_info) {
        if exif_length > 1 {
            let mut v = b" eXIf type ".to_vec();
            v.push(exif[0]);
            v.push(exif[1]);
            v.extend_from_slice(format!(", {} bytes\n", exif_length).as_bytes());
            out_bytes(&v);
        }
        write_ptr.set_eXIf_1(write_info, exif);
    }
    if let Some(hist) = read_ptr.get_hIST(read_info) {
        write_ptr.set_hIST(write_info, hist);
    }
    if let Some((x, y, unit_type)) = read_ptr.get_oFFs(read_info) {
        write_ptr.set_oFFs(write_info, x, y, unit_type);
    }
    if let Some(p) = read_ptr.get_pCAL(read_info) {
        let params: Vec<&[u8]> = p.params.iter().map(|v| v.as_slice()).collect();
        w!(write_ptr.set_pCAL(
            write_info,
            p.purpose,
            p.x0,
            p.x1,
            p.pcal_type,
            p.nparams,
            p.units,
            &params
        ));
    }
    if let Some((rx, ry, unit_type)) = read_ptr.get_pHYs(read_info) {
        write_ptr.set_pHYs(write_info, rx, ry, unit_type);
    }
    if let Some(sig_bit) = read_ptr.get_sBIT(read_info) {
        write_ptr.set_sBIT(write_info, sig_bit);
    }
    #[cfg(not(feature = "fixed-arithmetic"))]
    {
        if let Some((unit, sw, sh)) = read_ptr.get_sCAL(read_info) {
            w!(write_ptr.set_sCAL(write_info, unit, sw, sh));
        }
    }
    #[cfg(feature = "fixed-arithmetic")]
    {
        if let Some((unit, sw, sh)) = read_ptr.get_sCAL_s(read_info) {
            w!(write_ptr.set_sCAL_s(write_info, unit, sw, sh));
        }
    }
    {
        let entries = read_ptr.get_sPLT(read_info);
        if !entries.is_empty() {
            w!(write_ptr.set_sPLT(write_info, entries));
        }
    }
    {
        let text = read_ptr.get_text(read_info);
        if !text.is_empty() {
            r!(pngtest_check_text_support(read_ptr, text));
            if verbose() != 0 {
                serr!("\n");
                for (i, t) in text.iter().enumerate() {
                    serr!("   Text compression[{}]={}\n", i, t.compression);
                }
            }
            w!(write_ptr.set_text(write_info, text));
        }
    }
    if let Some(mod_time) = read_ptr.get_tIME(read_info) {
        write_ptr.set_tIME(write_info, mod_time);
        update_time_string(mod_time);
    }
    if let Some(t) = read_ptr.get_tRNS(read_info) {
        let sample_max: i32 = 1i32.wrapping_shl(bit_depth as u32);
        // libpng doesn't reject a tRNS chunk with out-of-range samples
        let tc = t.trans_color;
        let bad = (color_type == PNG_COLOR_TYPE_GRAY as i32 && (tc.gray as i32) > sample_max)
            || (color_type == PNG_COLOR_TYPE_RGB as i32
                && ((tc.red as i32) > sample_max
                    || (tc.green as i32) > sample_max
                    || (tc.blue as i32) > sample_max));
        if !bad {
            w!(write_ptr.set_tRNS(write_info, t.trans_alpha, t.num_trans, Some(tc)));
        }
    }
    {
        let unknowns = read_ptr.get_unknown_chunks(read_info);
        if !unknowns.is_empty() {
            w!(write_ptr.set_unknown_chunks(write_info, unknowns));
        }
    }

    // Write the info in two steps so that if we write the 'unknown' chunks here they go to the correct place.
    w!(write_ptr.write_info_before_plte(write_info));
    w!(write_chunks(write_ptr, uc, BEFORE_PLTE)); // before PLTE
    w!(write_ptr.write_info(write_info));
    w!(write_chunks(write_ptr, uc, BEFORE_IDAT)); // after PLTE
    w!(write_ptr.write_info(write_end_info));
    w!(write_chunks(write_ptr, uc, AFTER_IDAT)); // after IDAT

    // Both must be defined for libpng to be able to handle the interlace.
    if read_ptr.set_interlace_handling() != num_passes {
        return Err(w_err(
            write_ptr.error("png_set_interlace_handling(read): wrong pass count "),
        ));
    }
    if write_ptr.set_interlace_handling() != num_passes {
        return Err(w_err(
            write_ptr.error("png_set_interlace_handling(write): wrong pass count "),
        ));
    }

    for _pass in 0..num_passes {
        for _y in 0..height {
            let rowbytes = read_ptr.get_rowbytes(read_info);
            let mut row_buf = r!(read_ptr.malloc(rowbytes));
            {
                let mut rows: [&mut [u8]; 1] = [&mut row_buf[..]];
                r!(read_ptr.read_rows(Some(&mut rows), None, 1));
            }
            w!(write_ptr.write_rows(&[&row_buf[..]]));
        }
    }

    // PNG_STORE_UNKNOWN_CHUNKS_SUPPORTED
    read_ptr.free_data(read_info, PNG_FREE_UNKN, -1);
    write_ptr.free_data(write_info, PNG_FREE_UNKN, -1);

    r!(read_ptr.read_end(Some(end_info)));
    {
        let text = read_ptr.get_text(end_info);
        if !text.is_empty() {
            r!(pngtest_check_text_support(read_ptr, text));
            if verbose() != 0 {
                serr!("\n");
                for (i, t) in text.iter().enumerate() {
                    serr!("   Text compression[{}]={}\n", i, t.compression);
                }
            }
            w!(write_ptr.set_text(write_end_info, text));
        }
    }
    if let Some((exif_length, exif)) = read_ptr.get_eXIf_1(end_info) {
        if exif_length > 1 {
            let mut v = b" eXIf type ".to_vec();
            v.push(exif[0]);
            v.push(exif[1]);
            v.extend_from_slice(format!(", {} bytes\n", exif_length).as_bytes());
            out_bytes(&v);
        }
        write_ptr.set_eXIf_1(write_end_info, exif);
    }
    if let Some(mod_time) = read_ptr.get_tIME(end_info) {
        write_ptr.set_tIME(write_end_info, mod_time);
        update_time_string(mod_time);
    }
    {
        let unknowns = read_ptr.get_unknown_chunks(end_info);
        if !unknowns.is_empty() {
            w!(write_ptr.set_unknown_chunks(write_end_info, unknowns));
        }
    }

    // PNG_WRITE_CUSTOMIZE_ZTXT_COMPRESSION_SUPPORTED: replicate the results from libpng versions prior to 1.5.4.
    write_ptr.set_text_compression_strategy(Z_FILTERED);

    // When the unknown vpAg/sTER chunks are written by pngtest the only way to do it is to write them *before*
    // calling png_write_end.
    w!(write_chunks(write_ptr, uc, AFTER_IDAT));

    w!(write_ptr.write_end(Some(write_end_info)));

    if verbose() != 0 {
        let iwidth = write_ptr.get_image_width(write_info);
        let iheight = write_ptr.get_image_height(write_info);
        serr!("\n Image width = {}, height = {}\n", iwidth, iheight);
    }
    Ok(())
}

fn r_err(_e: PngError) -> Side {
    Side::Read
}
fn w_err(_e: PngError) -> Side {
    Side::Write
}

/// `png_convert_to_rfc1123_buffer(tIME_string, mod_time)` plus the bookkeeping that follows it.
fn update_time_string(mod_time: &Time) {
    let mut s = TIME_STRING.lock().unwrap_or_else(|e| e.into_inner());
    if png::convert_to_rfc1123_buffer(&mut s, mod_time) {
        s[28] = 0;
    } else {
        // strncpy(tIME_string, "*** invalid time ***", sizeof tIME_string): zero padded
        let src = b"*** invalid time ***";
        s.fill(0);
        s[..src.len()].copy_from_slice(src);
        s[28] = 0;
    }
    TIME_CHUNK_PRESENT.fetch_add(1, Relaxed);
}

/// Test one file; 0 = pass, 1 = fail.
// C: pngtest.c:test_one_file
fn test_one_file(inname: Option<&str>, outname: &str) -> i32 {
    let iname = name_of(inname);
    let name_for_handlers: Option<String> = inname.map(|s| s.to_string());

    let fpin = match inname.map(File::open) {
        Some(Ok(f)) => f,
        _ => {
            serr!("Could not find input file {}\n", iname);
            return 1;
        }
    };
    let fpout = match File::create(outname) {
        Ok(f) => f,
        Err(_) => {
            serr!("Could not open output file {}\n", outname);
            drop(fpin);
            return 1;
        }
    };

    let mut read_ptr = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => {
            serr!("{} -> {}: libpng read error\n", iname, outname);
            return 1;
        }
    };
    {
        let n1 = name_for_handlers.clone();
        let n2 = name_for_handlers.clone();
        read_ptr.set_error_fn(
            1,
            Some(Box::new(move |_p: &mut Png, m: &[u8]| {
                pngtest_error(n1.as_deref(), m);
                None
            })),
            Some(Box::new(move |_p: &mut Png, m: &[u8]| {
                pngtest_warning(n2.as_deref(), m);
                None
            })),
        );
    }
    let mut write_ptr = match Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => {
            serr!("{} -> {}: libpng write error\n", iname, outname);
            return 1;
        }
    };
    {
        let n1 = name_for_handlers.clone();
        let n2 = name_for_handlers.clone();
        write_ptr.set_error_fn(
            1,
            Some(Box::new(move |_p: &mut Png, m: &[u8]| {
                pngtest_error(n1.as_deref(), m);
                None
            })),
            Some(Box::new(move |_p: &mut Png, m: &[u8]| {
                pngtest_warning(n2.as_deref(), m);
                None
            })),
        );
    }

    let read_info = read_ptr.create_info_struct().expect("info struct");
    let end_info = read_ptr.create_info_struct().expect("info struct");
    let write_info = write_ptr.create_info_struct().expect("info struct");
    let write_end_info = write_ptr.create_info_struct().expect("info struct");

    // init_user_chunk_info + png_set_read_user_chunk_fn
    let uc: UserChunkShared = Rc::new(RefCell::new(UserChunkInfo::default()));
    let info_present = Rc::new(Cell::new(true));
    {
        let uc2 = uc.clone();
        let ip2 = info_present.clone();
        read_ptr.set_read_user_chunk_fn(
            1,
            Some(Box::new(move |p: &mut Png, chunk: &mut UnknownChunk| {
                read_user_chunk_callback(p, chunk, &uc2, &ip2)
            })),
        );
    }

    // PNG_BENIGN_ERRORS_SUPPORTED
    if strict() != 0 {
        // Treat png_benign_error() as errors on read
        read_ptr.set_benign_errors(0);
        // Treat them as errors on write
        write_ptr.set_benign_errors(0);
        // if strict is not set, then app warnings and errors are treated as warnings in release builds, but not in
        // unstable builds; this can be changed with '--relaxed'.
    } else if RELAXED.load(Relaxed) != 0 {
        // Allow application (pngtest) errors and warnings to pass
        read_ptr.set_benign_errors(1);
        // Turn off CRC checking while reading
        read_ptr.set_crc_action(PNG_CRC_QUIET_USE, PNG_CRC_QUIET_USE);
        // Turn off ADLER32 checking while reading (PNG_IGNORE_ADLER32 only exists in the full-feature config)
        if cfg!(feature = "full-config") {
            read_ptr.set_option(PNG_IGNORE_ADLER32 as i32, PNG_OPTION_ON);
        }
        write_ptr.set_benign_errors(1);
    }

    // png_init_io
    read_ptr.init_io_read(Box::new(fpin));
    write_ptr.init_io_write(Box::new(BufWriter::with_capacity(4096, fpout)));

    if STATUS_DOTS_REQUESTED.load(Relaxed) == 1 {
        write_ptr.set_write_status_fn(Some(Box::new(write_row_callback)));
        read_ptr.set_read_status_fn(Some(Box::new(read_row_callback)));
    } else {
        write_ptr.set_write_status_fn(None);
        read_ptr.set_read_status_fn(None);
    }

    read_ptr.set_read_user_transform_fn(Some(Box::new(read_user_callback)));
    ZERO_SAMPLES.store(0, Relaxed);
    write_ptr.set_write_user_transform_fn(Some(Box::new(count_zero_samples)));

    let mut ctx = Ctx {
        read_ptr: Some(read_ptr),
        read_info,
        end_info,
        write_ptr: Some(write_ptr),
        write_info,
        write_end_info,
    };

    let result = transfer(&mut ctx, &uc, &info_present);

    // Destroy the structures (the error paths of the C print what they destroy when verbose).
    let destroy = |ctx: &mut Ctx| {
        if let Some(rp) = ctx.read_ptr.take() {
            let ri = std::mem::replace(&mut ctx.read_info, Box::new(Info::new()));
            let ei = std::mem::replace(&mut ctx.end_info, Box::new(Info::new()));
            Png::destroy_read_struct(rp, Some(ri), Some(ei));
        }
        if let Some(wp) = ctx.write_ptr.take() {
            wp.destroy_write_struct(Some(&mut ctx.write_info));
        }
    };

    match result {
        Err(Side::Read) => {
            serr!("{} -> {}: libpng read error\n", iname, outname);
            if verbose() != 0 {
                serr!("   destroy read structs\n");
            }
            if verbose() != 0 {
                serr!("   destroy write structs\n");
            }
            destroy(&mut ctx);
            return 1;
        }
        Err(Side::Write) => {
            serr!("{} -> {}: libpng write error\n", iname, outname);
            if verbose() != 0 {
                serr!("   destroying read structs\n");
            }
            if verbose() != 0 {
                serr!("   destroying write structs\n");
            }
            destroy(&mut ctx);
            return 1;
        }
        Ok(()) => {}
    }
    destroy(&mut ctx);
    drop(ctx);

    // Summarize any warnings or errors and in 'strict' mode fail the test. Unsupported chunks can result in warnings,
    // in that case ignore the strict setting, otherwise fail the test on warnings as well as errors.
    let error_count = ERROR_COUNT.load(Relaxed);
    let warning_count = WARNING_COUNT.load(Relaxed);
    let unsupported = UNSUPPORTED_CHUNKS.load(Relaxed);
    if error_count > 0 {
        // We don't really expect to get here because of the setjmp handling above, but this is safe.
        serr!(
            "\n  {}: {} libpng errors found ({} warnings)",
            iname,
            error_count,
            warning_count
        );
        if strict() != 0 {
            return 1;
        }
    } else if unsupported > 0 {
        serr!(
            "\n  {}: unsupported chunks ({}){}",
            iname,
            unsupported,
            if strict() != 0 {
                ": IGNORED --strict!"
            } else {
                ""
            }
        );
    } else if warning_count > 0 {
        serr!("\n  {}: {} libpng warnings found", iname, warning_count);
        if strict() != 0 {
            return 1;
        }
    }

    let mut fpin = match inname.map(File::open) {
        Some(Ok(f)) => f,
        _ => {
            serr!("Could not find file {}\n", iname);
            return 1;
        }
    };
    let mut fpout = match File::open(outname) {
        Ok(f) => f,
        Err(_) => {
            serr!("Could not find file {}\n", outname);
            return 1;
        }
    };

    // interlace_preserved is always 1
    loop {
        let mut inbuf = [0u8; 256];
        let mut outbuf = [0u8; 256];
        let num_in = fread(&mut fpin, &mut inbuf);
        let num_out = fread(&mut fpout, &mut outbuf);

        if num_in != num_out {
            serr!(
                "\nFiles {} and {} are of a different size\n",
                iname,
                outname
            );
            if UNSUPPORTED_CHUNKS.load(Relaxed) == 0 {
                question(&iname);
            }
            return if strict() != 0 && UNSUPPORTED_CHUNKS.load(Relaxed) == 0 {
                1
            } else {
                0
            };
        }
        if num_in == 0 {
            break;
        }
        if inbuf[..num_in] != outbuf[..num_in] {
            serr!("\nFiles {} and {} are different\n", iname, outname);
            if UNSUPPORTED_CHUNKS.load(Relaxed) == 0 {
                question(&iname);
            }
            // NOTE: the unsupported_chunks escape is permitted here because unsupported text chunk compression will
            // result in the compression mode being changed (to NONE) yet, in the test case, the result can be
            // exactly the same size!
            return if strict() != 0 && UNSUPPORTED_CHUNKS.load(Relaxed) == 0 {
                1
            } else {
                0
            };
        }
    }
    0
}

/// The "Was %s written with the same maximum IDAT chunk size ..." hint, printed once per process
/// (`static int wrote_question` of the C compare loop).
fn question(iname: &str) {
    let first = !WROTE_QUESTION.swap(true, Relaxed);
    if !first {
        return;
    }
    serr!(
        "   Was {} written with the same maximum IDAT chunk size ({} bytes),",
        iname,
        PNG_ZBUF_SIZE
    );
    serr!("\n   filtering heuristic (libpng default), compression");
    serr!(
        " level (zlib default),\n   and zlib version ({})?\n\n",
        rs_zlib::zutil::ZLIB_VERSION
    );
}

/// `static int wrote_question` of the compare loop (function-scope static: shared by all files of a `-m` run).
static WROTE_QUESTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// ---- main ------------------------------------------------------------------------------------------------------

// C: pngtest.c:main
fn main() {
    let args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let argc = args.len();
    let argv0 = args.first().cloned().unwrap_or_default();
    let argv = |i: usize| -> Option<&str> { args.get(i).map(|s| s.as_str()) };

    let mut inname: Option<String> = Some("pngtest.png".to_string());
    let mut outname = "pngout.png".to_string();
    let mut multiple = 0;
    let mut ierror = 0;

    serr!("\n Testing libpng version {}\n", PNG_LIBPNG_VER_STRING);
    serr!("   with zlib   version {}\n", rs_zlib::zutil::ZLIB_VERSION);
    serr!("{}", png::get_copyright());
    // Show the version of libpng used in building the library
    serr!(
        " library ({}):{}",
        png::access_version_number(),
        png::get_header_version()
    );
    // Show the version of libpng used in building the application
    serr!(
        " pngtest ({}):{}",
        PNG_LIBPNG_VER,
        PNG_HEADER_VERSION_STRING
    );

    if png::get_libpng_ver() != PNG_LIBPNG_VER_STRING {
        serr!("Warning: mismatching versions of png.h and png.c\n");
        serr!("  png.h version string: {}\n", PNG_LIBPNG_VER_STRING);
        serr!("  png.c version string: {}\n\n", png::get_libpng_ver());
        ierror += 1;
    }

    if argc > 1 {
        let a1 = args[1].as_str();
        if a1 == "-m" {
            multiple = 1;
            STATUS_DOTS_REQUESTED.store(0, Relaxed);
        } else if a1 == "-mv" || a1 == "-vm" {
            multiple = 1;
            VERBOSE.store(1, Relaxed);
            STATUS_DOTS_REQUESTED.store(1, Relaxed);
        } else if a1 == "-v" {
            VERBOSE.store(1, Relaxed);
            STATUS_DOTS_REQUESTED.store(1, Relaxed);
            inname = argv(2).map(|s| s.to_string());
        } else if a1 == "--strict" {
            STATUS_DOTS_REQUESTED.store(0, Relaxed);
            VERBOSE.store(1, Relaxed);
            inname = argv(2).map(|s| s.to_string());
            STRICT.fetch_add(1, Relaxed);
            RELAXED.store(0, Relaxed);
            multiple = 1;
        } else if a1 == "--relaxed" {
            STATUS_DOTS_REQUESTED.store(0, Relaxed);
            VERBOSE.store(1, Relaxed);
            inname = argv(2).map(|s| s.to_string());
            STRICT.store(0, Relaxed);
            RELAXED.fetch_add(1, Relaxed);
            multiple = 1;
        } else if a1 == "--xfail" {
            STATUS_DOTS_REQUESTED.store(0, Relaxed);
            VERBOSE.store(1, Relaxed);
            inname = argv(2).map(|s| s.to_string());
            STRICT.store(0, Relaxed);
            XFAIL.fetch_add(1, Relaxed);
            RELAXED.fetch_add(1, Relaxed);
            multiple = 1;
        } else {
            inname = Some(a1.to_string());
            STATUS_DOTS_REQUESTED.store(0, Relaxed);
        }
    }

    let verb = verbose() as usize;
    if multiple == 0 && argc == 3 + verb {
        outname = args[2 + verb].clone();
    }

    if (multiple == 0 && argc > 3 + verb) || (multiple != 0 && argc < 2) {
        serr!(
            "usage: {} [infile.png] [outfile.png]\n\t{} -m {{infile.png}}\n",
            argv0,
            argv0
        );
        serr!("  reads/writes one PNG file (without -m) or multiple files (-m)\n");
        serr!("  with -m {} is used as a temporary file\n", outname);
        common::exit(1);
    }

    let xfail = XFAIL.load(Relaxed) != 0;
    if multiple != 0 {
        for i in 2..argc {
            serr!("\n Testing {}:", args[i]);
            let kerror = test_one_file(Some(&args[i]), &outname);
            if kerror == 0 {
                serr!("\n PASS ({} zero samples)\n", ZERO_SAMPLES.load(Relaxed));
                if TIME_CHUNK_PRESENT.load(Relaxed) != 0 {
                    let s = *TIME_STRING.lock().unwrap_or_else(|e| e.into_inner());
                    serr!(" tIME = {}\n", cstr_lossy(&s));
                }
                TIME_CHUNK_PRESENT.store(0, Relaxed);
            } else if xfail {
                serr!(" XFAIL\n");
            } else {
                serr!(" FAIL\n");
                ierror += kerror;
            }
        }
    } else {
        for i in 0..3 {
            if i == 1 {
                STATUS_DOTS_REQUESTED.store(1, Relaxed);
            } else if verbose() == 0 {
                STATUS_DOTS_REQUESTED.store(0, Relaxed);
            }

            if i == 0 || verbose() == 1 || ierror != 0 {
                serr!("\n Testing {}:", name_of(inname.as_deref()));
            }

            let kerror = test_one_file(inname.as_deref(), &outname);

            if kerror == 0 {
                if verbose() == 1 || i == 2 {
                    serr!("\n PASS ({} zero samples)\n", ZERO_SAMPLES.load(Relaxed));
                    if TIME_CHUNK_PRESENT.load(Relaxed) != 0 {
                        let s = *TIME_STRING.lock().unwrap_or_else(|e| e.into_inner());
                        serr!(" tIME = {}\n", cstr_lossy(&s));
                    }
                }
            } else {
                if verbose() == 0 && i != 2 {
                    serr!("\n Testing {}:", name_of(inname.as_deref()));
                }
                if xfail {
                    serr!(" XFAIL\n");
                } else {
                    serr!(" FAIL\n");
                    ierror += kerror;
                }
            }
        }
    }

    if ierror == 0 {
        serr!(" libpng passes test\n");
    } else {
        serr!(" libpng FAILS test\n");
    }

    let dummy_ptr = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None);
    if let Some(dummy) = dummy_ptr {
        serr!(" Default limits:\n");
        serr!("  width_max  = {}\n", dummy.get_user_width_max());
        serr!("  height_max = {}\n", dummy.get_user_height_max());
        if dummy.get_chunk_cache_max() == 0 {
            serr!("  cache_max  = unlimited\n");
        } else {
            serr!("  cache_max  = {}\n", dummy.get_chunk_cache_max());
        }
        if dummy.get_chunk_malloc_max() == 0 {
            serr!("  malloc_max = unlimited\n");
        } else {
            serr!("  malloc_max = {}\n", dummy.get_chunk_malloc_max());
        }
        Png::destroy_read_struct(dummy, None, None);
    }

    common::exit(if ierror != 0 { 1 } else { 0 });
}
