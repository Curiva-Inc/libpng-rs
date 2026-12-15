//! Port of `contrib/pngminus/png2pnm.c` and `contrib/pngminus/pnm2png.c` (the `png2pnm` and `pnm2png` programs).
//! Bug-for-bug: the C quirks (static decoder state shared between the PNM and alpha files, `||` where `|` was meant,
//! the token-buffer handling of `fscan_pnm_token`, ...) are reproduced because the output must be byte-identical.
// C: contrib/pngminus/png2pnm.c, contrib/pngminus/pnm2png.c

use crate::cfile::*;
use crate::cutil::{self, args_bytes, path_of, stderr_write, stdout_close};
use rs_libpng::*;
use std::fs::File;
use std::io::BufReader;

fn eprint(s: &str) {
    stderr_write(s.as_bytes());
}

fn eprint_bytes(parts: &[&[u8]]) {
    let mut v = Vec::new();
    for p in parts {
        v.extend_from_slice(p);
    }
    stderr_write(&v);
}

/// `fopen(name, "wb")`
fn fopen_w(name: &[u8]) -> Option<COut> {
    File::create(path_of(name))
        .ok()
        .map(|f| COut::File(CFile::new(f)))
}

// ---------------------------------------------------------------------------------------------------------------
// png2pnm
// ---------------------------------------------------------------------------------------------------------------

// C: png2pnm.c:usage
fn usage_png2pnm() {
    eprint("PNG2PNM\n");
    eprint("   by Willem van Schaik, 1999\n");
    eprint("Usage:  png2pnm [options] <file>.png [<file>.pnm]\n");
    eprint("   or:  ... | png2pnm [options]\n");
    eprint("Options:\n");
    eprint("   -r[aw]   write pnm-file in binary format (P4/P5/P6) (default)\n");
    eprint("   -n[oraw] write pnm-file in ascii format (P1/P2/P3)\n");
    eprint("   -a[lpha] <file>.pgm write PNG alpha channel as pgm-file\n");
    eprint("   -h | -?  print this help-information\n");
}

enum PngIn {
    File(File),
}

/// `main` of png2pnm. Returns the exit status.
// C: png2pnm.c:main
pub fn png2pnm_main(argv: &[Vec<u8>]) -> i32 {
    let mut fp_rd: Option<PngIn> = None; // None == stdin
    let mut fp_wr: Option<COut> = None; // None == stdout
    let mut fp_al: Option<COut> = None;
    let mut fname_wr: Option<Vec<u8>> = None;
    let mut raw = true;
    let mut alpha = false;
    let argc = argv.len();
    let mut argi = 1;
    while argi < argc {
        let a = &argv[argi];
        if a.first() == Some(&b'-') {
            match a.get(1).copied().unwrap_or(0) {
                b'n' => raw = false,
                b'r' => raw = true,
                b'a' => {
                    alpha = true;
                    argi += 1;
                    // C: fopen(argv[argi]) with argv[argi] == NULL is undefined (crashes); report it as the
                    // "cannot create" error instead.
                    let name = argv.get(argi).cloned().unwrap_or_default();
                    match fopen_w(&name) {
                        Some(f) => fp_al = Some(f),
                        None => {
                            eprint("PNG2PNM\n");
                            eprint_bytes(&[
                                b"Error:  cannot create alpha-channel file ",
                                &name,
                                b"\n",
                            ]);
                            cutil::exit(1);
                        }
                    }
                }
                b'h' | b'?' => {
                    usage_png2pnm();
                    cutil::exit(0);
                }
                _ => {
                    eprint("PNG2PNM\n");
                    eprint_bytes(&[b"Error:  unknown option ", a, b"\n"]);
                    usage_png2pnm();
                    cutil::exit(1);
                }
            }
        } else if fp_rd.is_none() {
            match File::open(path_of(a)) {
                Ok(f) => fp_rd = Some(PngIn::File(f)),
                Err(_) => {
                    eprint("PNG2PNM\n");
                    eprint_bytes(&[b"Error:  file ", a, b" does not exist\n"]);
                    cutil::exit(1);
                }
            }
        } else if fp_wr.is_none() {
            fname_wr = Some(a.clone());
            match fopen_w(a) {
                Some(f) => fp_wr = Some(f),
                None => {
                    eprint("PNG2PNM\n");
                    eprint_bytes(&[b"Error:  cannot create file ", a, b"\n"]);
                    cutil::exit(1);
                }
            }
        } else {
            eprint("PNG2PNM\n");
            eprint("Error:  too many parameters\n");
            usage_png2pnm();
            cutil::exit(1);
        }
        argi += 1;
    }

    let reader: Box<dyn std::io::Read> = match fp_rd {
        None => Box::new(std::io::stdin()),
        Some(PngIn::File(f)) => Box::new(BufReader::new(f)),
    };
    let mut pnm = fp_wr.unwrap_or(COut::Stdout);
    let ret = png2pnm(reader, &mut pnm, &mut fp_al, raw, alpha);

    // fclose(fp_rd); fclose(fp_wr); fclose(fp_al)
    let wr_is_stdout = matches!(pnm, COut::Stdout);
    drop(pnm);
    if wr_is_stdout {
        stdout_close();
    }
    drop(fp_al);

    if !ret {
        eprint("PNG2PNM\n");
        eprint("Error:  unsuccessful conversion of PNG-image\n");
        if let Some(n) = fname_wr {
            let _ = std::fs::remove_file(path_of(&n)); // no broken output file shall remain behind
        }
        // (the C only sets fname_al when it could not create the alpha file, and exits right there)
        cutil::exit(1);
    }
    0
}

