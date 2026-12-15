// Rust port of zlib 1.3.1 test/infcover.c (Copyright (C) 2011, 2016 Mark Adler; zlib licence): inflate with full code
// coverage. The C test's memory-tracking allocator (mem_setup/mem_limit/mem_done) has no Rust counterpart: the
// Z_MEM_ERROR assertions that depend on an induced allocation failure, the leak check and the NULL / wrong-version
// parameter checks (impossible in the typed Rust API) are omitted; every other assertion is ported, including the
// direct inflate_table() calls (cover_trees) and the inflateBack state-mucking trick (cover_back).
use rs_zlib::inftrees::{inflate_table, Code, CodeType, ENOUGH_DISTS};
use rs_zlib::*;

/// C: h2b. Decode a hexadecimal string: hex digits can be adjacent (two in a row write a byte) or delimited by any
/// non-hex character; a single hex digit followed by a delimiter writes a byte.
fn h2b(hex: &str) -> Vec<u8> {
    let mut v = Vec::new();
    let mut val: u32 = 1;
    let mut it = hex.bytes();
    loop {
        let c = it.next(); // None = the terminating null
        let ch = c.unwrap_or(0);
        if ch.is_ascii_digit() {
            val = (val << 4) + (ch - b'0') as u32;
        } else if (b'A'..=b'F').contains(&ch) {
            val = (val << 4) + (ch - b'A') as u32 + 10;
        } else if (b'a'..=b'f').contains(&ch) {
            val = (val << 4) + (ch - b'a') as u32 + 10;
        } else if val != 1 && val < 32 {
            // one digit followed by delimiter
            val += 240; // make it look like two digits
        }
        if val > 255 {
            // have two digits
            v.push((val & 0xff) as u8); // save the decoded byte
            val = 1; // start over
        }
        if c.is_none() {
            break;
        }
    }
    v
}

