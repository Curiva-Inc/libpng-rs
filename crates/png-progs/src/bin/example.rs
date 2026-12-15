//! Driver for the Rust port of `example.c` (see `png_progs::example`).
//!
//! * `example IN OUT`: the simplified-API `main` of example.c (exit status 0 / 1 / 2 as in C).
//! * `example --check FILE`: `check_if_png` (prints `PNG` or `not PNG`).
//! * `example --read METHOD XFORMS SIG IN OUT`: `read_png` (METHOD `hilevel|entire|single|rect|sparkle`, SIG = signature
//!   bytes consumed by the caller first), the result dumped to OUT.
//! * `example --readfile METHOD XFORMS IN OUT`: `read_png`, prototype 1 (the function opens the file).
//! * `example --prog CHUNK XFORMS IN OUT`: the progressive reader fed CHUNK bytes at a time, result dumped to OUT.
//! * `example --write W H COLOR DEPTH INTERLACE METHOD XFORMS OUT`: `write_png` of a test pattern.
//!
//! The extra commands are the driver the tests use to compare against the compilable C rendition of the template.
// C: example.c

use png_progs::common;
use png_progs::example::*;
use png_progs::exutil::{argv_bytes, path_of};
use std::io::{Read, Write};

fn s(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn num(b: &[u8]) -> i64 {
    png_progs::exutil::atol(b)
}

fn dump(im: &ReadImage, out: &[u8]) -> i32 {
    let mut f = match std::fs::File::create(path_of(out)) {
        Ok(f) => f,
        Err(_) => return 3,
    };
    let mut buf = format!(
        "{} {} {} {} {} {} {} valid={}\n",
        im.width,
        im.height,
        im.bit_depth,
        im.color_type,
        im.interlace_type,
        im.channels,
        im.rowbytes,
        im.valid
    )
    .into_bytes();
    for r in &im.rows {
        buf.extend_from_slice(r);
    }
    let _ = f.write_all(&buf);
    0
}

fn run(argv: &[Vec<u8>]) -> i32 {
    let a = |i: usize| -> &[u8] { &argv[i] };

    if argv.len() == 3 && a(1) == b"--check" {
        let (_fp, r) = check_if_png(a(2));
        png_progs::out!("{}\n", if r { "PNG" } else { "not PNG" });
        return 0;
    }

    if argv.len() == 7 && a(1) == b"--read" {
        let method = match ReadMethod::parse(&s(a(2))) {
            Some(m) => m,
            None => return 2,
        };
        let sig = num(a(4)) as i32;
        let mut fp = match std::fs::File::open(path_of(a(5))) {
            Ok(f) => f,
            Err(_) => {
                png_progs::err!("cannot open {}\n", s(a(5)));
                return 3;
            }
        };
        if sig > 0 {
            let mut buf = vec![0u8; sig.max(0) as usize];
            if sig as usize > PNG_BYTES_TO_CHECK || fp.read_exact(&mut buf).is_err() {
                return 3;
            }
        }
        return match read_png(fp, sig, method, &s(a(3))) {
            Ok(im) => dump(&im, a(6)),
            Err(_) => 1,
        };
    }

    if argv.len() == 6 && a(1) == b"--readfile" {
        let method = match ReadMethod::parse(&s(a(2))) {
            Some(m) => m,
            None => return 2,
        };
        return match read_png_file(a(4), method, &s(a(3))) {
            Ok(im) => dump(&im, a(5)),
            Err(_) => 1,
        };
    }

    if argv.len() == 6 && a(1) == b"--prog" {
        let chunk = num(a(2));
        let data = match std::fs::read(path_of(a(4))) {
            Ok(d) if chunk > 0 => d,
            _ => return 3,
        };
        let mut rd = match ProgressiveReader::new(&s(a(3))) {
            Ok(r) => r,
            Err(_) => return 1,
        };
        for piece in data.chunks(chunk as usize) {
            if rd.process_data(piece).is_err() {
                return 1;
            }
        }
        let r = match rd.snapshot() {
            Some(im) => dump(&im, a(5)),
            None => 3,
        };
        rd.finish();
        return r;
    }

    if argv.len() == 10 && a(1) == b"--write" {
        let method = match WriteMethod::parse(&s(a(7))) {
            Some(m) => m,
            None => return 2,
        };
        let spec = WriteSpec {
            width: num(a(2)) as u32,
            height: num(a(3)) as u32,
            color_type: num(a(4)) as i32,
            bit_depth: num(a(5)) as i32,
            interlacing: num(a(6)) != 0,
            method,
        };
        return match write_png(a(9), &spec, &s(a(8))) {
            Ok(()) => 0,
            Err(_) => 1,
        };
    }

    simple_main(argv)
}

fn main() {
    let argv = argv_bytes();
    let r = run(&argv);
    common::exit(r);
}
