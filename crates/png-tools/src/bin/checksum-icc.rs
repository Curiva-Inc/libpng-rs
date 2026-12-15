//! Port of `contrib/tools/checksum-icc.c`: print `PNG_ICC_CHECKSUM(...)` lines (adler32, crc32, MD5 field, intent,
//! date, length, file name) for ICC profile files.
// C: contrib/tools/checksum-icc.c

use png_tools::cutil::*;
use rs_zlib::{adler32, adler32_z, crc32, crc32_z};
use std::fs::File;
use std::io::{self, Read};

/// `Err(errno)` when `ferror(ip)` would be set.
// C: checksum-icc.c:read_one_file
fn read_one_file(ip: &mut dyn Read, name: &[u8]) -> Result<(), i32> {
    let mut length: u64 = 0;
    let mut a32 = adler32_z(0, None);
    let mut c32 = crc32_z(0, None);
    // NOTE: the C `header` is uninitialised stack memory; for inputs shorter than 132 bytes the header fields
    // printed from it are indeterminate there (zero here).
    let mut header = [0u8; 132];

    let mut chunk = vec![0u8; 1 << 16];
    loop {
        let n = match ip.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.raw_os_error().unwrap_or(5)),
        };
        for &b in &chunk[..n] {
            if (length as usize) < header.len() && length < header.len() as u64 {
                header[length as usize] = b;
            }
            length += 1;
        }
        a32 = adler32(a32, &chunk[..n]);
        c32 = crc32(c32, &chunk[..n]);
    }

    let h = |x: usize| u32::from(header[x]);
    let u16_ = |x: usize| h(x) * 256 + h(x + 1);
    // C: `header[x]*256` is int arithmetic; u16(x)*65536 is int too and wraps (UB) for the high bit: same bits.
    let u32_ = |x: usize| u16_(x).wrapping_mul(65536).wrapping_add(u16_(x + 2));
    let mut s = format!(
        "PNG_ICC_CHECKSUM(0x{:08x}, 0x{:08x},\n   PNG_MD5(0x{:02x}{:02x}{:02x}{:02x}, 0x{:02x}{:02x}{:02x}{:02x}, \
         0x{:02x}{:02x}{:02x}{:02x}, 0x{:02x}{:02x}{:02x}{:02x}), {},\n   \"",
        a32,
        c32,
        header[84],
        header[85],
        header[86],
        header[87],
        header[88],
        header[89],
        header[90],
        header[91],
        header[92],
        header[93],
        header[94],
        header[95],
        header[96],
        header[97],
        header[98],
        header[99],
        u32_(64) as i32,
    );
    s.push_str(&format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:02}\", {}, \"",
        u16_(24),
        u16_(26),
        u16_(28),
        u16_(30),
        u16_(32),
        u16_(34),
        length
    ));
    let mut bytes = s.into_bytes();
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(b"\")\n");
    stdout_write(&bytes);
    Ok(())
}

/// `perror(name)` + the "read error" line + the `/* ERROR */` marker on stdout.
fn report_error(name: &[u8], errno: i32, what_for_marker: &[u8]) {
    // glibc perror: an empty string prints no prefix
    let mut e = name.to_vec();
    if !name.is_empty() {
        e.extend_from_slice(b": ");
    }
    e.extend_from_slice(strerror_code(errno).as_bytes());
    e.push(b'\n');
    stderr_write(&e);
    let mut e = name.to_vec();
    e.extend_from_slice(b": read error\n");
    stderr_write(&e);
    let mut m = b"/* ERROR: ".to_vec();
    m.extend_from_slice(what_for_marker);
    m.extend_from_slice(b" */\n");
    stdout_write(&m);
}

fn main() {
    let args = args_bytes();
    let mut err = 0;

    stdout_str("/* adler32, crc32, MD5[16], intent, date, length, file-name */\n");

    if args.len() > 1 {
        for name in &args[1..] {
            match File::open(path_of(name)) {
                Ok(mut f) => {
                    if let Err(errno) = read_one_file(&mut f, name) {
                        err = 1;
                        report_error(name, errno, name);
                    }
                }
                Err(e) => {
                    err = 1;
                    report_error(name, e.raw_os_error().unwrap_or(2), name);
                    // C then calls fclose(NULL), which crashes glibc with SIGSEGV; the unflushed stdio buffer is lost.
                    crash_like_fclose_null();
                }
            }
        }
    } else {
        let mut si = io::stdin().lock();
        if let Err(errno) = read_one_file(&mut si, b"-") {
            err = 1;
            report_error(b"stdin", errno, b"stdin");
        }
    }

    exit(err);
}

/// `fclose(NULL)` terminates the C program with SIGSEGV (glibc dereferences the stream).  Safe Rust cannot fault, so
/// send ourselves the signal (twice: the first delivery only makes Rust's stack-overflow handler restore SIG_DFL).
fn crash_like_fclose_null() -> ! {
    let pid = std::process::id().to_string();
    for _ in 0..2 {
        let _ = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -SEGV {pid}"))
            .status();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    std::process::abort()
}
