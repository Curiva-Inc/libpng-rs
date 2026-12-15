//! Rust port of `contrib/libtests/timepng.c`: time the decode of a set of PNG files.  The files are first read (by
//! row, copying the bytes read) into an "assembly" (a temporary file or the file named by `--assemble`), then that
//! file is decoded `count` times under the process CPU clock and the elapsed seconds are printed.
//!
//! The timing output varies from run to run by nature; its structure (`<seconds>.<9 digits>\n`) is identical.  The
//! process CPU clock (`CLOCK_PROCESS_CPUTIME_ID`) is read from `/proc/self/schedstat` (nanoseconds), falling back
//! to the tick counters of `/proc/self/stat`, because safe Rust has no `clock_gettime`.
// C: contrib/libtests/timepng.c
#![forbid(unsafe_code)]

use png_progs::common::{self, err_bytes, flush_stdout};
use png_progs::cstd::{atoi, cat, strerror};
use png_progs::{err, out};
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::rc::Rc;

fn exit(code: i32) -> ! {
    common::exit(code)
}

fn path_of(name: &[u8]) -> std::path::PathBuf {
    std::path::Path::new(std::ffi::OsStr::from_bytes(name)).to_path_buf()
}

/// `perror(s)`
fn perror(s: &[u8], e: &std::io::Error) {
    err_bytes(&cat(&[s, b": ", strerror(e).as_bytes(), b"\n"]));
}

/// A stream shared between the program (rewinds it) and the library's reader.
#[derive(Clone)]
struct Shared(Rc<RefCell<std::io::BufReader<std::fs::File>>>);

impl Read for Shared {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().read(buf)
    }
}

/// `read_by_row` (the copy to the temporary file is a read function installed by `read_png`)
// C: timepng.c:read_by_row
fn read_by_row(png: &mut Png, info: &mut Info) -> Result<()> {
    png.read_info(info)?;

    {
        let rowbytes = png.get_rowbytes(info);

        let mut row = vec![0u8; rowbytes];
        let mut display = vec![0u8; rowbytes];

        let height = png.get_image_height(info);
        let passes = png.set_interlace_handling();

        png.start_read_image()?;

        for _pass in 0..passes {
            let mut y = height;

            // NOTE: this trashes the row each time; interlace handling won't work, but this avoids memory thrashing
            // for speed testing and is somewhat representative of an application that works row-by-row.
            while y > 0 {
                y -= 1;
                png.read_row(Some(&mut row), Some(&mut display))?;
            }
        }
    }

    // Make sure to read to the end of the file:
    png.read_end(Some(info))?;
    Ok(())
}

/// Where `read_png` gets its data and (optionally) copies it to.
struct Io {
    input: Shared,
    output: Option<Rc<RefCell<std::fs::File>>>,
}

/// `read_png`: 1 on success (0 after a libpng error).  `transforms < 0` means by row.
// C: timepng.c:read_png
fn read_png(io: Io, transforms: i32) -> bool {
    // no_warnings
    let warn: WarnFn = Box::new(|_png: &mut Png, _w: &[u8]| None);
    let mut png = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, Some(warn)) {
        Some(p) => p,
        None => return false,
    };
    let mut info: Option<Box<Info>> = None;

    let result = (|| -> Result<()> {
        png.set_benign_errors(1 /*allowed*/);
        png.init_io_read(Box::new(io.input.clone()));

        info = png.create_info_struct();
        let info_ptr = match info.as_mut() {
            Some(i) => i,
            None => return Err(png.error("OOM allocating info structure")),
        };

        if transforms < 0 {
            if let Some(out) = io.output.clone() {
                // read_and_copy
                let input = io.input.clone();
                let f: ReadFn = Box::new(move |png: &mut Png, buf: &mut [u8]| {
                    let mut inp = input.clone();
                    if let Err(e) = inp.read_exact(buf) {
                        // errno is not set by a short read: the C code reports whatever `strerror(errno)` gives
                        let msg = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                            "Success".to_string()
                        } else {
                            strerror(&e)
                        };
                        return Err(png.error(msg));
                    }
                    if out.borrow_mut().write_all(buf).is_err() {
                        perror(b"temporary file", &std::io::Error::last_os_error());
                        err!("temporary file PNG write failed\n");
                        exit(1);
                    }
                    Ok(())
                });
                png.set_read_fn(0, Some(f));
            }
            read_by_row(&mut png, info_ptr)
        } else {
            png.read_png(info_ptr, transforms)
        }
    })();

    Png::destroy_read_struct(png, info, None);
    result.is_ok()
}