// C: png2pnm.c:png2pnm
fn png2pnm(
    png_file: Box<dyn std::io::Read>,
    pnm: &mut COut,
    alpha_file: &mut Option<COut>,
    raw: bool,
    alpha: bool,
) -> bool {
    let mut png = match Png::create_read_struct(get_libpng_ver_str(), 0, None, None) {
        Some(p) => p,
        None => return false,
    };
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => return false,
    };
    png.init_io_read(png_file);
    // setjmp(): any libpng error ends up here as FALSE
    do_png2pnm(&mut png, &mut info, pnm, alpha_file, raw, alpha).unwrap_or(false)
}

fn get_libpng_ver_str() -> &'static str {
    rs_libpng::png::get_libpng_ver()
}

// C: png2pnm.c:do_png2pnm
fn do_png2pnm(
    png: &mut Png,
    info: &mut Info,
    pnm: &mut COut,
    alpha_file: &mut Option<COut>,
    raw: bool,
    alpha: bool,
) -> Result<bool> {
    // set up the image transformations that are necessary for the PNM format
    png.set_expand()?;
    png.set_expand_gray_1_2_4_to_8()?;
    png.read_png(info, 0)?;

    let ihdr = png.get_IHDR(info)?;
    let (width, height, bit_depth, color_type) =
        (ihdr.width, ihdr.height, ihdr.bit_depth, ihdr.color_type);

    let channels: i32 = match color_type as u32 {
        x if x == PNG_COLOR_TYPE_GRAY as u32 => 1,
        x if x == PNG_COLOR_TYPE_GRAY_ALPHA as u32 => 2,
        x if x == PNG_COLOR_TYPE_RGB as u32 => 3,
        x if x == PNG_COLOR_TYPE_RGB_ALPHA as u32 => 4,
        _ => 0, // should never happen
    };
    let alpha_present = (channels - 1) % 2; // C int remainder: -1 % 2 == -1 for channels == 0

    if alpha && alpha_present == 0 {
        eprint("PNG2PNM\n");
        eprint("Warning:  no alpha channel in PNG file\n");
        return Ok(false);
    }

    let rows: &[Vec<u8>] = png.get_rows(info).unwrap_or(&[]);

    let maxval = (1i64 << bit_depth) - 1;
    let is_gray =
        color_type == PNG_COLOR_TYPE_GRAY as i32 || color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32;
    let is_rgb =
        color_type == PNG_COLOR_TYPE_RGB as i32 || color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32;
    if is_gray {
        pnm.puts(&format!("{}\n", if raw { "P5" } else { "P2" }));
        pnm.puts(&format!("{} {}\n", width as i32, height as i32));
        pnm.puts(&format!("{}\n", maxval));
    } else if is_rgb {
        pnm.puts(&format!("{}\n", if raw { "P6" } else { "P3" }));
        pnm.puts(&format!("{} {}\n", width as i32, height as i32));
        pnm.puts(&format!("{}\n", maxval));
    }

    if alpha
        && (color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32
            || color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32)
    {
        if let Some(af) = alpha_file.as_mut() {
            af.puts(&format!("{}\n", if raw { "P5" } else { "P2" }));
            af.puts(&format!("{} {}\n", width as i32, height as i32));
            af.puts(&format!("{}\n", maxval));
        }
    }

    // write data to PNM file
    let ncol = channels - alpha_present;
    for row in 0..height as usize {
        let rowdata: &[u8] = rows.get(row).map(|r| r.as_slice()).unwrap_or(&[]);
        let mut p = 0usize;
        let next = |p: &mut usize| -> u8 {
            let b = rowdata.get(*p).copied().unwrap_or(0);
            *p += 1;
            b
        };
        for col in 0..width {
            for _ in 0..ncol.max(0) {
                if raw {
                    pnm.putc(next(&mut p));
                    if bit_depth == 16 {
                        pnm.putc(next(&mut p));
                    }
                } else if bit_depth == 16 {
                    let mut dep_16 = (next(&mut p) as i64) << 8;
                    dep_16 += next(&mut p) as i64;
                    pnm.puts(&format!("{} ", dep_16));
                } else {
                    pnm.puts(&format!("{} ", next(&mut p)));
                }
            }
            if alpha_present != 0 {
                if !alpha {
                    // skip the alpha-channel
                    p += 1;
                    if bit_depth == 16 {
                        p += 1;
                    }
                } else if let Some(af) = alpha_file.as_mut() {
                    // output the alpha-channel as pgm file
                    if raw {
                        af.putc(next(&mut p));
                        if bit_depth == 16 {
                            af.putc(next(&mut p));
                        }
                    } else if bit_depth == 16 {
                        let mut dep_16 = (next(&mut p) as i64) << 8;
                        dep_16 += next(&mut p) as i64;
                        af.puts(&format!("{} ", dep_16));
                    } else {
                        af.puts(&format!("{} ", next(&mut p)));
                    }
                }
            }
            if !raw && col % 4 == 3 {
                pnm.puts("\n");
            }
        }
        if !raw && width % 4 != 0 {
            pnm.puts("\n");
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------------------------------------------------------
// pnm2png
// ---------------------------------------------------------------------------------------------------------------

// C: pnm2png.c:usage
fn usage_pnm2png() {
    eprint("PNM2PNG\n");
    eprint("   by Willem van Schaik, 1999\n");
    eprint("Usage:  pnm2png [options] <file>.<pnm> [<file>.png]\n");
    eprint("   or:  ... | pnm2png [options]\n");
    eprint("Options:\n");
    eprint("   -i[nterlace]   write png-file with interlacing on\n");
    eprint("   -a[lpha] <file>.pgm read PNG alpha channel as pgm-file\n");
    eprint("   -h | -?  print this help-information\n");
}

/// `main` of pnm2png. Returns the exit status.
// C: pnm2png.c:main
pub fn pnm2png_main(argv: &[Vec<u8>]) -> i32 {
    let mut fp_rd: Option<CIn> = None; // None == stdin
    let mut fp_al: Option<CIn> = None;
    let mut fp_wr: Option<COut> = None; // None == stdout
    let mut fname_wr: Option<Vec<u8>> = None;
    let mut interlace = false;
    let mut alpha = false;
    let argc = argv.len();
    let mut argi = 1;
    while argi < argc {
        let a = &argv[argi];
        if a.first() == Some(&b'-') {
            match a.get(1).copied().unwrap_or(0) {
                b'i' => interlace = true,
                b'a' => {
                    alpha = true;
                    argi += 1;
                    // C: fopen(NULL) crashes when `-a` is the last argument; report "does not exist" instead.
                    let name = argv.get(argi).cloned().unwrap_or_default();
                    match File::open(path_of(&name)) {
                        Ok(f) => fp_al = Some(CIn::from_file(f)),
                        Err(_) => {
                            eprint("PNM2PNG\n");
                            eprint_bytes(&[
                                b"Error:  alpha-channel file ",
                                &name,
                                b" does not exist\n",
                            ]);
                            cutil::exit(1);
                        }
                    }
                }
                b'h' | b'?' => {
                    usage_pnm2png();
                    cutil::exit(0);
                }
                _ => {
                    eprint("PNM2PNG\n");
                    eprint_bytes(&[b"Error:  unknown option ", a, b"\n"]);
                    usage_pnm2png();
                    cutil::exit(1);
                }
            }
        } else if fp_rd.is_none() {
            match File::open(path_of(a)) {
                Ok(f) => fp_rd = Some(CIn::from_file(f)),
                Err(_) => {
                    eprint("PNM2PNG\n");
                    eprint_bytes(&[b"Error:  file ", a, b" does not exist\n"]);
                    cutil::exit(1);
                }
            }
        } else if fp_wr.is_none() {
            fname_wr = Some(a.clone());
            match fopen_w(a) {
                Some(f) => fp_wr = Some(f),
                None => {
                    eprint("PNM2PNG\n");
                    eprint_bytes(&[b"Error:  cannot create PNG-file ", a, b"\n"]);
                    cutil::exit(1);
                }
            }
        } else {
            eprint("PNM2PNG\n");
            eprint("Error:  too many parameters\n");
            usage_pnm2png();
            cutil::exit(1);
        }
        argi += 1;
    }

    let mut pnm_in = fp_rd.unwrap_or_else(CIn::stdin);
    let out = fp_wr.unwrap_or(COut::Stdout);
    let wr_is_stdout = matches!(out, COut::Stdout);
    let ret = pnm2png(&mut pnm_in, out, &mut fp_al, interlace, alpha);
    // fclose(fp_rd); fclose(fp_wr) (the PNG writer owned the output and has been dropped); fclose(fp_al)
    if wr_is_stdout {
        stdout_close();
    }
    drop(pnm_in);
    drop(fp_al);

    if !ret {
        eprint("PNM2PNG\n");
        eprint("Error:  unsuccessful converting to PNG-image\n");
        if let Some(n) = fname_wr {
            let _ = std::fs::remove_file(path_of(&n)); // no broken output file shall remain behind
        }
        cutil::exit(1);
    }
    0
}

// C: pnm2png.c:pnm2png
fn pnm2png(
    pnm_file: &mut CIn,
    png_file: COut,
    alpha_file: &mut Option<CIn>,
    interlace: bool,
    alpha: bool,
) -> bool {
    let mut png = match Png::create_write_struct(get_libpng_ver_str(), 0, None, None) {
        Some(p) => p,
        None => return false,
    };
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => return false,
    };
    png.init_io_write(Box::new(COutWriter(png_file)));
    // setjmp(): any libpng error ends up here as FALSE
    let ret =
        do_pnm2png(&mut png, &mut info, pnm_file, alpha_file, interlace, alpha).unwrap_or(false);
    png.destroy_write_struct(Some(&mut info));
    ret
}

/// The `static` decoder state of `get_pnm_data` / `get_pnm_value` (shared by the PNM and the alpha file).
#[derive(Default)]
struct PnmState {
    bits_left: i32,
    old_value: i32,
    mask_data: i32,
    mask_value: u32,
}

// C: pnm2png.c:fscan_pnm_token (token_buf is `char[token_buf_size]`; the result is NUL-terminated inside it)
fn fscan_pnm_token(f: &mut CIn, token_buf: &mut [u8]) -> i32 {
    let token_buf_size = token_buf.len();
    let mut i: usize = 0;
    let mut ret: i32;

    // remove white-space and comment lines
    loop {
        ret = f.getc();
        if ret == b'#' as i32 {
            // the rest of this line is a comment
            loop {
                ret = f.getc();
                if !(ret != b'\n' as i32 && ret != b'\r' as i32 && ret != EOF) {
                    break;
                }
            }
        }
        if ret == EOF {
            break;
        }
        token_buf[i] = ret as u8;
        if !(ret == b'\n' as i32 || ret == b'\r' as i32 || ret == b' ' as i32) {
            break;
        }
    }

    // read string
    loop {
        ret = f.getc();
        if ret == EOF {
            break;
        }
        if ret == b'0' as i32 {
            // avoid storing more than one leading '0' in the token buffer
            if i == 0 && token_buf[i] == b'0' {
                continue; // (the do-while condition is true for '0')
            }
        }
        i += 1;
        if i == token_buf_size - 1 {
            break;
        }
        token_buf[i] = ret as u8;
        if !(ret != b'\n' as i32 && ret != b'\r' as i32 && ret != b' ' as i32) {
            break;
        }
    }

    token_buf[i] = 0;
    if i > 0 {
        1
    } else {
        0
    }
}

// C: pnm2png.c:fscan_pnm_magic
fn fscan_pnm_magic(f: &mut CIn, magic_buf: &mut [u8; 4]) -> i32 {
    let ret = f.getc();
    if ret == EOF {
        return 0;
    }
    f.ungetc(ret);
    if ret != b'P' as i32 {
        return 0;
    }
    let r = fscan_pnm_token(f, magic_buf);
    if r < 1 {
        return r;
    }
    if magic_buf[1] < b'1' || magic_buf[1] > b'9' {
        return 0;
    }
    if magic_buf[2] != 0 {
        return 0;
    }
    1
}

// C: pnm2png.c:fscan_pnm_uint_32
fn fscan_pnm_uint_32(f: &mut CIn, num: &mut u32) -> i32 {
    let mut token = [0u8; 16];
    let ret = fscan_pnm_token(f, &mut token);
    if ret < 1 {
        return ret;
    }
    // sscanf (token, "%lu%*c", &token_value): only the %lu conversion counts
    let s = &token[..cstr_len(&token)];
    match scan_ulong(s) {
        None => 0,
        Some((v, _)) => {
            *num = if v > 0xFFFF_FFFF {
                0xFFFF_FFFF
            } else {
                v as u32
            };
            1
        }
    }
}

// C: pnm2png.c:get_pnm_data
fn get_pnm_data(f: &mut CIn, st: &mut PnmState, depth: i32) -> u32 {
    if st.mask_data == 0 {
        for _ in 0..depth {
            st.mask_data = (st.mask_data >> 1) | 0x80;
        }
    }
    if st.bits_left <= 0 {
        st.old_value = f.getc();
        if st.old_value == EOF {
            return 0;
        }
        st.bits_left = 8;
    }
    let mut ret_value = (st.old_value & st.mask_data) as u32;
    let mut i = 1;
    while i < 8 / depth {
        // C: `ret_value = ret_value || (ret_value >> depth)` (logical or)
        ret_value = (ret_value != 0 || (ret_value >> depth) != 0) as u32;
        i += 1;
    }
    st.old_value = (st.old_value << depth) & 0xFF;
    st.bits_left -= depth;
    ret_value
}

// C: pnm2png.c:get_pnm_value
fn get_pnm_value(f: &mut CIn, st: &mut PnmState, depth: i32) -> u32 {
    if st.mask_value == 0 {
        for _ in 0..depth {
            st.mask_value = (st.mask_value << 1) | 0x01;
        }
    }
    let mut ret_value: u32 = 0;
    if fscan_pnm_uint_32(f, &mut ret_value) != 1 {
        return 0;
    }
    ret_value &= st.mask_value;
    if depth < 8 {
        for _ in 0..8 / depth {
            // C: `ret_value = (ret_value << depth) || ret_value` (logical or)
            ret_value = ((ret_value << depth) != 0 || ret_value != 0) as u32;
        }
    }
    ret_value
}

/// The bit depth for a PGM/PPM `maxval`, `None` where the C returns FALSE.
fn depth_of_maxval(maxval: u32) -> Option<i32> {
    if maxval == 0 {
        None
    } else if maxval == 1 {
        Some(1)
    } else if maxval <= 3 {
        Some(2)
    } else if maxval <= 15 {
        Some(4)
    } else if maxval <= 255 {
        Some(8)
    } else if maxval <= 65535 {
        Some(16)
    } else {
        None
    }
}

// C: pnm2png.c:do_pnm2png
fn do_pnm2png(
    png: &mut Png,
    info: &mut Info,
    pnm_file: &mut CIn,
    alpha_file: &mut Option<CIn>,
    interlace: bool,
    alpha: bool,
) -> Result<bool> {
    let mut magic_token = [0u8; 4];
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    let mut maxval: u32 = 0;
    let raw: bool;
    let bit_depth: i32;
    let mut color_type: i32;
    let mut packed_bitmap = false;
    let mut st = PnmState::default();

    // read header of PNM file
    if fscan_pnm_magic(pnm_file, &mut magic_token) != 1 {
        return Ok(false); // not a PNM file
    }
    let m1 = magic_token[1];
    if m1 == b'1' || m1 == b'4' {
        if fscan_pnm_uint_32(pnm_file, &mut width) != 1
            || fscan_pnm_uint_32(pnm_file, &mut height) != 1
        {
            return Ok(false); // bad PBM file header
        }
    } else if m1 == b'2' || m1 == b'5' || m1 == b'3' || m1 == b'6' {
        #[allow(clippy::collapsible_if)] // keeps the structure of the C
        if fscan_pnm_uint_32(pnm_file, &mut width) != 1
            || fscan_pnm_uint_32(pnm_file, &mut height) != 1
            || fscan_pnm_uint_32(pnm_file, &mut maxval) != 1
        {
            return Ok(false); // bad PGM/PPM file header
        }
    }

    if m1 == b'1' || m1 == b'4' {
        raw = m1 == b'4';
        bit_depth = 1;
        color_type = PNG_COLOR_TYPE_GRAY as i32;
        packed_bitmap = true;
    } else if m1 == b'2' || m1 == b'5' {
        raw = m1 == b'5';
        color_type = PNG_COLOR_TYPE_GRAY as i32;
        match depth_of_maxval(maxval) {
            Some(d) => bit_depth = d,
            None => return Ok(false),
        }
    } else if m1 == b'3' || m1 == b'6' {
        raw = m1 == b'6';
        color_type = PNG_COLOR_TYPE_RGB as i32;
        match depth_of_maxval(maxval) {
            Some(d) => bit_depth = d,
            None => return Ok(false),
        }
    } else if m1 == b'7' {
        eprint("PNM2PNG can't read PAM (P7) files\n");
        return Ok(false);
    } else {
        return Ok(false);
    }

    // read header of PGM file with alpha channel
    let mut alpha_depth: i32 = 0;
    let mut alpha_raw = false;
    if alpha {
        let af = match alpha_file.as_mut() {
            Some(f) => f,
            None => return Ok(false),
        };
        if fscan_pnm_magic(af, &mut magic_token) != 1
            || (magic_token[1] != b'2' && magic_token[1] != b'5')
        {
            return Ok(false); // not a PGM file
        }
        let mut alpha_width = 0u32;
        let mut alpha_height = 0u32;
        if fscan_pnm_uint_32(af, &mut alpha_width) != 1
            || fscan_pnm_uint_32(af, &mut alpha_height) != 1
            || fscan_pnm_uint_32(af, &mut maxval) != 1
        {
            return Ok(false); // bad PGM file header
        }
        if alpha_width != width || alpha_height != height {
            return Ok(false); // mismatched PGM dimensions
        }
        alpha_raw = magic_token[1] == b'5';
        color_type |= PNG_COLOR_MASK_ALPHA as i32;
        match depth_of_maxval(maxval) {
            Some(d) => alpha_depth = d,
            None => return Ok(false),
        }
        if alpha_depth != bit_depth {
            return Ok(false);
        }
    }

    let channels: i32 = if color_type == PNG_COLOR_TYPE_GRAY as i32 {
        1
    } else if color_type == PNG_COLOR_TYPE_GRAY_ALPHA as i32 {
        2
    } else if color_type == PNG_COLOR_TYPE_RGB as i32 {
        3
    } else if color_type == PNG_COLOR_TYPE_RGB_ALPHA as i32 {
        4
    } else {
        return Ok(false); // NOTREACHED
    };
    let alpha_present = (channels - 1) % 2;

    // png_uint_32 arithmetic (wraps like C)
    let row_bytes: u32 = if packed_bitmap {
        (width
            .wrapping_mul(channels as u32)
            .wrapping_mul(bit_depth as u32)
            .wrapping_add(7))
            / 8
    } else {
        width
            .wrapping_mul(channels as u32)
            .wrapping_mul(if bit_depth <= 8 { 1 } else { 2 })
    };
    if row_bytes == 0 || (height as u64) > u64::MAX / (row_bytes as u64) {
        return Ok(false); // too big
    }

    // DEVIATION: the C would try to allocate height rows of row_bytes bytes and be killed or fail inside malloc for
    // absurd sizes; the port reports "Out of memory" like libpng's allocator wrapper once the total exceeds 4 GiB.
    if (height as u64) * (row_bytes as u64) > (4u64 << 30) {
        return Err(png.error("Out of memory"));
    }
    let mut rows: Vec<Vec<u8>> = Vec::new();
    if rows.try_reserve_exact(height as usize).is_err() {
        return Err(png.error("Out of memory"));
    }
    for _ in 0..height {
        rows.push(png.malloc(row_bytes as usize)?);
    }

    // read the data from PNM file
    for rowbuf in rows.iter_mut().take(height as usize) {
        let mut pix: usize = 0;
        let put = |rowbuf: &mut Vec<u8>, pix: &mut usize, v: u8| {
            if *pix < rowbuf.len() {
                rowbuf[*pix] = v;
            }
            *pix += 1;
        };
        if packed_bitmap {
            for _ in 0..row_bytes {
                // png supports this format natively so no conversion is needed
                let v = get_pnm_data(pnm_file, &mut st, 8) as u8;
                put(rowbuf, &mut pix, v);
            }
        } else {
            for _ in 0..width {
                for _ in 0..(channels - alpha_present) {
                    if raw {
                        let v = get_pnm_data(pnm_file, &mut st, bit_depth) as u8;
                        put(rowbuf, &mut pix, v);
                        if bit_depth == 16 {
                            let v = get_pnm_data(pnm_file, &mut st, bit_depth) as u8;
                            put(rowbuf, &mut pix, v);
                        }
                    } else if bit_depth <= 8 {
                        let v = get_pnm_value(pnm_file, &mut st, bit_depth) as u8;
                        put(rowbuf, &mut pix, v);
                    } else {
                        let val16 = get_pnm_value(pnm_file, &mut st, bit_depth);
                        put(rowbuf, &mut pix, ((val16 >> 8) & 0xFF) as u8);
                        put(rowbuf, &mut pix, (val16 & 0xFF) as u8);
                    }
                }

                if alpha {
                    // read alpha-channel from pgm file
                    if let Some(af) = alpha_file.as_mut() {
                        if alpha_raw {
                            let v = get_pnm_data(af, &mut st, alpha_depth) as u8;
                            put(rowbuf, &mut pix, v);
                            if alpha_depth == 16 {
                                let v = get_pnm_data(af, &mut st, alpha_depth) as u8;
                                put(rowbuf, &mut pix, v);
                            }
                        } else if alpha_depth <= 8 {
                            let v = get_pnm_value(af, &mut st, bit_depth) as u8;
                            put(rowbuf, &mut pix, v);
                        } else {
                            let val16 = get_pnm_value(af, &mut st, bit_depth);
                            put(rowbuf, &mut pix, ((val16 >> 8) & 0xFF) as u8);
                            put(rowbuf, &mut pix, (val16 & 0xFF) as u8);
                        }
                    }
                }
            }
        }
    }

    png.set_rows(info, Some(rows));
    png.data_freer(info, PNG_DESTROY_WILL_FREE_DATA as i32, PNG_FREE_ALL)?;

    // we're going to write more or less the same PNG as the input file
    png.set_IHDR(
        info,
        width,
        height,
        bit_depth,
        color_type,
        if !interlace {
            PNG_INTERLACE_NONE
        } else {
            PNG_INTERLACE_ADAM7
        },
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;

    if packed_bitmap {
        png.set_packing();
        png.set_invert_mono();
    }

    // write the file header information
    png.write_info(info)?;

    // write out the entire image data in one call
    {
        let rows: &[Vec<u8>] = info.row_pointers.as_deref().unwrap_or(&[]);
        let refs: Vec<&[u8]> = rows.iter().map(|r| r.as_slice()).collect();
        // `png` and `info` are distinct objects, so the rows can stay borrowed from `info`
        png.write_image(&refs)?;
    }

    // write the additional chunks to the PNG file (not really needed)
    png.write_end(Some(info))?;

    Ok(true)
}

/// Entry for the binaries: collects argv and exits with the status.
pub fn run_png2pnm() -> ! {
    let code = png2pnm_main(&args_bytes());
    cutil::exit(code)
}

/// Entry for the binaries: collects argv and exits with the status.
pub fn run_pnm2png() -> ! {
    let code = pnm2png_main(&args_bytes());
    cutil::exit(code)
}