/// C: inf(). Generic inflate() run: `hex` the input data, `step` how much input to feed per call (0 = all), `win`
/// the windowBits, `len` the size of the output buffer, `err` the code expected from the first inflate() call.
fn inf(hex: &str, what: &str, step: u32, win: i32, len: usize, err: i32) {
    let mut err = err;
    let mut strm = match Inflater::new(win) {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut out = vec![0u8; len];
    if win == 47 {
        let head = GzHeader {
            extra: Some(Vec::new()),
            extra_max: len as u32,
            name: Some(Vec::new()),
            name_max: len as u32,
            comment: Some(Vec::new()),
            comm_max: len as u32,
            ..Default::default()
        };
        assert_eq!(strm.get_header(head), Z_OK, "{}", what);
    }
    let input = h2b(hex);
    let mut have = input.len() as u32;
    let mut step = step;
    if step == 0 || step > have {
        step = have;
    }
    let mut avail_in = step;
    have -= step;
    let mut pos = 0usize;
    loop {
        let (mut ret, ci, _co) = strm.inflate(
            &input[pos..pos + avail_in as usize],
            &mut out[..],
            Z_NO_FLUSH,
        );
        pos += ci;
        avail_in -= ci as u32;
        assert!(err == 9 || ret == err, "{}: ret {} err {}", what, ret, err);
        if ret != Z_OK && ret != Z_BUF_ERROR && ret != Z_NEED_DICT {
            break;
        }
        if ret == Z_NEED_DICT {
            ret = strm.set_dictionary(&input[..1]);
            assert_eq!(ret, Z_DATA_ERROR, "{}", what);
            // (C: Z_MEM_ERROR with a 1-byte allocation limit, not applicable)
            ret = strm.set_dictionary(&out[..0]);
            assert_eq!(ret, Z_OK, "{}", what);
            let (ret, ci, _) = strm.inflate(
                &input[pos..pos + avail_in as usize],
                &mut out[..],
                Z_NO_FLUSH,
            );
            pos += ci;
            avail_in -= ci as u32;
            assert_eq!(ret, Z_BUF_ERROR, "{}", what);
        }
        let copy = strm.copy().expect("inflateCopy");
        assert_eq!(copy.end(), Z_OK);
        err = 9; // don't care next time around
        have += avail_in;
        avail_in = if step > have { have } else { step };
        have -= avail_in;
        if avail_in == 0 {
            break;
        }
    }
    assert_eq!(strm.reset2(-8), Z_OK, "{}", what);
    assert_eq!(strm.end(), Z_OK, "{}", what);
}

/// cover all of the lines in inflate.c up to inflate()
#[test]
fn cover_support() {
    let mut strm = Inflater::new(MAX_WBITS).unwrap();
    assert_eq!(strm.prime(5, 31), Z_OK);
    assert_eq!(strm.prime(-1, 0), Z_OK);
    assert_eq!(strm.set_dictionary(&[]), Z_STREAM_ERROR);
    assert_eq!(strm.end(), Z_OK);

    inf("63 0", "force window allocation", 0, -15, 1, Z_OK);
    inf("63 18 5", "force window replacement", 0, -8, 259, Z_OK);
    inf(
        "63 18 68 30 d0 0 0",
        "force split window update",
        4,
        -8,
        259,
        Z_OK,
    );
    inf("3 0", "use fixed blocks", 0, -15, 1, Z_STREAM_END);
    inf("", "bad window size", 0, 1, 0, Z_STREAM_ERROR);

    let strm = Inflater::new(MAX_WBITS).unwrap();
    assert_eq!(strm.end(), Z_OK);
}

/// cover all inflate() header and trailer cases and code after inflate()
#[test]
fn cover_wrap() {
    inf("1f 8b 0 0", "bad gzip method", 0, 31, 0, Z_DATA_ERROR);
    inf("1f 8b 8 80", "bad gzip flags", 0, 31, 0, Z_DATA_ERROR);
    inf("77 85", "bad zlib method", 0, 15, 0, Z_DATA_ERROR);
    inf("8 99", "set window size from header", 0, 0, 0, Z_OK);
    inf("78 9c", "bad zlib window size", 0, 8, 0, Z_DATA_ERROR);
    inf(
        "78 9c 63 0 0 0 1 0 1",
        "check adler32",
        0,
        15,
        1,
        Z_STREAM_END,
    );
    inf(
        "1f 8b 8 1e 0 0 0 0 0 0 1 0 0 0 0 0 0",
        "bad header crc",
        0,
        47,
        1,
        Z_DATA_ERROR,
    );
    inf(
        "1f 8b 8 2 0 0 0 0 0 0 1d 26 3 0 0 0 0 0 0 0 0 0",
        "check gzip length",
        0,
        47,
        0,
        Z_STREAM_END,
    );
    inf("78 90", "bad zlib header check", 0, 47, 0, Z_DATA_ERROR);
    inf("8 b8 0 0 0 1", "need dictionary", 0, 8, 0, Z_NEED_DICT);
    inf("78 9c 63 0", "compute adler32", 0, 15, 1, Z_OK);

    // C: the miscellaneous / forced-memory-error block (the Z_MEM_ERROR steps need an induced allocation failure)
    let mut strm = Inflater::new(-8).unwrap();
    let dict = [0u8; 257];
    assert_eq!(strm.set_dictionary(&dict), Z_OK);
    assert_eq!(strm.prime(16, 0), Z_OK);
    let (ret, _) = strm.sync(b"\x80\x00");
    assert_eq!(ret, Z_DATA_ERROR);
    let mut one = [0u8; 1];
    let (ret, _, _) = strm.inflate(&[], &mut one, Z_NO_FLUSH);
    assert_eq!(ret, Z_STREAM_ERROR);
    let (ret, _) = strm.sync(b"\0\0\xff\xff");
    assert_eq!(ret, Z_OK);
    let _ = strm.sync_point();
    assert_eq!(strm.undermine(1), Z_DATA_ERROR);
    let _ = strm.mark();
    assert_eq!(strm.end(), Z_OK);
}

/// cover inflateBack() up to common deflate data cases and after those
#[test]
fn cover_back() {
    assert_eq!(InflateBack::new(0).err(), Some(Z_STREAM_ERROR));
    assert_eq!(InflateBack::new(16).err(), Some(Z_STREAM_ERROR));
    assert_eq!(InflateBack::new(7).err(), Some(Z_STREAM_ERROR));

    let mut strm = InflateBack::new(15).unwrap();
    // C: pull(desc == NULL) returns 0 (no input beyond next_in); push(desc == NULL) returns 0
    let pull_null = |_: &mut &[u8]| 0u32;
    let r = strm.inflate_back(b"\x03\x00", pull_null, |_: &[u8]| 0);
    assert_eq!(r.ret, Z_STREAM_END);
    // force output error
    let input2: &[u8] = b"\x63\x00\x00";
    let r = strm.inflate_back(input2, pull_null, |_: &[u8]| 1);
    assert_eq!(r.ret, Z_BUF_ERROR);
    // force mode error by mucking with state: pull(desc != NULL) sets state->mode = SYNC and hands out one byte
    strm.force_sync_on_pull(true);
    static DAT: [u8; 4] = [0x63, 0, 2, 0];
    let mut next = 0usize;
    let leftover = &input2[input2.len() - r.avail_in as usize..];
    let r = strm.inflate_back(
        leftover,
        |slot: &mut &[u8]| {
            if next < DAT.len() {
                *slot = &DAT[next..next + 1];
                next += 1;
                1
            } else {
                0
            }
        },
        |_: &[u8]| 0,
    );
    assert_eq!(r.ret, Z_STREAM_ERROR);
    assert_eq!(strm.end(), Z_OK);

    let strm = InflateBack::new(15).unwrap();
    assert_eq!(strm.end(), Z_OK);
}

/// C: try(): a raw inflate of data in hexadecimal with both inflate and inflateBack
fn try_(hex: &str, id: &str, err: i32) -> i32 {
    let input = h2b(hex);
    let len = input.len();
    let size = len << 3;
    let mut out = vec![0u8; size];
    let mut ret;

    // first with inflate
    let mut strm = Inflater::new(if err < 0 { 47 } else { -15 }).unwrap();
    let mut pos = 0usize;
    loop {
        let (r, ci, co) = strm.inflate(&input[pos..], &mut out[..], Z_TREES);
        ret = r;
        pos += ci;
        assert!(ret != Z_STREAM_ERROR && ret != Z_MEM_ERROR, "{}", id);
        if ret == Z_DATA_ERROR || ret == Z_NEED_DICT {
            break;
        }
        let avail_in = len - pos;
        if !(avail_in != 0 || co == size) {
            break;
        }
    }
    if err != 0 {
        assert_eq!(ret, Z_DATA_ERROR, "{}", id);
        assert_eq!(strm.msg().as_deref(), Some(id));
    }
    strm.end();

    // then with inflateBack
    if err >= 0 {
        let mut back = InflateBack::new(15).unwrap();
        let r = back.inflate_back(&input, |_: &mut &[u8]| 0, |_: &[u8]| 0);
        ret = r.ret;
        assert_ne!(ret, Z_STREAM_ERROR, "{}", id);
        if err != 0 {
            assert_eq!(ret, Z_DATA_ERROR, "{}", id);
            assert_eq!(back.msg().as_deref(), Some(id));
        }
        back.end();
    }
    ret
}

/// cover deflate data cases in both inflate() and inflateBack()
#[test]
fn cover_inflate() {
    try_("0 0 0 0 0", "invalid stored block lengths", 1);
    try_("3 0", "fixed", 0);
    try_("6", "invalid block type", 1);
    try_("1 1 0 fe ff 0", "stored", 0);
    try_("fc 0 0", "too many length or distance symbols", 1);
    try_("4 0 fe ff", "invalid code lengths set", 1);
    try_("4 0 24 49 0", "invalid bit length repeat", 1);
    try_("4 0 24 e9 ff ff", "invalid bit length repeat", 1);
    try_("4 0 24 e9 ff 6d", "invalid code -- missing end-of-block", 1);
    try_(
        "4 80 49 92 24 49 92 24 71 ff ff 93 11 0",
        "invalid literal/lengths set",
        1,
    );
    try_(
        "4 80 49 92 24 49 92 24 f b4 ff ff c3 84",
        "invalid distances set",
        1,
    );
    try_(
        "4 c0 81 8 0 0 0 0 20 7f eb b 0 0",
        "invalid literal/length code",
        1,
    );
    try_("2 7e ff ff", "invalid distance code", 1);
    try_(
        "c c0 81 0 0 0 0 0 90 ff 6b 4 0",
        "invalid distance too far back",
        1,
    );

    // also trailer mismatch just in inflate()
    try_(
        "1f 8b 8 0 0 0 0 0 0 0 3 0 0 0 0 1",
        "incorrect data check",
        -1,
    );
    try_(
        "1f 8b 8 0 0 0 0 0 0 0 3 0 0 0 0 0 0 0 0 1",
        "incorrect length check",
        -1,
    );
    try_("5 c0 21 d 0 0 0 80 b0 fe 6d 2f 91 6c", "pull 17", 0);
    try_(
        "5 e0 81 91 24 cb b2 2c 49 e2 f 2e 8b 9a 47 56 9f fb fe ec d2 ff 1f",
        "long code",
        0,
    );
    try_("ed c0 1 1 0 0 0 40 20 ff 57 1b 42 2c 4f", "length extra", 0);
    try_(
        "ed cf c1 b1 2c 47 10 c4 30 fa 6f 35 1d 1 82 59 3d fb be 2e 2a fc f c",
        "long distance and extra",
        0,
    );
    try_(
        "ed c0 81 0 0 0 0 80 a0 fd a9 17 a9 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 6",
        "window end",
        0,
    );
    inf(
        "2 8 20 80 0 3 0",
        "inflate_fast TYPE return",
        0,
        -15,
        258,
        Z_STREAM_END,
    );
    inf("63 18 5 40 c 0", "window wrap", 3, -8, 300, Z_OK);
}

/// cover remaining lines in inftrees.c
#[test]
fn cover_trees() {
    // we need to call inflate_table() directly in order to manifest not-enough errors, since zlib insures that
    // enough is always enough
    let mut lens = [0u16; 16];
    let mut work = [0u16; 16];
    let mut table = vec![Code::default(); ENOUGH_DISTS as usize];
    for (bits, l) in lens.iter_mut().enumerate().take(15) {
        *l = (bits + 1) as u16;
    }
    lens[15] = 15;
    let mut next = 0usize;
    let mut bits = 15u32;
    let ret = inflate_table(
        CodeType::Dists,
        &lens,
        16,
        &mut table,
        &mut next,
        &mut bits,
        &mut work,
    );
    assert_eq!(ret, 1);
    next = 0;
    bits = 1;
    let ret = inflate_table(
        CodeType::Dists,
        &lens,
        16,
        &mut table,
        &mut next,
        &mut bits,
        &mut work,
    );
    assert_eq!(ret, 1);
}

/// cover remaining inffast.c decoding and window copying
#[test]
fn cover_fast() {
    inf(
        "e5 e0 81 ad 6d cb b2 2c c9 01 1e 59 63 ae 7d ee fb 4d fd b5 35 41 68 ff 7f 0f 0 0 0",
        "fast length extra bits",
        0,
        -8,
        258,
        Z_DATA_ERROR,
    );
    inf(
        "25 fd 81 b5 6d 59 b6 6a 49 ea af 35 6 34 eb 8c b9 f6 b9 1e ef 67 49 50 fe ff ff 3f 0 0",
        "fast distance extra bits",
        0,
        -8,
        258,
        Z_DATA_ERROR,
    );
    inf(
        "3 7e 0 0 0 0 0",
        "fast invalid distance code",
        0,
        -8,
        258,
        Z_DATA_ERROR,
    );
    inf(
        "1b 7 0 0 0 0 0",
        "fast invalid literal/length code",
        0,
        -8,
        258,
        Z_DATA_ERROR,
    );
    inf(
        "d c7 1 ae eb 38 c 4 41 a0 87 72 de df fb 1f b8 36 b1 38 5d ff ff 0",
        "fast 2nd level codes and too far back",
        0,
        -8,
        258,
        Z_DATA_ERROR,
    );
    inf(
        "63 18 5 8c 10 8 0 0 0 0",
        "very common case",
        0,
        -8,
        259,
        Z_OK,
    );
    inf(
        "63 60 60 18 c9 0 8 18 18 18 26 c0 28 0 29 0 0 0",
        "contiguous and wrap around window",
        6,
        -8,
        259,
        Z_OK,
    );
    inf(
        "63 0 3 0 0 0 0 0",
        "copy direct from output",
        0,
        -8,
        259,
        Z_STREAM_END,
    );
}
