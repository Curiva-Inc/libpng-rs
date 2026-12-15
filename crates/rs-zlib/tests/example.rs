// Rust port of zlib 1.3.1 test/example.c (Copyright (C) 1995-2006, 2011, 2016 Jean-loup Gailly; zlib licence): every
// sub-test of the C `main` is a #[test] here, with the same data, buffer sizes and checks.
use rs_zlib::*;

const HELLO: &[u8] = b"hello, hello!\0"; // C: strlen(hello)+1 bytes are used
const DICTIONARY: &[u8] = b"hello\0"; // C: sizeof(dictionary) == 6

fn tmpname(tag: &str) -> String {
    let mut p = std::env::temp_dir();
    p.push(format!("rs-zlib-example-{}-{}.gz", std::process::id(), tag));
    p.to_string_lossy().into_owned()
}

fn cstr(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

// ===========================================================================
// Test compress() and uncompress()
#[test]
fn test_compress() {
    let mut compr = vec![0u8; 60000];
    let uncompr_len = 20000;
    let len = HELLO.len();
    let (err, clen) = compress(&mut compr, &HELLO[..len]);
    assert_eq!(err, Z_OK, "compress");
    let (err, out) = uncompress(&compr[..clen], uncompr_len);
    assert_eq!(err, Z_OK, "uncompress");
    assert_eq!(out, HELLO);
}

// ===========================================================================
// Test read/write of .gz files
#[test]
fn test_gzio() {
    let fname = tmpname("gzio");
    let uncompr_len = 20000usize;
    let len = HELLO.len() as i32;

    let mut file = GzFile::open(&fname, "wb").expect("gzopen error");
    file.putc(b'h' as i32);
    assert_eq!(file.puts(b"ello"), 4, "gzputs err: {:?}", file.error());
    assert_eq!(
        file.printf(&format!(", {}!", "hello")),
        8,
        "gzprintf err: {:?}",
        file.error()
    );
    file.seek(1, 1); // add one zero byte
    file.close();

    let mut file = GzFile::open(&fname, "rb").expect("gzopen error");
    let mut uncompr = vec![0u8; uncompr_len];
    uncompr[..8].copy_from_slice(b"garbage\0");
    assert_eq!(
        file.read(&mut uncompr),
        len,
        "gzread err: {:?}",
        file.error()
    );
    assert_eq!(cstr(&uncompr), cstr(HELLO));

    let pos = file.seek(-8, 1);
    assert!(
        pos == 6 && file.tell() == pos,
        "gzseek error, pos={}, gztell={}",
        pos,
        file.tell()
    );
    assert_eq!(file.getc(), b' ' as i32, "gzgetc error");
    assert_eq!(file.ungetc(b' ' as i32), b' ' as i32, "gzungetc error");

    let n = file.gets(&mut uncompr);
    assert!(n.is_some(), "gzgets err after gzseek: {:?}", file.error());
    // C: strlen(uncompr) != 7 -- the string is " hello!" followed by the file's trailing zero byte
    assert_eq!(
        cstr(&uncompr).len(),
        7,
        "gzgets err after gzseek: {:?}",
        file.error()
    );
    assert_eq!(cstr(&uncompr), &cstr(HELLO)[6..]);
    file.close();
    let _ = std::fs::remove_file(&fname);
}

// ===========================================================================
// Test deflate() with small buffers
fn deflate_small(compr_len: usize) -> Vec<u8> {
    let mut compr = vec![0u8; compr_len];
    let len = HELLO.len();
    let mut c = Deflater::new(
        Z_DEFAULT_COMPRESSION,
        Z_DEFLATED,
        MAX_WBITS,
        DEF_MEM_LEVEL,
        Z_DEFAULT_STRATEGY,
    )
    .expect("deflateInit");
    let (mut ipos, mut opos) = (0usize, 0usize);
    while c.total_in() != len as u64 && c.total_out() < compr_len as u64 {
        // force small buffers
        let (err, ci, co) = c.deflate(
            &HELLO[ipos..ipos + 1],
            &mut compr[opos..opos + 1],
            Z_NO_FLUSH,
        );
        assert_eq!(err, Z_OK, "deflate");
        ipos += ci;
        opos += co;
    }
    // Finish the stream, still forcing small buffers:
    loop {
        let (err, _, co) = c.deflate(&[], &mut compr[opos..opos + 1], Z_FINISH);
        opos += co;
        if err == Z_STREAM_END {
            break;
        }
        assert_eq!(err, Z_OK, "deflate");
    }
    assert_eq!(c.end(), Z_OK, "deflateEnd");
    compr
}

#[test]
fn test_deflate() {
    let compr = deflate_small(60000);
    assert_eq!(compr[0], 0x78);
}

// ===========================================================================
// Test inflate() with small buffers
#[test]
fn test_inflate() {
    let compr = deflate_small(60000);
    let compr_len = compr.len();
    let uncompr_len = 20000usize;
    let mut uncompr = vec![0u8; uncompr_len];
    uncompr[..8].copy_from_slice(b"garbage\0");
    let mut d = Inflater::new(MAX_WBITS).expect("inflateInit");
    let (mut ipos, mut opos) = (0usize, 0usize);
    while d.total_out() < uncompr_len as u64 && d.total_in() < compr_len as u64 {
        // force small buffers
        let (err, ci, co) = d.inflate(
            &compr[ipos..ipos + 1],
            &mut uncompr[opos..opos + 1],
            Z_NO_FLUSH,
        );
        ipos += ci;
        opos += co;
        if err == Z_STREAM_END {
            break;
        }
        assert_eq!(err, Z_OK, "inflate");
    }
    assert_eq!(d.end(), Z_OK, "inflateEnd");
    assert_eq!(cstr(&uncompr), cstr(HELLO), "bad inflate");
}

// ===========================================================================
// Test deflate() with large buffers and dynamic change of compression level
fn large_deflate(compr: &mut Vec<u8>, uncompr: &[u8]) {
    let uncompr_len = uncompr.len();
    let compr_len = compr.len();
    let mut c = Deflater::new(
        Z_BEST_SPEED,
        Z_DEFLATED,
        MAX_WBITS,
        DEF_MEM_LEVEL,
        Z_DEFAULT_STRATEGY,
    )
    .expect("deflateInit");
    let mut opos = 0usize;
    // At this point, uncompr is still mostly zeroes, so it should compress very well:
    let (err, ci, co) = c.deflate(uncompr, &mut compr[opos..compr_len], Z_NO_FLUSH);
    assert_eq!(err, Z_OK, "deflate");
    assert_eq!(ci, uncompr_len, "deflate not greedy");
    opos += co;

    // Feed in already compressed data and switch to no compression:
    let (r, _, co) = c.params(
        Z_NO_COMPRESSION,
        Z_DEFAULT_STRATEGY,
        &[],
        &mut compr[opos..compr_len],
    );
    assert_eq!(r, Z_OK);
    opos += co;
    // C: next_in = compr (the start of the output buffer), avail_in = uncomprLen/2 -- the input aliases the output
    // buffer, so it is copied first
    let input: Vec<u8> = compr[..uncompr_len / 2].to_vec();
    let (err, _, co) = c.deflate(&input, &mut compr[opos..compr_len], Z_NO_FLUSH);
    assert_eq!(err, Z_OK, "deflate");
    opos += co;

    // Switch back to compressing mode:
    let (r, _, co) = c.params(
        Z_BEST_COMPRESSION,
        Z_FILTERED,
        &[],
        &mut compr[opos..compr_len],
    );
    assert_eq!(r, Z_OK);
    opos += co;
    let (err, _, co) = c.deflate(uncompr, &mut compr[opos..compr_len], Z_NO_FLUSH);
    assert_eq!(err, Z_OK, "deflate");
    opos += co;

    let (err, _, co) = c.deflate(&[], &mut compr[opos..compr_len], Z_FINISH);
    assert_eq!(err, Z_STREAM_END, "deflate should report Z_STREAM_END");
    opos += co;
    assert_eq!(c.end(), Z_OK, "deflateEnd");
    compr.truncate(opos);
}

#[test]
fn test_large_deflate_and_inflate() {
    let uncompr_len = 20000usize;
    let compr_len = 3 * uncompr_len;
    let mut compr = vec![0u8; compr_len];
    let uncompr = vec![0u8; uncompr_len];
    large_deflate(&mut compr, &uncompr);

    // test_large_inflate
    let mut d = Inflater::new(MAX_WBITS).expect("inflateInit");
    let mut ipos = 0usize;
    let mut out = vec![0u8; uncompr_len];
    loop {
        let (err, ci, _) = d.inflate(&compr[ipos..], &mut out, Z_NO_FLUSH); // discard the output
        ipos += ci;
        if err == Z_STREAM_END {
            break;
        }
        assert_eq!(err, Z_OK, "large inflate");
    }
    assert_eq!(d.end(), Z_OK);
    // the second field of total_out is checked before end() in the C; recompute through a second run
    let mut d = Inflater::new(MAX_WBITS).unwrap();
    let mut ipos = 0usize;
    loop {
        let (err, ci, _) = d.inflate(&compr[ipos..], &mut out, Z_NO_FLUSH);
        ipos += ci;
        if err == Z_STREAM_END {
            break;
        }
        assert_eq!(err, Z_OK);
    }
    assert_eq!(
        d.total_out(),
        (2 * uncompr_len + uncompr_len / 2) as u64,
        "bad large inflate"
    );
}

// ===========================================================================
// Test deflate() with full flush; then inflateSync()
fn flush_stream() -> Vec<u8> {
    let mut compr = vec![0u8; 60000];
    let len = HELLO.len();
    let mut c = Deflater::new(
        Z_DEFAULT_COMPRESSION,
        Z_DEFLATED,
        MAX_WBITS,
        DEF_MEM_LEVEL,
        Z_DEFAULT_STRATEGY,
    )
    .expect("deflateInit");
    let (err, ci, co) = c.deflate(&HELLO[..3], &mut compr, Z_FULL_FLUSH);
    assert_eq!(err, Z_OK, "deflate");
    assert_eq!(ci, 3);
    let mut opos = co;
    compr[3] = compr[3].wrapping_add(1); // force an error in first compressed block
    let (err, _, co) = c.deflate(&HELLO[3..len], &mut compr[opos..], Z_FINISH);
    opos += co;
    if err != Z_STREAM_END {
        assert_eq!(err, Z_OK, "deflate");
    }
    assert_eq!(c.end(), Z_OK, "deflateEnd");
    compr.truncate(opos);
    compr
}

#[test]
fn test_flush_and_sync() {
    let compr = flush_stream();
    let compr_len = compr.len();
    let uncompr_len = 20000usize;
    let mut uncompr = vec![0u8; uncompr_len];
    uncompr[..8].copy_from_slice(b"garbage\0");

    let mut d = Inflater::new(MAX_WBITS).expect("inflateInit");
    // just read the zlib header
    let (err, ci, mut co) = d.inflate(&compr[..2], &mut uncompr, Z_NO_FLUSH);
    assert_eq!(err, Z_OK, "inflate");
    assert_eq!(ci, 2);
    let mut ipos = 2usize;
    // read all compressed data but skip the damaged part
    let (err, used) = d.sync(&compr[ipos..compr_len]);
    assert_eq!(err, Z_OK, "inflateSync");
    ipos += used;
    let (err, _, co2) = d.inflate(&compr[ipos..compr_len], &mut uncompr[co..], Z_FINISH);
    co += co2;
    assert_eq!(err, Z_STREAM_END, "inflate should report Z_STREAM_END");
    let _ = co;
    assert_eq!(d.end(), Z_OK, "inflateEnd");
    let s = String::from_utf8_lossy(cstr(&uncompr)).into_owned();
    assert_eq!(format!("hel{}", s), "hello, hello!");
}

// ===========================================================================
// Test deflate() with preset dictionary, and inflate() with it
#[test]
fn test_dict_deflate_and_inflate() {
    let mut compr = vec![0u8; 60000];
    let mut c = Deflater::new(
        Z_BEST_COMPRESSION,
        Z_DEFLATED,
        MAX_WBITS,
        DEF_MEM_LEVEL,
        Z_DEFAULT_STRATEGY,
    )
    .expect("deflateInit");
    assert_eq!(c.set_dictionary(DICTIONARY), Z_OK, "deflateSetDictionary");
    let dict_id = c.adler();
    let (err, _, co) = c.deflate(HELLO, &mut compr, Z_FINISH);
    assert_eq!(err, Z_STREAM_END, "deflate should report Z_STREAM_END");
    assert_eq!(c.end(), Z_OK, "deflateEnd");
    compr.truncate(co);

    let mut uncompr = vec![0u8; 20000];
    uncompr[..8].copy_from_slice(b"garbage\0");
    let mut d = Inflater::new(MAX_WBITS).expect("inflateInit");
    let (mut ipos, mut opos) = (0usize, 0usize);
    loop {
        let (mut err, ci, co) = d.inflate(&compr[ipos..], &mut uncompr[opos..], Z_NO_FLUSH);
        ipos += ci;
        opos += co;
        if err == Z_STREAM_END {
            break;
        }
        if err == Z_NEED_DICT {
            assert_eq!(d.adler(), dict_id, "unexpected dictionary");
            err = d.set_dictionary(DICTIONARY);
        }
        assert_eq!(err, Z_OK, "inflate with dict");
    }
    assert_eq!(d.end(), Z_OK, "inflateEnd");
    assert_eq!(cstr(&uncompr), cstr(HELLO), "bad inflate with dict");
}

// main(): version / compile flags banner
#[test]
fn test_version() {
    assert_eq!(zlib_version(), "1.3.1");
    assert_eq!(zlib_compile_flags(), 0xa9);
}
