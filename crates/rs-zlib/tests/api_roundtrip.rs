//! Self-contained tests of the public API: compress with the port, decompress with the port, check the result.
//!
//! These need no C oracle and no test data, so they run in a bare `cargo test -p rs-zlib --test api_roundtrip`.
//! They do not show exactness with the C library (that is the job of the `diff_*` tests); they show that the
//! entry points work together and that damaged input gives an error code instead of a panic.

use rs_zlib::*;

/// Text-like, binary-like, repetitive, random and empty inputs.
fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    let mut state = 0x9e37_79b9u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let text = "It was the best of times, it was the worst of times, it was the age of wisdom. "
        .repeat(300);
    let random: Vec<u8> = (0..70_000).map(|_| next() as u8).collect();
    let mixed: Vec<u8> = (0..120_000u32)
        .map(|i| {
            if i % 1000 < 700 {
                (i / 7) as u8
            } else {
                next() as u8
            }
        })
        .collect();
    vec![
        ("empty", vec![]),
        ("one byte", vec![42]),
        ("zeros", vec![0; 100_000]),
        ("text", text.into_bytes()),
        ("random", random),
        ("mixed", mixed),
    ]
}

/// Compresses `data` in one stream, handing the compressor `step` input bytes and `step` bytes of output space at
/// a time.
fn deflate_all(d: &mut Deflater, data: &[u8], step: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; step];
    let mut pos = 0;
    let before = d.total_in(); // a preset dictionary counts as input, as in C
    loop {
        let end = (pos + step).min(data.len());
        let flush = if end == data.len() {
            Z_FINISH
        } else {
            Z_NO_FLUSH
        };
        let (ret, used, produced) = d.deflate(&data[pos..end], &mut buf, flush);
        pos += used;
        out.extend_from_slice(&buf[..produced]);
        match ret {
            Z_STREAM_END => break,
            Z_OK | Z_BUF_ERROR => {}
            other => panic!("deflate returned {other}"),
        }
    }
    assert_eq!(d.total_in() - before, data.len() as u64);
    assert_eq!(d.total_out(), out.len() as u64);
    out
}

/// Decompresses one stream, `step` bytes of input and of output space at a time. `Err` carries zlib's code.
fn inflate_all(i: &mut Inflater, data: &[u8], step: usize) -> Result<Vec<u8>, i32> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; step];
    let mut pos = 0;
    loop {
        let end = (pos + step).min(data.len());
        let (ret, used, produced) = i.inflate(&data[pos..end], &mut buf, Z_NO_FLUSH);
        pos += used;
        out.extend_from_slice(&buf[..produced]);
        match ret {
            Z_STREAM_END => return Ok(out),
            Z_OK => {}
            // no progress possible: the input ran out before the end of the stream
            Z_BUF_ERROR if pos == data.len() => return Err(Z_BUF_ERROR),
            Z_BUF_ERROR => {}
            other => return Err(other),
        }
        assert!(out.len() < 10_000_000, "runaway output");
    }
}

#[test]
fn compress_uncompress_roundtrip_at_every_level() {
    for (name, data) in inputs() {
        let mut sizes = Vec::new();
        for level in [Z_DEFAULT_COMPRESSION, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9] {
            let bound = compress_bound(data.len() as u64) as usize;
            let mut dest = vec![0u8; bound];
            let (ret, len) = compress2(&mut dest, &data, level);
            assert_eq!(ret, Z_OK, "{name} level {level}");
            assert!(len <= bound);
            let (ret, back) = uncompress(&dest[..len], data.len());
            assert_eq!(ret, Z_OK, "{name} level {level}");
            assert_eq!(back, data, "{name} level {level}");
            sizes.push(len);
        }
        // level 0 stores: a little larger than the input; the others shrink compressible data
        assert!(sizes[1] > data.len(), "{name}");
        if name == "zeros" || name == "text" {
            assert!(
                sizes[10] * 20 < data.len(),
                "{name}: {} -> {}",
                data.len(),
                sizes[10]
            );
            assert!(
                sizes[10] <= sizes[2],
                "{name}: level 9 is not worse than level 1"
            );
        }
        // compress() is compress2() at the default level
        let mut dest = vec![0u8; compress_bound(data.len() as u64) as usize];
        let (ret, len) = compress(&mut dest, &data);
        assert_eq!((ret, len), (Z_OK, sizes[0]), "{name}");
    }
}

