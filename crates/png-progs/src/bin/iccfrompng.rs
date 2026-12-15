//! Rust port of `contrib/examples/iccfrompng.c`: extract the iCCP profile of each PNG argument into a file with the
//! extension replaced by `.icc`.
// C: contrib/examples/iccfrompng.c

use png_progs::exutil::{argv_bytes, err_parts, out_parts, path_of};
use png_progs::{common, err};
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::{Info, Png, Result};
use std::io::Write;

/// What `extract()` returns in C: NULL (error), the `no_profile` marker, or the malloc'ed profile.
enum Extracted {
    Error,
    NoProfile,
    Profile(Vec<u8>),
}

// C: iccfrompng.c:extract
fn extract(fp: std::fs::File) -> Extracted {
    let mut png = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => {
            err!("iccfrompng: version library mismatch?\n");
            return Extracted::Error;
        }
    };
    let mut info: Option<Box<Info>> = None;

    // The setjmp(png_jmpbuf(png_ptr)) branch is the `Err` arm.
    let body = |png: &mut Png, info: &mut Option<Box<Info>>| -> Result<Extracted> {
        png.init_io_read(Box::new(fp));

        *info = png.create_info_struct();
        let ip = match info.as_mut() {
            Some(i) => i,
            None => return Err(png.error("OOM allocating info structure")),
        };

        png.read_info(ip)?;

        match png.get_iCCP(ip) {
            Some(r) => {
                // result = malloc(*proflen); memcpy(result, profile, *proflen);
                let mut v = vec![0u8; r.proflen as usize];
                let n = v.len().min(r.profile.len());
                v[..n].copy_from_slice(&r.profile[..n]);
                Ok(Extracted::Profile(v))
            }
            None => Ok(Extracted::NoProfile),
        }
    };

    let r = body(&mut png, &mut info);
    Png::destroy_read_struct(png, info, None);
    r.unwrap_or(Extracted::Error)
}

// C: iccfrompng.c:extract_one_file
fn extract_one_file(filename: &[u8], verbose: bool) -> bool {
    let mut result = false;

    match std::fs::File::open(path_of(filename)) {
        Ok(fp) => match extract(fp) {
            Extracted::Profile(profile) => {
                let len = match filename.iter().rposition(|&b| b == b'.') {
                    Some(p) => p,
                    None => filename.len(),
                };
                let mut output = filename[..len].to_vec();
                output.extend_from_slice(b".icc");

                match std::fs::File::create(path_of(&output)) {
                    Ok(mut of) => {
                        // fwrite(profile, proflen, 1, of) == 1 (a zero size writes nothing and returns 0)
                        let ok = !profile.is_empty()
                            && of.write_all(&profile).is_ok()
                            && of.flush().is_ok();
                        drop(of);
                        if ok {
                            if verbose {
                                out_parts(&[filename, b" -> ", &output, b"\n"]);
                            }
                            // Success return
                            result = true;
                        } else {
                            err_parts(&[&output, b": error writing profile\n"]);
                            if std::fs::remove_file(path_of(&output)).is_err() {
                                err_parts(&[&output, b": could not remove file\n"]);
                            }
                        }
                    }
                    Err(_) => err_parts(&[&output, b": failed to open output file\n"]),
                }
            }
            Extracted::NoProfile => {
                if verbose {
                    out_parts(&[filename, b" has no profile\n"]);
                }
            }
            Extracted::Error => {}
        },
        Err(_) => err_parts(&[filename, b": could not open file\n"]),
    }

    result
}

fn main() {
    let argv = argv_bytes();
    let mut verbose = true;
    let mut extracted = false;

    for a in argv.iter().skip(1) {
        if a.as_slice() == b"-q" {
            verbose = false;
        } else if extract_one_file(a, verbose) {
            extracted = true;
        }
    }

    // Exit code is true if any extract succeeds
    common::exit(if extracted { 0 } else { 1 });
}
