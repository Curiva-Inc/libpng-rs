// Rust port of zlib 1.3.1 test/minigzip.c (Copyright (C) 1995-2006, 2010, 2011, 2016 Jean-loup Gailly; zlib
// licence). minigzip is a minimal implementation of the gzip utility, only an example of using zlib.
//
// Usage:  minigzip [-c] [-d] [-f] [-h] [-r] [-1 to -9] [files...]
//   -c : write to standard output
//   -d : decompress
//   -f : compress with Z_FILTERED
//   -h : compress with Z_HUFFMAN_ONLY
//   -r : compress with Z_RLE
//   -1 to -9 : compression level
use rs_zlib::{GzFile, Z_OK};
use std::io::{Read, Write};
use std::os::fd::AsFd;

const GZ_SUFFIX: &str = ".gz";
const BUFLEN: usize = 16384;
const MAX_NAME_LEN: usize = 1024;

/// Display error message and exit
fn error(prog: &str, msg: &str) -> ! {
    eprintln!("{}: {}", prog, msg);
    std::process::exit(1);
}

fn gz_msg(f: &GzFile) -> String {
    f.error().0.to_string()
}

/// Compress input to output then close both files.
fn gz_compress<R: Read>(prog: &str, mut input: R, mut out: GzFile) {
    let mut buf = vec![0u8; BUFLEN];
    loop {
        let len = match input.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("fread: {}", e);
                std::process::exit(1);
            }
        };
        if len == 0 {
            break;
        }
        if out.write(&buf[..len]) != len as i32 {
            error(prog, &gz_msg(&out));
        }
    }
    drop(input);
    if out.close() != Z_OK {
        error(prog, "failed gzclose");
    }
}

/// Uncompress input to output then close both files.
fn gz_uncompress<W: Write>(prog: &str, mut input: GzFile, mut out: W) {
    let mut buf = vec![0u8; BUFLEN];
    loop {
        let len = input.read(&mut buf);
        if len < 0 {
            error(prog, &gz_msg(&input));
        }
        if len == 0 {
            break;
        }
        if out.write_all(&buf[..len as usize]).is_err() {
            error(prog, "failed fwrite");
        }
    }
    if out.flush().is_err() {
        error(prog, "failed fclose");
    }
    drop(out);
    if input.close() != Z_OK {
        error(prog, "failed gzclose");
    }
}

/// Compress the given file: create a corresponding .gz file and remove the original.
fn file_compress(prog: &str, file: &str, mode: &str) {
    if file.len() + GZ_SUFFIX.len() >= MAX_NAME_LEN {
        eprintln!("{}: filename too long", prog);
        std::process::exit(1);
    }
    let outfile = format!("{}{}", file, GZ_SUFFIX);
    let input = match std::fs::File::open(file) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: {}", file, strerr(&e));
            std::process::exit(1);
        }
    };
    let out = match GzFile::open(&outfile, mode) {
        Some(o) => o,
        None => {
            eprintln!("{}: can't gzopen {}", prog, outfile);
            std::process::exit(1);
        }
    };
    gz_compress(prog, input, out);
    let _ = std::fs::remove_file(file);
}

/// Uncompress the given file and remove the original.
fn file_uncompress(prog: &str, file: &str) {
    if file.len() + GZ_SUFFIX.len() >= MAX_NAME_LEN {
        eprintln!("{}: filename too long", prog);
        std::process::exit(1);
    }
    let (infile, outfile): (String, String);
    if file.len() > GZ_SUFFIX.len() && file.ends_with(GZ_SUFFIX) {
        infile = file.to_string();
        outfile = file[..file.len() - 3].to_string();
    } else {
        outfile = file.to_string();
        infile = format!("{}{}", file, GZ_SUFFIX);
    }
    let input = match GzFile::open(&infile, "rb") {
        Some(i) => i,
        None => {
            eprintln!("{}: can't gzopen {}", prog, infile);
            std::process::exit(1);
        }
    };
    let out = match std::fs::File::create(&outfile) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: {}", file, strerr(&e));
            std::process::exit(1);
        }
    };
    gz_uncompress(prog, input, out);
    let _ = std::fs::remove_file(&infile);
}

fn strerr(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let prog = argv[0].clone();
    let mut copyout = false;
    let mut uncompr = false;
    // C: outmode = "wb6 " with outmode[2] the level and outmode[3] the strategy
    let mut outmode: [u8; 4] = *b"wb6 ";
    let bname = prog.rsplit('/').next().unwrap_or(&prog).to_string();
    if bname == "gunzip" {
        uncompr = true;
    } else if bname == "zcat" {
        copyout = true;
        uncompr = true;
    }
    let mut args = &argv[1..];
    while let Some(a) = args.first() {
        let b = a.as_bytes();
        if a == "-c" {
            copyout = true;
        } else if a == "-d" {
            uncompr = true;
        } else if a == "-f" {
            outmode[3] = b'f';
        } else if a == "-h" {
            outmode[3] = b'h';
        } else if a == "-r" {
            outmode[3] = b'R';
        } else if b.len() == 2 && b[0] == b'-' && (b'1'..=b'9').contains(&b[1]) {
            outmode[2] = b[1];
        } else {
            break;
        }
        args = &args[1..];
    }
    let outmode_s: String = if outmode[3] == b' ' {
        String::from_utf8_lossy(&outmode[..3]).into_owned()
    } else {
        String::from_utf8_lossy(&outmode).into_owned()
    };

    if args.is_empty() {
        if uncompr {
            let fd = std::io::stdin()
                .as_fd()
                .try_clone_to_owned()
                .expect("dup stdin");
            let file = match GzFile::dopen_fd(fd, 0, "rb") {
                Some(f) => f,
                None => error(&prog, "can't gzdopen stdin"),
            };
            gz_uncompress(&prog, file, std::io::stdout());
        } else {
            let fd = std::io::stdout()
                .as_fd()
                .try_clone_to_owned()
                .expect("dup stdout");
            let file = match GzFile::dopen_fd(fd, 1, &outmode_s) {
                Some(f) => f,
                None => error(&prog, "can't gzdopen stdout"),
            };
            gz_compress(&prog, std::io::stdin(), file);
        }
    } else {
        for f in args {
            if uncompr {
                if copyout {
                    match GzFile::open(f, "rb") {
                        None => eprintln!("{}: can't gzopen {}", prog, f),
                        Some(file) => gz_uncompress(&prog, file, std::io::stdout()),
                    }
                } else {
                    file_uncompress(&prog, f);
                }
            } else if copyout {
                match std::fs::File::open(f) {
                    Err(e) => eprintln!("{}: {}", f, strerr(&e)),
                    Ok(input) => {
                        let fd = std::io::stdout()
                            .as_fd()
                            .try_clone_to_owned()
                            .expect("dup stdout");
                        let file = match GzFile::dopen_fd(fd, 1, &outmode_s) {
                            Some(f) => f,
                            None => error(&prog, "can't gzdopen stdout"),
                        };
                        gz_compress(&prog, input, file);
                    }
                }
            } else {
                file_compress(&prog, f, &outmode_s);
            }
        }
    }
}