#[test]
fn output_buffer_too_small_is_reported() {
    let (_, data) = inputs().remove(3);
    let mut dest = vec![0u8; 10];
    assert_eq!(compress(&mut dest, &data).0, Z_BUF_ERROR);

    let mut dest = vec![0u8; compress_bound(data.len() as u64) as usize];
    let (_, len) = compress(&mut dest, &data);
    let (ret, out) = uncompress(&dest[..len], data.len() - 1);
    assert_eq!(ret, Z_BUF_ERROR);
    assert!(out.len() < data.len());
    let (ret, out, consumed) = uncompress2(&dest[..len], data.len() + 100);
    assert_eq!((ret, out.len(), consumed), (Z_OK, data.len(), len));
}

#[test]
fn streaming_roundtrip_in_every_wrapper_and_piece_size() {
    // windowBits selects the wrapper: 15 zlib, -15 raw deflate, 31 gzip
    for window_bits in [15, -15, 31, 9, -9] {
        for (name, data) in inputs() {
            for step in [1, 13, 4096, 1 << 20] {
                if step == 1 && data.len() > 80_000 {
                    continue; // keep the test quick
                }
                let mut d = Deflater::new(
                    6,
                    Z_DEFLATED,
                    window_bits,
                    DEF_MEM_LEVEL,
                    Z_DEFAULT_STRATEGY,
                )
                .expect("deflateInit2");
                let packed = deflate_all(&mut d, &data, step);
                match window_bits {
                    31 => assert_eq!(packed[..3], [0x1f, 0x8b, 8], "gzip magic"),
                    w if w > 0 => assert_eq!(
                        (packed[0] as u32 * 256 + packed[1] as u32) % 31,
                        0,
                        "zlib header"
                    ),
                    _ => {}
                }
                assert_eq!(d.end(), Z_OK);

                let mut i = Inflater::new(window_bits).expect("inflateInit2");
                let back = inflate_all(&mut i, &packed, step).unwrap_or_else(|e| {
                    panic!("{name} wbits {window_bits} step {step}: inflate returned {e}")
                });
                assert_eq!(back, data, "{name} wbits {window_bits} step {step}");
                assert_eq!(
                    (i.total_in(), i.total_out()),
                    (packed.len() as u64, data.len() as u64)
                );
                // the stream carries a check value of the uncompressed data (none for raw deflate)
                match window_bits {
                    31 => assert_eq!(i.adler(), crc32(0, &data) as u64),
                    w if w > 0 => assert_eq!(i.adler(), adler32(1, &data) as u64),
                    _ => {}
                }
                assert_eq!(i.end(), Z_OK);
            }
        }
    }

    // 15 + 32: the inflater detects zlib or gzip by itself
    let (_, data) = inputs().remove(3);
    for window_bits in [15, 31] {
        let mut d = Deflater::new(9, Z_DEFLATED, window_bits, 9, Z_DEFAULT_STRATEGY).unwrap();
        let packed = deflate_all(&mut d, &data, 1000);
        assert_eq!(
            inflate_all(&mut Inflater::new(47).unwrap(), &packed, 1000).unwrap(),
            data
        );
    }
}

