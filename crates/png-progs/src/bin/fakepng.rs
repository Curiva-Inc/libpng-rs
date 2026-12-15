//! Rust port of `contrib/libtests/fakepng.c`: writes a PNG signature, an IHDR chunk and then an endless stream of
//! `unKn` (private, safe-to-copy) empty chunks to stdout; the output is meant to be piped into a reader that is
//! expected to stop at some limit.
//!
//! DEVIATION: the C program dies of SIGPIPE when the reader closes the pipe; Rust ignores SIGPIPE, so a failed write
//! ends the program with the conventional 128+SIGPIPE exit status (141) instead.
// C: contrib/libtests/fakepng.c
#![forbid(unsafe_code)]

use std::io::Write;

/// `put_uLong`: 4 bytes, big endian (`putchar(val >> 24)` ... `putchar(val >> 0)`).
// C: fakepng.c:put_uLong
fn put_ulong(out: &mut Vec<u8>, val: u32) {
    out.extend_from_slice(&val.to_be_bytes());
}

/// `put_chunk`: length (excluding the tag), the tag and data, and the CRC of tag and data.
// C: fakepng.c:put_chunk
fn put_chunk(out: &mut Vec<u8>, chunk: &[u8]) {
    put_ulong(out, (chunk.len() - 4) as u32); // Exclude the tag
    out.extend_from_slice(chunk);
    put_ulong(
        out,
        rs_zlib::crc32::crc32(rs_zlib::crc32::crc32(0, &[]), chunk),
    );
}

// C: fakepng.c:signature
const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

// C: fakepng.c:IHDR
const IHDR: [u8; 17] = [
    73, 72, 68, 82, // IHDR
    0, 0, 0, 1, // width
    0, 0, 0, 1, // height
    1, // bit depth
    0, // color type: greyscale
    0, // compression method
    0, // filter method
    0, // interlace method: none
];

/// "unKn" - private safe to copy
// C: fakepng.c:unknown
const UNKNOWN: [u8; 4] = *b"unKn";

fn main() {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 16);

    buf.extend_from_slice(&SIGNATURE);
    put_chunk(&mut buf, &IHDR);

    // for (;;) put_chunk(unknown, sizeof unknown);
    loop {
        while buf.len() < (1 << 16) {
            put_chunk(&mut buf, &UNKNOWN);
        }
        if out.write_all(&buf).is_err() {
            std::process::exit(141);
        }
        buf.clear();
    }
}
