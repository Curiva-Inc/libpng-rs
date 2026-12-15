//! Port of `contrib/tools/png-fix-itxt.c`: copy a PNG from stdin to stdout, repairing the length field of iTXt
//! chunks written by libpng 1.6.0/1.6.1 by hunting for the CRC.
// C: contrib/tools/png-fix-itxt.c

use rs_zlib::crc32;
use std::io::{self, Read, Write};

const MAX_LENGTH: usize = 500_000;

/// getchar(): `None` is EOF (or a read error, which C also reports as EOF).
struct Input {
    r: io::BufReader<io::Stdin>,
}

impl Input {
    fn getc(&mut self) -> Option<u8> {
        let mut b = [0u8; 1];
        loop {
            match self.r.read(&mut b) {
                Ok(1) => return Some(b[0]),
                Ok(_) => return None,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
    }
}

struct Output {
    w: io::BufWriter<io::Stdout>,
}

impl Output {
    fn put(&mut self, c: u8) {
        let _ = self.w.write_all(&[c]);
    }
}

/// The body of `main` after the signature; returns when the C program would `break`/`return`.
// C: png-fix-itxt.c:main
fn run(inp: &mut Input, out: &mut Output) {
    let mut buf = vec![0u8; MAX_LENGTH];

    // Skip 8-byte signature
    for _ in 0..8 {
        match inp.getc() {
            Some(c) => out.put(c),
            None => return,
        }
    }

    // `GETBREAK` inside the outer loop: leave the program on EOF.
    macro_rules! get {
        () => {
            match inp.getc() {
                Some(c) => c,
                None => return,
            }
        };
    }

    loop {
        // Read the length
        let mut length: u64;
        buf[0] = get!();
        length = u64::from(buf[0]) << 8;
        buf[1] = get!();
        length += u64::from(buf[1]);
        length <<= 8;
        buf[2] = get!();
        length += u64::from(buf[2]);
        length <<= 8;
        buf[3] = get!();
        length += u64::from(buf[3]);

        // Read the chunkname
        for slot in &mut buf[4..8] {
            *slot = get!();
        }

        // iTXt = (105, 84, 88, 116)
        if buf[4] == 105 && buf[5] == 84 && buf[6] == 88 && buf[7] == 116 {
            if length >= (MAX_LENGTH - 12) as u64 {
                return; // To do: handle this more gracefully
            }
            let mut len = length as usize;

            // Copy the data bytes
            for slot in &mut buf[8..len + 12] {
                *slot = get!();
            }

            // Calculate the CRC
            let mut crc = crc32(crc32(0, &[]), &buf[4..4 + len + 4]);

            loop {
                // Check the CRC
                if ((crc >> 24) & 0xff) as u8 == buf[len + 8]
                    && ((crc >> 16) & 0xff) as u8 == buf[len + 9]
                    && ((crc >> 8) & 0xff) as u8 == buf[len + 10]
                    && (crc & 0xff) as u8 == buf[len + 11]
                {
                    break;
                }

                len += 1;

                if len >= MAX_LENGTH - 12 {
                    break;
                }

                buf[len + 11] = get!();

                // Update the CRC
                crc = crc32(crc, &buf[7 + len..8 + len]);
            }

            // Update length bytes
            buf[0] = ((len >> 24) & 0xff) as u8;
            buf[1] = ((len >> 16) & 0xff) as u8;
            buf[2] = ((len >> 8) & 0xff) as u8;
            buf[3] = (len & 0xff) as u8;

            // Write the fixed iTXt chunk (length, name, data, crc)
            for &b in &buf[..len + 12] {
                out.put(b);
            }
        } else {
            // Copy bytes that were already read (length and chunk name)
            for &b in &buf[..8] {
                out.put(b);
            }

            // Copy data bytes and CRC
            let mut i = 8u64;
            while i < length + 12 {
                let c = get!();
                out.put(c);
                i += 1;
            }

            // IEND = (73, 69, 78, 68)
            if buf[4] == 73 && buf[5] == 69 && buf[6] == 78 && buf[7] == 68 {
                return;
            }
        }
    }
}

fn main() {
    let mut inp = Input {
        r: io::BufReader::with_capacity(1 << 16, io::stdin()),
    };
    let mut out = Output {
        w: io::BufWriter::with_capacity(1 << 16, io::stdout()),
    };
    run(&mut inp, &mut out);
    let _ = out.w.flush();
}