#[test]
fn strategies_and_parameters() {
    let (_, data) = inputs().remove(5);
    for strategy in [
        Z_DEFAULT_STRATEGY,
        Z_FILTERED,
        Z_HUFFMAN_ONLY,
        Z_RLE,
        Z_FIXED,
    ] {
        for mem_level in [1, 8, 9] {
            let mut d = Deflater::new(6, Z_DEFLATED, 15, mem_level, strategy).unwrap();
            let packed = deflate_all(&mut d, &data, 5000);
            let back = inflate_all(&mut Inflater::new(15).unwrap(), &packed, 5000).unwrap();
            assert_eq!(back, data, "strategy {strategy} memLevel {mem_level}");
        }
    }
    // invalid parameters are refused
    assert_eq!(
        Deflater::new(10, Z_DEFLATED, 15, 8, 0).err(),
        Some(Z_STREAM_ERROR),
        "level 10"
    );
    assert_eq!(
        Deflater::new(6, 7, 15, 8, 0).err(),
        Some(Z_STREAM_ERROR),
        "method 7"
    );
    assert_eq!(
        Deflater::new(6, Z_DEFLATED, 16, 8, 0).err(),
        Some(Z_STREAM_ERROR),
        "windowBits 16"
    );
    assert_eq!(
        Deflater::new(6, Z_DEFLATED, 15, 10, 0).err(),
        Some(Z_STREAM_ERROR),
        "memLevel 10"
    );
    assert_eq!(
        Deflater::new(6, Z_DEFLATED, 15, 8, 5).err(),
        Some(Z_STREAM_ERROR),
        "strategy 5"
    );
    assert_eq!(Inflater::new(7).err(), Some(Z_STREAM_ERROR), "windowBits 7");
}

#[test]
fn sync_flush_makes_the_data_so_far_decodable() {
    let (_, data) = inputs().remove(3);
    let half = data.len() / 2;
    let mut d = Deflater::new(6, Z_DEFLATED, 15, 8, Z_DEFAULT_STRATEGY).unwrap();
    let mut buf = vec![0u8; d.bound(data.len() as u64) as usize + 16];
    let (ret, used, n1) = d.deflate(&data[..half], &mut buf, Z_SYNC_FLUSH);
    assert_eq!((ret, used), (Z_OK, half));
    // a sync flush ends on a byte boundary with an empty stored block
    assert_eq!(buf[n1 - 4..n1], [0, 0, 0xff, 0xff]);

    let mut i = Inflater::new(15).unwrap();
    let mut out = vec![0u8; data.len()];
    let (ret, used, got) = i.inflate(&buf[..n1], &mut out, Z_NO_FLUSH);
    assert_eq!((ret, used, got), (Z_OK, n1, half));
    assert_eq!(out[..half], data[..half]);

    let (ret, used, n2) = d.deflate(&data[half..], &mut buf[n1..], Z_FINISH);
    assert_eq!((ret, used), (Z_STREAM_END, data.len() - half));
    let (ret, _, got2) = i.inflate(&buf[n1..n1 + n2], &mut out[half..], Z_NO_FLUSH);
    assert_eq!((ret, got2), (Z_STREAM_END, data.len() - half));
    assert_eq!(out, data);
}

#[test]
fn preset_dictionary() {
    let dictionary = b"the quick brown fox jumps over the lazy dog";
    let data = b"the lazy dog jumps over the quick brown fox; the quick brown fox sleeps";
    let mut d = Deflater::new(9, Z_DEFLATED, 15, 8, Z_DEFAULT_STRATEGY).unwrap();
    assert_eq!(d.set_dictionary(dictionary), Z_OK);
    let with_dict = deflate_all(&mut d, data, 1 << 16);
    let mut d = Deflater::new(9, Z_DEFLATED, 15, 8, Z_DEFAULT_STRATEGY).unwrap();
    let without = deflate_all(&mut d, data, 1 << 16);
    assert!(
        with_dict.len() < without.len(),
        "{} vs {}",
        with_dict.len(),
        without.len()
    );

    // the inflater asks for the dictionary, and accepts only the right one
    let mut i = Inflater::new(15).unwrap();
    let mut out = vec![0u8; 200];
    let (ret, used, got) = i.inflate(&with_dict, &mut out, Z_NO_FLUSH);
    assert_eq!((ret, got), (Z_NEED_DICT, 0));
    assert_eq!(i.set_dictionary(b"some other dictionary"), Z_DATA_ERROR);
    assert_eq!(i.set_dictionary(dictionary), Z_OK);
    let (ret, _, got) = i.inflate(&with_dict[used..], &mut out, Z_NO_FLUSH);
    assert_eq!(ret, Z_STREAM_END);
    assert_eq!(&out[..got], data);

    // uncompress() has no way to supply one
    assert_eq!(uncompress(&with_dict, 200).0, Z_DATA_ERROR);
}

