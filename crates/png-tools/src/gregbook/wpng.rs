//! Port of `contrib/gregbook/wpng.c`: "Simple PGM/PPM/PAM to PNG Converter" (binary P5/P6/P8 input, maxval 255).
//!
//! NOTE: the shipped C file does not compile (the interlaced-path overflow guard has unbalanced parentheses and an
//! undeclared `wpng_info_height`); the port implements the evident intent
//! `height > SIZE_MAX/rowbytes || height > ULONG_MAX/rowbytes`.
// C: contrib/gregbook/wpng.c

use super::usage_const::USAGE;
use super::writepng::*;
use super::{close_stderr, eprint, eprint_bytes, writepng::writepng_version_info};
use crate::cfile::*;
use crate::cutil::{self, args_bytes, path_of, stdout_close};
use std::fs::File;
use std::io::IsTerminal;
use std::os::fd::AsFd;

const PROGNAME: &str = "wpng";
const VERSION: &str = "2.00 of 2 June 2007";
const APPNAME: &str = "Simple PGM/PPM/PAM to PNG Converter";

/// `strncmp(arg, prefix, n) == 0`
fn strn_eq(arg: &[u8], prefix: &str, n: usize) -> bool {
    let p = prefix.as_bytes();
    for i in 0..n {
        let a = arg.get(i).copied().unwrap_or(0);
        let b = p.get(i).copied().unwrap_or(0);
        if a != b {
            return false;
        }
        if a == 0 {
            return true;
        }
    }
    true
}

fn lossy(b: &[u8]) -> String {
    // C prints the raw bytes; keep them intact through a lossless Latin-1 style round trip is not needed for
    // stderr (bytes are written as-is by `stderr_write`), so build the message from bytes at the call sites.
    String::from_utf8_lossy(b).into_owned()
}

fn eprint_b(parts: &[&[u8]]) {
    let mut v = Vec::new();
    for p in parts {
        v.extend_from_slice(p);
    }
    eprint_bytes(&v);
}

// C: wpng.c:wpng_isvalid_latin1
fn wpng_isvalid_latin1(p: &[u8], len: usize) -> i32 {
    let mut result: i32 = -1;
    for i in 0..len {
        let c = p[i];
        if c == 10 || (c > 31 && c < 127) || c > 160 {
            continue; // character is completely OK
        }
        if result < 0 || (p[result as usize] != 27 && c == 27) {
            result = i as i32; // mark location of first questionable one or of first escape character (bad)
        }
    }
    result
}

/// The warning printed for a questionable character; `p[result]` is a `char` (signed) in the C.
fn latin1_warning(p: &[u8], result: i32) {
    let c = p[result as usize];
    eprint(&format!(
        "    {PROGNAME} warning:  character code {} is {}discouraged by the PNG\n    specification [first occurrence was at character position #{}]\n",
        if cfg!(any(target_arch = "x86", target_arch = "x86_64")) { (c as i8 as i32) as u32 } else { c as u32 }, // plain `char` signedness of the target
        if c == 27 { "strongly " } else { "" },
        result + 1
    ));
}

/// Reads one text field (single line) like the C `do { ... } while (!valid)` blocks.
fn prompt_field(
    keybd: &mut CIn,
    textbuf: &mut [u8],
    off: usize,
    prompt: &str,
    flag: i32,
    have_text: &mut i32,
) -> Option<usize> {
    let mut set = None;
    loop {
        let mut valid = true;
        eprint(prompt);
        if keybd.gets(&mut textbuf[off..], 74) {
            let mut len = cstr_len(&textbuf[off..]);
            if len > 1 {
                if textbuf[off + len - 1] == b'\n' {
                    len -= 1;
                    textbuf[off + len] = 0;
                }
                set = Some(off);
                *have_text |= flag;
                let result = wpng_isvalid_latin1(&textbuf[off..], len);
                if result >= 0 {
                    latin1_warning(&textbuf[off..], result);
                    if textbuf[off + result as usize] == 27 {
                        // escape character
                        *have_text &= !flag;
                        valid = false;
                    }
                }
            }
        }
        if valid {
            break;
        }
    }
    set
}