/// `mytime`: the process CPU time as (seconds, nanoseconds).
// C: timepng.c:mytime
fn mytime() -> Option<(u64, i64)> {
    if let Ok(s) = std::fs::read_to_string("/proc/self/schedstat") {
        if let Some(ns) = s
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
        {
            return Some((ns / 1_000_000_000, (ns % 1_000_000_000) as i64));
        }
    }
    if let Ok(s) = std::fs::read_to_string("/proc/self/stat") {
        // utime and stime are fields 14 and 15 (after the parenthesised command name), in clock ticks (100 Hz)
        if let Some(rest) = s.rsplit_once(')').map(|(_, r)| r) {
            let f: Vec<&str> = rest.split_whitespace().collect();
            if f.len() > 13 {
                if let (Ok(u), Ok(st)) = (f[11].parse::<u64>(), f[12].parse::<u64>()) {
                    let ns = (u + st) * 10_000_000;
                    return Some((ns / 1_000_000_000, (ns % 1_000_000_000) as i64));
                }
            }
        }
    }
    err!("CLOCK_PROCESS_CPUTIME_ID: No such file or directory\n");
    err!("timepng: could not get the time\n");
    None
}

// C: timepng.c:perform_one_test
fn perform_one_test(fp: &Shared, nfiles: i32, transforms: i32) -> bool {
    // Clear out all errors: rewind(fp)
    let _ = fp.0.borrow_mut().seek(SeekFrom::Start(0));

    let before = match mytime() {
        Some(t) => t,
        None => return false,
    };

    for i in 0..nfiles {
        if !read_png(
            Io {
                input: fp.clone(),
                output: None,
            },
            transforms,
        ) {
            perror(b"temporary file", &std::io::Error::from_raw_os_error(0));
            err!("file {}: error from libpng\n", i);
            return false;
        }
    }

    let after = match mytime() {
        Some(t) => t,
        None => return false,
    };

    // Work out the time difference and print it - this is the only output, so flush it immediately.
    let mut s = after.0.wrapping_sub(before.0);
    let mut ns = after.1 - before.1;

    if ns < 0 {
        s = s.wrapping_sub(1);
        ns += 1_000_000_000;

        if ns < 0 {
            err!("timepng: bad clock from kernel\n");
            return false;
        }
    }

    out!("{}.{:09}\n", s, ns);
    flush_stdout();

    // Successful return
    true
}

// C: timepng.c:add_one_file
fn add_one_file(fp: &Rc<RefCell<std::fs::File>>, name: &[u8]) -> bool {
    match std::fs::File::open(path_of(name)) {
        Ok(ip) => {
            // Read the file using libpng; this detects errors and also deals with files which contain data beyond
            // the end of the file.
            let mut ok = false;

            let pos = match fp.borrow_mut().stream_position() {
                Ok(p) => p,
                Err(e) => {
                    // Fatal error reading the start:
                    perror(b"temporary file", &e);
                    err!("temporary file fgetpos error\n");
                    exit(1);
                }
            };

            let input = Shared(Rc::new(RefCell::new(std::io::BufReader::new(ip))));
            if read_png(
                Io {
                    input,
                    output: Some(fp.clone()),
                },
                -1, /*by row*/
            ) {
                ok = true; // read ok
            } else {
                err_bytes(&cat(&[name, b": file not added\n"]));
            }

            if ok {
                return true;
            }

            // Did not read the file successfully, simply rewind the temporary file.
            if let Err(e) = fp.borrow_mut().seek(SeekFrom::Start(pos)) {
                perror(b"temporary file", &e);
                err!("temporary file fsetpos error\n");
                exit(1);
            }
        }
        Err(e) => {
            // file open error:
            perror(name, &e);
            err_bytes(&cat(&[name, b": open failed\n"]));
        }
    }

    false // file not added
}