#[test]
fn checksums_match_known_values() {
    // the standard check values of both algorithms
    assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
    assert_eq!(adler32(1, b"123456789"), 0x091E_01DE);
    assert_eq!(crc32(0, b""), 0);
    assert_eq!(adler32(1, b""), 1);
    assert_eq!(adler32(1, b"Wikipedia"), 0x11E6_0398);
    // the `_z` forms with no buffer return the initial value
    assert_eq!((crc32_z(123, None), adler32_z(123, None)), (0, 1));

    for (name, data) in inputs() {
        // running checksums over pieces equal the checksum of the whole
        let (whole_crc, whole_adler) = (crc32(0, &data), adler32(1, &data));
        let (mut c, mut a) = (0, 1);
        for piece in data.chunks(777) {
            c = crc32(c, piece);
            a = adler32(a, piece);
        }
        assert_eq!((c, a), (whole_crc, whole_adler), "{name}");

        // and two checksums can be combined without the data
        let (left, right) = data.split_at(data.len() / 3);
        let len2 = right.len() as i64;
        assert_eq!(
            crc32_combine(crc32(0, left), crc32(0, right), len2),
            whole_crc,
            "{name}"
        );
        assert_eq!(
            crc32_combine_op(crc32(0, left), crc32(0, right), crc32_combine_gen(len2)),
            whole_crc
        );
        assert_eq!(
            adler32_combine(adler32(1, left), adler32(1, right), len2),
            whole_adler,
            "{name}"
        );
    }
    assert_eq!(get_crc_table()[1], 0x7707_3096);
}

#[test]
fn truncated_streams_are_errors() {
    let (_, data) = inputs().remove(5);
    let data = &data[..3000];
    for window_bits in [15, -15, 31] {
        let mut d = Deflater::new(6, Z_DEFLATED, window_bits, 8, Z_DEFAULT_STRATEGY).unwrap();
        let packed = deflate_all(&mut d, data, 1 << 16);
        for len in 0..packed.len() {
            let mut i = Inflater::new(window_bits).unwrap();
            match inflate_all(&mut i, &packed[..len], 256) {
                Err(code) => assert_eq!(code, Z_BUF_ERROR, "wbits {window_bits}, {len} bytes"),
                Ok(_) => panic!(
                    "wbits {window_bits}: {len} of {} bytes accepted",
                    packed.len()
                ),
            }
            // all of the input was looked at before giving up
            assert_eq!(i.total_in(), len as u64);
        }
        if window_bits == 15 {
            for len in 0..packed.len() {
                let (ret, out) = uncompress(&packed[..len], data.len());
                assert!(
                    ret == Z_BUF_ERROR || ret == Z_DATA_ERROR,
                    "{len} bytes: {ret}"
                );
                assert_eq!(out[..], data[..out.len()]);
            }
        }
    }
}