/// `main` of wpng. Returns the exit status.
// C: wpng.c:main
pub fn wpng_main(argv: &[Vec<u8>]) -> i32 {
    let mut info = MainProgInfo::new();
    let mut infile: Option<CIn> = None;
    let mut inname: Option<Vec<u8>> = None;
    let mut outname: Vec<u8>;
    let mut pnmline = [0u8; 256];
    let mut error = 0;
    let mut text = false;
    let mut len: usize = 0;
    let mut maxval: i32 = 0;
    let crt_exponent = 2.2f64;
    let lut_exponent = 1.0f64; // assume no LUT: most PCs
    let default_display_exponent = lut_exponent * crt_exponent;
    let mut default_gamma = 0.0f64;

    info.filter = false;
    info.interlaced = false;
    info.have_bg = false;
    info.have_time = false;
    info.have_text = 0;
    info.gamma = 0.0;

    if let Some(p) = std::env::var_os("SCREEN_GAMMA") {
        use std::os::unix::ffi::OsStrExt;
        let exponent = atof(p.as_bytes());
        if exponent > 0.0 {
            default_gamma = 1.0 / exponent;
        }
    }
    if default_gamma == 0.0 {
        default_gamma = 1.0 / default_display_exponent;
    }

    // Now parse the command line for options and the PNM filename.
    let mut ai = 1;
    while ai < argv.len() && error == 0 {
        let a = &argv[ai];
        if strn_eq(a, "-i", 2) {
            info.interlaced = true;
        } else if strn_eq(a, "-time", 3) {
            info.modtime = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            info.have_time = true;
        } else if strn_eq(a, "-text", 3) {
            text = true;
        } else if strn_eq(a, "-gamma", 2) {
            ai += 1;
            if ai >= argv.len() {
                error += 1;
            } else {
                info.gamma = atof(&argv[ai]);
                if info.gamma <= 0.0 {
                    error += 1;
                } else if info.gamma > 1.01 {
                    eprint(&format!(
                        "{PROGNAME} warning:  file gammas are usually less than 1.0\n"
                    ));
                }
            }
        } else if strn_eq(a, "-bgcolor", 4) {
            ai += 1;
            if ai >= argv.len() {
                error += 1;
            } else {
                let bgstr = &argv[ai];
                if bgstr.len() != 7 || bgstr[0] != b'#' {
                    error += 1;
                } else {
                    // sscanf (bgstr+1, "%2x%2x%2x", &r, &g, &b): the C leaves r/g/b undefined on a failed scan
                    let s = &bgstr[1..];
                    let mut v = [0u32; 3];
                    let mut i = 0;
                    for slot in v.iter_mut() {
                        i = skip_space(s, i);
                        let mut n = 0;
                        let mut x = 0u32;
                        while n < 2 && i < s.len() && (s[i] as char).is_ascii_hexdigit() {
                            x = x * 16 + (s[i] as char).to_digit(16).unwrap();
                            i += 1;
                            n += 1;
                        }
                        if n == 0 {
                            break;
                        }
                        *slot = x;
                    }
                    info.bg_red = v[0] as u8;
                    info.bg_green = v[1] as u8;
                    info.bg_blue = v[2] as u8;
                    info.have_bg = true;
                }
            }
        } else if a.first() != Some(&b'-') {
            inname = Some(a.clone());
            if ai + 1 < argv.len() {
                // shouldn't be any more args after filename
                error += 1;
            }
        } else {
            error += 1; // not expecting any other options
        }
        ai += 1;
    }

    // open the input and output files, or register an error and abort
    let mut outfile_open = false;
    match &inname {
        None => {
            if std::io::stdin().is_terminal() {
                eprint(&format!(
                    "{PROGNAME}:  must give input filename or provide image data via stdin\n"
                ));
                error += 1;
            } else {
                infile = Some(CIn::stdin());
                info.outfile = Some(COut::Stdout);
                outfile_open = true;
                info.filter = true;
            }
        }
        Some(n) => {
            len = n.len();
            if len > 250 {
                eprint(&format!(
                    "{PROGNAME}:  input filename is too long [{len} chars]\n"
                ));
                error += 1;
            } else {
                match File::open(path_of(n)) {
                    Ok(f) => infile = Some(CIn::from_file(f)),
                    Err(_) => {
                        eprint_b(&[
                            PROGNAME.as_bytes(),
                            b":  can't open input file [",
                            n,
                            b"]\n",
                        ]);
                        error += 1;
                    }
                }
            }
        }
    }
    let inname_for_msg: Vec<u8> = inname.clone().unwrap_or_else(|| b"(null)".to_vec());

    if error == 0 {
        let inf = infile.as_mut().unwrap();
        inf.gets(&mut pnmline, 256);
        let pnmchar = pnmline[1];
        if pnmline[0] != b'P' || (pnmchar != b'5' && pnmchar != b'6' && pnmchar != b'8') {
            eprint_b(&[
                PROGNAME.as_bytes(),
                b":  input file [",
                &inname_for_msg,
                b"] is not a binary PGM, PPM or PAM file\n",
            ]);
            error += 1;
        } else {
            info.pnmtype = (pnmchar - b'0') as i32;
            if info.pnmtype != 8 {
                info.have_bg = false; // no need for bg if opaque
            }
            loop {
                // DEVIATION: the C loops forever when EOF arrives while the buffer still starts with '#'
                if !inf.gets(&mut pnmline, 256) || pnmline[0] != b'#' {
                    break;
                }
            }
            {
                // sscanf (pnmline, "%ld %ld", &width, &height)
                let line = &pnmline[..cstr_len(&pnmline)];
                if let Some((w, used)) = scan_long(line) {
                    info.width = w;
                    if let Some((h, _)) = scan_long(&line[skip_space(line, used)..]) {
                        info.height = h;
                    }
                }
            }
            loop {
                if !inf.gets(&mut pnmline, 256) || pnmline[0] != b'#' {
                    break;
                }
            }
            {
                let line = &pnmline[..cstr_len(&pnmline)];
                if let Some((m, _)) = scan_int(line) {
                    maxval = m;
                }
            }
            if info.width <= 0 || info.height <= 0 || maxval != 255 {
                eprint(&format!(
                    "{PROGNAME}:  only positive width/height, maxval == 255 allowed \n"
                ));
                error += 1;
            }
            info.sample_depth = 8; // <==> maxval 255

            if !info.filter {
                // make outname from inname
                let n = inname.as_ref().unwrap();
                match n.iter().rposition(|&c| c == b'.') {
                    Some(p) if p == len.wrapping_sub(4) => {
                        outname = n[..len - 4].to_vec();
                        outname.extend_from_slice(b".png");
                    }
                    _ => {
                        outname = n.clone();
                        outname.extend_from_slice(b".png");
                    }
                }
                // check if outname already exists; if not, open
                if File::open(path_of(&outname)).is_ok() {
                    eprint_b(&[
                        PROGNAME.as_bytes(),
                        b":  output file exists [",
                        &outname,
                        b"]\n",
                    ]);
                    error += 1;
                } else {
                    match File::create(path_of(&outname)) {
                        Ok(f) => {
                            info.outfile = Some(COut::File(CFile::new(f)));
                            outfile_open = true;
                        }
                        Err(_) => {
                            eprint_b(&[
                                PROGNAME.as_bytes(),
                                b":  can't open output file [",
                                &outname,
                                b"]\n",
                            ]);
                            error += 1;
                        }
                    }
                }
            }
        }
        if error != 0 {
            infile = None;
            if info.filter {
                info.outfile = None;
                outfile_open = false;
            }
        }
    }
    let _ = outfile_open;

    // if we had any errors, print usage and die horrible death...arrr!
    if error != 0 {
        eprint(&format!("\n{PROGNAME} {VERSION}:  {APPNAME}\n"));
        writepng_version_info();
        let u = USAGE
            .replace("{prog}", PROGNAME)
            .replace("{gamma}", &format!("{default_gamma:.5}"));
        eprint(&u);
        drop(info);
        cutil::exit(1);
    }

    let mut infile = infile.unwrap();

    // prepare the text buffers for libpng's use
    let mut textbuf: Vec<u8>;
    if text {
        // keybd = fdopen (fileno (stderr), "r")
        let keybd = std::io::stderr()
            .as_fd()
            .try_clone_to_owned()
            .ok()
            .map(File::from);
        if let Some(kf) = keybd {
            let mut keybd = CIn::from_file(kf);
            textbuf = vec![0u8; (5 + 9) * 75];
            eprint("Enter text info (no more than 72 characters per line);\n");
            eprint("to skip a field, hit the <Enter> key.\n");
            // note:  just <Enter> leaves len == 1
            let mut have_text = info.have_text;
            let o_title = prompt_field(
                &mut keybd,
                &mut textbuf,
                TEXT_TITLE_OFFSET,
                "  Title: ",
                TEXT_TITLE,
                &mut have_text,
            );
            let o_author = prompt_field(
                &mut keybd,
                &mut textbuf,
                TEXT_AUTHOR_OFFSET,
                "  Author: ",
                TEXT_AUTHOR,
                &mut have_text,
            );
            // description: up to 9 lines
            let mut desc_set = false;
            loop {
                let mut valid = true;
                let base = TEXT_DESC_OFFSET;
                let mut p = base;
                eprint("  Description (up to 9 lines):\n");
                for i in 1..10 {
                    eprint(&format!("    [{i}] "));
                    if keybd.gets(&mut textbuf[p..], 74) && cstr_len(&textbuf[p..]) > 1 {
                        p += cstr_len(&textbuf[p..]); // now points at NULL; char before is newline
                    } else {
                        break;
                    }
                }
                let mut dlen = p - base;
                if dlen > 1 {
                    if textbuf[p - 1] == b'\n' {
                        textbuf[p - 1] = 0;
                        dlen -= 1;
                    }
                    desc_set = true;
                    have_text |= TEXT_DESC;
                    let result = wpng_isvalid_latin1(&textbuf[base..], dlen);
                    if result >= 0 {
                        latin1_warning(&textbuf[base..], result);
                        if textbuf[base + result as usize] == 27 {
                            have_text &= !TEXT_DESC;
                            valid = false;
                        }
                    }
                }
                if valid {
                    break;
                }
            }
            let o_copyright = prompt_field(
                &mut keybd,
                &mut textbuf,
                TEXT_COPY_OFFSET,
                "  Copyright: ",
                TEXT_COPY,
                &mut have_text,
            );
            let o_email = prompt_field(
                &mut keybd,
                &mut textbuf,
                TEXT_EMAIL_OFFSET,
                "  E-mail: ",
                TEXT_EMAIL,
                &mut have_text,
            );
            let o_url = prompt_field(
                &mut keybd,
                &mut textbuf,
                TEXT_URL_OFFSET,
                "  URL: ",
                TEXT_URL,
                &mut have_text,
            );
            // The text pointers refer into the shared `textbuf`: an over-long line spills (via fgets' 74 bytes into
            // 72-byte slots) into the next slot, so the strings are only read out now, like the C's strlen at
            // png_set_text() time.
            let field =
                |o: Option<usize>| o.map(|o| textbuf[o..o + cstr_len(&textbuf[o..])].to_vec());
            if let Some(v) = field(o_title) {
                info.title = v;
            }
            if let Some(v) = field(o_author) {
                info.author = v;
            }
            if desc_set {
                info.desc = textbuf
                    [TEXT_DESC_OFFSET..TEXT_DESC_OFFSET + cstr_len(&textbuf[TEXT_DESC_OFFSET..])]
                    .to_vec();
            }
            if let Some(v) = field(o_copyright) {
                info.copyright = v;
            }
            if let Some(v) = field(o_email) {
                info.email = v;
            }
            if let Some(v) = field(o_url) {
                info.url = v;
            }
            info.have_text = have_text;
            // fclose (keybd) closes descriptor 2
            close_stderr();
        } else {
            eprint(&format!(
                "{PROGNAME}:  unable to allocate memory for text\n"
            ));
            info.have_text = 0;
        }
    }

    // allocate libpng stuff, initialize transformations, write pre-IDAT data
    let rc = info.init();
    if rc != 0 {
        match rc {
            2 => eprint(&format!(
                "{PROGNAME}:  libpng initialization problem (longjmp)\n"
            )),
            4 => eprint(&format!("{PROGNAME}:  insufficient memory\n")),
            11 => eprint(&format!(
                "{PROGNAME}:  internal logic error (unexpected PNM type)\n"
            )),
            _ => eprint(&format!("{PROGNAME}:  unknown writepng_init() error\n")),
        }
        drop(infile);
        cutil::exit(rc);
    }

    // calculate rowbytes on basis of image type
    let width = info.width as u64;
    let rowbytes: u64 = match info.pnmtype {
        5 => width,
        6 => width * 3,
        _ => width * 4,
    };
    info.rowbytes = rowbytes as usize;

    eprint("Encoding image data...\n");

    let finish = |info: &mut MainProgInfo, code: i32| -> ! {
        info.cleanup();
        stdout_close_if(info);
        cutil::exit(code)
    };

    if info.interlaced {
        // Guard against integer overflow
        let height = info.height as u64;
        if height > u64::MAX / rowbytes {
            eprint(&format!("{PROGNAME}:  image_data buffer too large\n"));
            finish(&mut info, 5);
        }
        let image_bytes = rowbytes * height;
        let mut data: Vec<u8> = Vec::new();
        if image_bytes > usize::MAX as u64 || data.try_reserve_exact(image_bytes as usize).is_err()
        {
            eprint(&format!(
                "{PROGNAME}:  insufficient memory for image data\n"
            ));
            finish(&mut info, 5);
        }
        data.resize(image_bytes as usize, 0);
        let bytes = infile.read(&mut data) as u64;
        if bytes != image_bytes {
            eprint(&format!(
                "{PROGNAME}:  expected {image_bytes} bytes, got {bytes} bytes\n"
            ));
            eprint("  (continuing anyway)\n");
        }
        info.image_data = data;
        if info.encode_image() != 0 {
            eprint(&format!(
                "{PROGNAME}:  libpng problem (longjmp) while writing image data\n"
            ));
            finish(&mut info, 2);
        }
    } else {
        // not interlaced: write progressively (row by row)
        let mut row: Vec<u8> = Vec::new();
        if row.try_reserve_exact(rowbytes as usize).is_err() {
            eprint(&format!("{PROGNAME}:  insufficient memory for row data\n"));
            finish(&mut info, 5);
        }
        row.resize(rowbytes as usize, 0);
        info.image_data = row;
        error = 0;
        let mut j = info.height;
        while j > 0 {
            let bytes = infile.read(&mut info.image_data) as u64;
            if bytes != rowbytes {
                eprint(&format!(
                    "{PROGNAME}:  expected {rowbytes} bytes, got {bytes} bytes (row {})\n",
                    info.height - j
                ));
                error += 1;
                break;
            }
            if info.encode_row() != 0 {
                eprint(&format!(
                    "{PROGNAME}:  libpng problem (longjmp) while writing row {}\n",
                    info.height - j
                ));
                error += 1;
                break;
            }
            j -= 1;
        }
        if error != 0 {
            finish(&mut info, 2);
        }
        if info.encode_finish() != 0 {
            eprint(&format!("{PROGNAME}:  error on final libpng call\n"));
            finish(&mut info, 2);
        }
    }

    // OK, we're done (successfully):  clean up all resources and quit
    eprint("Done.\n");
    info.cleanup();
    stdout_close_if(&info);
    let _ = lossy;
    0
}

/// `fclose (wpng_info.outfile)` for the stdout filter case: nothing buffered in `info` any more; close the stream.
fn stdout_close_if(info: &MainProgInfo) {
    if info.filter {
        stdout_close();
    }
}

/// Entry for the binary.
pub fn run_wpng() -> ! {
    let code = wpng_main(&args_bytes());
    cutil::exit(code)
}