// C: timepng.c:usage
fn usage() -> ! {
    err!(
        "Usage:\n timepng --assemble <assembly> {{files}}\n  Read the files into <assembly>, output the count.  Options are ignored.\n timepng --dissemble <assembly> <count> [options]\n  Time <count> files from <assembly>, additional files may not be given.\n Otherwise:\n  Read the files into a temporary file and time the decode\nTransforms:\n  --by-image: read by image with png_read_png\n  --<transform>: implies by-image, use PNG_TRANSFORM_<transform>\n  Otherwise: read by row using png_read_row (to a single row buffer)\n"
    );
    err!(
        "{{files}}:\n  PNG files to copy into the assembly and time.  Invalid files are skipped\n  with appropriate error messages.  If no files are given the list of files\n  is read from stdin with each file name terminated by a newline\nOutput:\n  For --assemble the output is the name of the assembly file followed by the\n  count of the files it contains; the arguments for --dissemble.  Otherwise\n  the output is the total decode time in seconds.\n"
    );
    exit(99)
}

/// `fgets(filename, FILENAME_MAX+1, stdin)`: `None` at EOF with nothing read.
fn fgets(limit: usize) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let stdin = std::io::stdin();
    let mut lock = stdin.lock();
    let mut b = [0u8; 1];
    while line.len() < limit {
        match lock.read(&mut b) {
            Ok(0) => break,
            Ok(_) => {
                line.push(b[0]);
                if b[0] == b'\n' {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}

fn main() {
    let args: Vec<Vec<u8>> = std::env::args_os().map(|a| a.into_vec()).collect();
    let mut ok = false;
    let mut err_flag = false;
    let mut nfiles: i32 = 0;
    let mut transforms: i32 = -1; // by row
    let mut assembly: Option<Vec<u8>> = None;
    // `argv`/`argc` as the C code sees them after skipping the assembly arguments: argv[0] is a placeholder.
    let mut skip = 1usize;

    let fp: std::fs::File;
    let argc0 = args.len();

    if argc0 > 2 && args[1] == b"--assemble" {
        // Just build the test file, argv[2] is the file name.
        let a = args[2].clone();
        match std::fs::File::create(path_of(&a)) {
            Ok(f) => fp = f,
            Err(e) => {
                perror(&a, &e);
                err_bytes(&cat(&[
                    b"timepng --assemble ",
                    &a,
                    b": could not open for write\n",
                ]));
                usage();
            }
        }
        assembly = Some(a);
        skip = 3;
    } else if argc0 > 3 && args[1] == b"--dissemble" {
        match std::fs::File::open(path_of(&args[2])) {
            Ok(f) => fp = f,
            Err(e) => {
                perror(&args[2], &e);
                err_bytes(&cat(&[
                    b"timepng --dissemble ",
                    &args[2],
                    b": could not open for read\n",
                ]));
                usage();
            }
        }

        nfiles = atoi(&args[3]);
        if nfiles <= 0 {
            err_bytes(&cat(&[
                b"timepng --dissemble <file> <count>: ",
                &args[3],
                b" is not a count\n",
            ]));
            exit(99);
        }
        skip = 4;
    } else {
        // Else use a temporary file
        match tmpfile() {
            Ok(f) => fp = f,
            Err(e) => {
                perror(b"tmpfile", &e);
                err!("timepng: could not open the temporary file\n");
                exit(1); // not a user error
            }
        }
    }

    let fp = Rc::new(RefCell::new(fp));
    // `argv[1..]` of the C code: args[skip..]
    let mut idx = skip;

    // Handle the transforms:
    while idx < args.len() && args[idx].len() >= 2 && args[idx][0] == b'-' && args[idx][1] == b'-' {
        let opt: &[u8] = &args[idx][2..];
        idx += 1;

        // Transforms turn on the by-image processing and maybe set some transforms:
        if transforms == -1 {
            transforms = PNG_TRANSFORM_IDENTITY;
        }

        match opt {
            b"by-image" => { /* handled above */ }
            b"STRIP_16" => transforms |= PNG_TRANSFORM_STRIP_16,
            b"STRIP_ALPHA" => transforms |= PNG_TRANSFORM_STRIP_ALPHA,
            b"PACKING" => transforms |= PNG_TRANSFORM_PACKING,
            b"PACKSWAP" => transforms |= PNG_TRANSFORM_PACKSWAP,
            b"EXPAND" => transforms |= PNG_TRANSFORM_EXPAND,
            b"INVERT_MONO" => transforms |= PNG_TRANSFORM_INVERT_MONO,
            b"SHIFT" => transforms |= PNG_TRANSFORM_SHIFT,
            b"BGR" => transforms |= PNG_TRANSFORM_BGR,
            b"SWAP_ALPHA" => transforms |= PNG_TRANSFORM_SWAP_ALPHA,
            b"SWAP_ENDIAN" => transforms |= PNG_TRANSFORM_SWAP_ENDIAN,
            b"INVERT_ALPHA" => transforms |= PNG_TRANSFORM_INVERT_ALPHA,
            b"STRIP_FILLER" => transforms |= PNG_TRANSFORM_STRIP_FILLER,
            b"STRIP_FILLER_BEFORE" => transforms |= PNG_TRANSFORM_STRIP_FILLER_BEFORE,
            b"STRIP_FILLER_AFTER" => transforms |= PNG_TRANSFORM_STRIP_FILLER_AFTER,
            b"GRAY_TO_RGB" => transforms |= PNG_TRANSFORM_GRAY_TO_RGB,
            b"EXPAND_16" => transforms |= PNG_TRANSFORM_EXPAND_16,
            b"SCALE_16" => transforms |= PNG_TRANSFORM_SCALE_16,
            _ => {
                err_bytes(&cat(&[b"timepng ", opt, b": unrecognized transform\n"]));
                usage();
            }
        }
    }

    let remaining = args.len() - idx; // `argc - 1` of the C code

    // Handle the files:
    if remaining > 0 && nfiles > 0 {
        usage(); // Additional files not valid with --dissemble
    } else if remaining > 0 {
        for a in &args[idx..] {
            if nfiles == i32::MAX {
                err_bytes(&cat(&[a, b": skipped, too many files\n"]));
                break;
            } else if add_one_file(&fp, a) {
                nfiles += 1;
            }
        }
    } else if nfiles == 0 {
        // Read from stdin without --dissemble
        const FILENAME_MAX: usize = 4096;
        while let Some(mut filename) = fgets(FILENAME_MAX) {
            if let Some(p) = filename.iter().position(|&b| b == 0) {
                filename.truncate(p);
            }
            let len = filename.len();

            if len > 0 && filename[len - 1] == b'\n' {
                filename.truncate(len - 1);
                if nfiles == i32::MAX {
                    err_bytes(&cat(&[&filename, b": skipped, too many files\n"]));
                    break;
                } else if add_one_file(&fp, &filename) {
                    nfiles += 1;
                }
            } else {
                let tail = &filename[len.saturating_sub(32)..];
                err_bytes(&cat(&[b"timepng: file name too long: ...", tail, b"\n"]));
                err_flag = true;
                break;
            }
        }
    }

    // Perform the test, or produce the --assemble output:
    if !err_flag {
        if nfiles > 0 {
            if let Some(assembly) = &assembly {
                match fp.borrow_mut().flush() {
                    Ok(()) => {
                        out!(
                            "{} {}\n",
                            String::from_utf8_lossy(assembly).into_owned(),
                            nfiles
                        );
                        flush_stdout();
                        ok = true;
                    }
                    Err(e) => {
                        perror(assembly, &e);
                        err_bytes(&cat(&[assembly, b": close failed\n"]));
                    }
                }
            } else {
                // `FILE *fp` becomes a buffered reader positioned by `rewind`
                let file = match Rc::try_unwrap(fp) {
                    Ok(c) => c.into_inner(),
                    Err(_) => unreachable!("no other owner of the stream"),
                };
                let shared = Shared(Rc::new(RefCell::new(std::io::BufReader::new(file))));
                ok = perform_one_test(&shared, nfiles, transforms);
            }
        } else {
            usage();
        }
    }

    // Exit code 0 on success.
    exit(if ok { 0 } else { 1 });
}

/// `tmpfile()`: an unlinked read/write file in the temporary directory.
fn tmpfile() -> std::io::Result<std::fs::File> {
    let mut n = 0u32;
    loop {
        let p = std::env::temp_dir().join(format!("timepng-tmp-{}-{}", std::process::id(), n));
        n += 1;
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(f) => {
                let _ = std::fs::remove_file(&p);
                return Ok(f);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}