#[test]
fn bit_flips_and_garbage_are_errors_not_panics() {
    let (_, data) = inputs().remove(3);
    let data = &data[..2000];
    let mut dest = vec![0u8; compress_bound(data.len() as u64) as usize];
    let (_, len) = compress2(&mut dest, data, 9);
    let packed = &dest[..len];

    // A single-bit error in a zlib stream is caught by the format or by the Adler-32 at the end. The exception is
    // a flip that still decodes to the same bytes (this text repeats, so a changed match distance can point at
    // an identical copy): accepted, and harmless.
    let mut codes = std::collections::BTreeMap::new();
    for byte in 0..packed.len() {
        for bit in 0..8 {
            let mut bad = packed.to_vec();
            bad[byte] ^= 1 << bit;
            let (ret, out) = uncompress(&bad, data.len() * 2);
            if ret == Z_OK {
                assert_eq!(
                    out, data,
                    "byte {byte} bit {bit} changed the output silently"
                );
            }
            *codes.entry(ret).or_insert(0) += 1;
        }
    }
    assert!(
        codes
            .keys()
            .all(|c| [Z_OK, Z_DATA_ERROR, Z_BUF_ERROR].contains(c)),
        "{codes:?}"
    );
    let accepted = codes.get(&Z_OK).copied().unwrap_or(0);
    assert!(accepted * 50 < packed.len() * 8, "{codes:?}");
    assert!(codes[&Z_DATA_ERROR] > packed.len() * 4, "{codes:?}");

    // raw deflate has no checksum: a flip may decode to something else, but must never panic or run away
    let mut d = Deflater::new(6, Z_DEFLATED, -15, 8, Z_DEFAULT_STRATEGY).unwrap();
    let raw = deflate_all(&mut d, data, 1 << 16);
    let mut rejected = 0;
    for byte in 0..raw.len() {
        for bit in 0..8 {
            let mut bad = raw.clone();
            bad[byte] ^= 1 << bit;
            let mut i = Inflater::new(-15).unwrap();
            match inflate_all(&mut i, &bad, 512) {
                Ok(out) => assert!(
                    out.len() < 300_000,
                    "byte {byte} bit {bit}: {} bytes out",
                    out.len()
                ),
                Err(code) => {
                    assert!(code == Z_DATA_ERROR || code == Z_BUF_ERROR, "{code}");
                    if code == Z_DATA_ERROR {
                        assert!(i.msg().is_some(), "a data error comes with a message");
                    }
                    rejected += 1;
                }
            }
        }
    }
    assert!(rejected > 0);

    // arbitrary bytes
    let mut state = 0xdead_beefu32;
    for round in 0..3000 {
        let len = 1 + (round % 200);
        let junk: Vec<u8> = (0..len)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 24) as u8
            })
            .collect();
        assert_ne!(uncompress(&junk, 4096).0, Z_OK, "round {round}");
        for window_bits in [-15, 31, 47] {
            let mut i = Inflater::new(window_bits).unwrap();
            let _ = inflate_all(&mut i, &junk, 64);
        }
    }
    assert_eq!(uncompress(b"not a zlib stream", 100).0, Z_DATA_ERROR);
    assert_eq!(
        uncompress(&[], 100).0,
        Z_DATA_ERROR,
        "incomplete input is a data error for uncompress()"
    );
}

#[test]
fn gz_file_roundtrip() {
    let (_, data) = inputs().remove(5);
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("rs_zlib_api_roundtrip_{}.gz", std::process::id()));
    let name = path.to_str().unwrap();

    let mut gz = GzFile::open(name, "wb9").expect("gzopen for writing");
    for piece in data.chunks(10_000) {
        assert_eq!(gz.write(piece), piece.len() as i32);
    }
    assert_eq!(gz.close(), Z_OK);

    // the file is a gzip stream that the in-memory inflater reads too
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes[..2], [0x1f, 0x8b]);
    assert!(bytes.len() < data.len());
    assert_eq!(
        inflate_all(&mut Inflater::new(31).unwrap(), &bytes, 4096).unwrap(),
        data
    );

    let mut gz = GzFile::open(name, "rb").expect("gzopen for reading");
    let mut back = vec![0u8; data.len() + 10];
    let mut got = 0;
    loop {
        let n = gz.read(&mut back[got..]);
        assert!(n >= 0, "gzread: {:?}", gz.error());
        if n == 0 {
            break;
        }
        got += n as usize;
    }
    assert_eq!(&back[..got], &data[..]);
    assert_eq!(gz.eof(), 1);
    assert_eq!(gz.close(), Z_OK);

    // a truncated gzip file reads as far as it goes and then reports the problem
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    let mut gz = GzFile::open(name, "rb").unwrap();
    let mut total = 0usize;
    let failed = loop {
        let n = gz.read(&mut back);
        if n < 0 {
            break true;
        }
        if n == 0 {
            break false;
        }
        assert_eq!(back[..n as usize], data[total..total + n as usize]);
        total += n as usize;
    };
    assert!(total < data.len());
    assert!(
        failed || gz.error().1 != Z_OK || gz.close() == Z_BUF_ERROR,
        "truncation went unnoticed"
    );
    std::fs::remove_file(&path).unwrap();
    assert!(
        GzFile::open(name, "rb").is_none(),
        "a missing file cannot be opened"
    );
}

#[test]
fn version_strings() {
    assert_eq!(zlib_version(), "1.3.1");
    assert_eq!(z_error(Z_DATA_ERROR), "data error");
    assert_eq!(z_error(Z_BUF_ERROR), "buffer error");
}
