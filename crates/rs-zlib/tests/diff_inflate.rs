// Differential tests of inflate / inflateBack and friends against the ORIGINAL C zlib 1.3.1: valid and corrupt
// inputs, every wrapper, chunked input, tiny output buffers, flush modes, dictionaries, gzip headers, sync / mark /
// prime / copy / reset2. Every response (return code, consumed / produced counts, output, total_in/out, adler,
// data_type, msg string) must be identical.
mod support;
use rs_zlib::*;
use support::*;

/// One-shot compression with rs-zlib (the streams only need to be valid; deflate itself is checked against C in
/// diff_deflate.rs).
fn make_stream(data: &[u8], level: i32, wbits: i32, strategy: i32, dict: Option<&[u8]>) -> Vec<u8> {
    let mut d = Deflater::new(level, 8, wbits, 8, strategy).unwrap();
    if let Some(dc) = dict {
        d.set_dictionary(dc);
    }
    let mut out = vec![0u8; data.len() * 2 + 1000];
    let (r, ci, co) = d.deflate(data, &mut out, Z_FINISH);
    assert_eq!((r, ci), (Z_STREAM_END, data.len()));
    out.truncate(co);
    out
}

fn mutate(rng: &mut Rng, s: &[u8]) -> (String, Vec<u8>) {
    let mut v = s.to_vec();
    if v.is_empty() {
        return ("empty".into(), v);
    }
    match rng.below(9) {
        0 => {
            let i = rng.below(v.len() as u64) as usize;
            v[i] ^= 1 << rng.below(8);
            (format!("flip bit at {i}"), v)
        }
        1 => {
            let n = 1 + rng.below(4);
            for _ in 0..n {
                let i = rng.below(v.len() as u64) as usize;
                v[i] = rng.next() as u8;
            }
            (format!("{n} random bytes"), v)
        }
        2 => {
            let n = rng.below(v.len() as u64) as usize;
            v.truncate(n);
            (format!("truncate to {n}"), v)
        }
        3 => {
            let n = 1 + rng.below(20) as usize;
            v.extend((0..n).map(|_| rng.next() as u8));
            (format!("append {n} garbage bytes"), v)
        }
        4 => {
            // damage the first bytes (header)
            let i = rng.below(v.len().min(12) as u64) as usize;
            v[i] = rng.next() as u8;
            (format!("header byte {i}"), v)
        }
        5 => {
            // damage the trailer
            let k = 1 + rng.below(8.min(v.len() as u64)) as usize;
            let i = v.len() - k;
            v[i] ^= 0x80;
            (format!("trailer byte -{k}"), v)
        }
        6 => {
            let n = 1 + rng.below(300) as usize;
            (
                "random stream".to_string(),
                (0..n).map(|_| rng.next() as u8).collect(),
            )
        }
        7 => {
            // remove a chunk in the middle
            let a = rng.below(v.len() as u64) as usize;
            let b = (a + 1 + rng.below(8) as usize).min(v.len());
            v.drain(a..b);
            (format!("remove {a}..{b}"), v)
        }
        _ => {
            let i = rng.below(v.len() as u64) as usize;
            let n = 1 + rng.below(6) as usize;
            for k in 0..n {
                if i + k < v.len() {
                    v[i + k] = !v[i + k];
                }
            }
            (format!("invert {n} bytes at {i}"), v)
        }
    }
}

const FLUSHES: [i32; 6] = [
    Z_NO_FLUSH,
    Z_NO_FLUSH,
    Z_SYNC_FLUSH,
    Z_FINISH,
    Z_BLOCK,
    Z_TREES,
];
const FLUSH_PLAIN: [i32; 2] = [Z_NO_FLUSH, Z_NO_FLUSH];

fn run_batches(label: &str, cases: Vec<(String, Vec<Op>)>) {
    for (b, chunk) in cases.chunks(40).enumerate() {
        let ops: Vec<Op> = chunk.iter().flat_map(|c| c.1.iter().cloned()).collect();
        let c = run_c(&ops);
        let rs = run_rs(&ops);
        let mut st = 0;
        for (name, o) in chunk {
            compare(
                &format!("{label} batch {b}: {name}"),
                o,
                &c[st..st + o.len()],
                &rs[st..st + o.len()],
            );
            st += o.len();
        }
    }
}

/// valid streams in all wrappers, decoded with matching and auto-detecting windowBits
#[test]
fn valid_streams() {
    let corpus = big_corpus();
    let mut rng = Rng(0x1ff1_0000_0000_0001);
    let mut cases = Vec::new();
    for n in 0..500 {
        let (name, data) = random_input(&mut rng, &corpus);
        let data = &data[..data.len().min(30000)];
        let (wb, iwb) = match rng.below(6) {
            0 => (15, 15),
            1 => (-15, -15),
            2 => (31, 31),
            3 => (15, 47),
            4 => (31, 47),
            _ => (15 - rng.below(7) as i32, 0),
        };
        let level = rng.below(10) as i32;
        let strategy = rng.below(5) as i32;
        let stream = make_stream(data, level, wb, strategy, None);
        let mut p = Planner::new();
        let slot = 0u8;
        p.push(Op::new(IINIT, slot, &[iwb as i64], &[]));
        let mut want_hdr = false;
        if rng.below(5) == 0 && (iwb == 31 || iwb == 47) {
            want_hdr = p.push(Op::new(IGETHEADER, slot, &[64, 64, 64], &[])).ret == 0;
        }
        plan_inflate(&mut p, slot, &stream, &mut rng, None, &FLUSHES);
        if want_hdr {
            p.push(Op::new(IHDRDUMP, slot, &[], &[]));
        }
        p.push(Op::new(IMARK, slot, &[], &[]));
        p.push(Op::new(ICODES, slot, &[], &[]));
        p.push(Op::new(ISYNCPT, slot, &[], &[]));
        p.push(Op::new(IGETDICT, slot, &[], &[]));
        p.push(Op::new(IEND, slot, &[], &[]));
        cases.push((
            format!(
                "#{n} {name} len {} level {level} wbits {wb}/{iwb}",
                data.len()
            ),
            p.ops,
        ));
    }
    run_batches("valid", cases);
}

/// the same streams, damaged in many ways
#[test]
fn corrupt_streams() {
    let corpus = big_corpus();
    let mut rng = Rng(0xbad0_0000_0000_0002);
    let mut cases = Vec::new();
    for n in 0..1500 {
        let (name, data) = random_input(&mut rng, &corpus);
        let data = &data[..data.len().min(12000)];
        let (wb, iwb) = match rng.below(5) {
            0 => (15, 15),
            1 => (-15, -15),
            2 => (31, 31),
            3 => (15, 47),
            _ => (31, 47),
        };
        let stream = make_stream(data, rng.below(10) as i32, wb, rng.below(5) as i32, None);
        let (how, bad) = mutate(&mut rng, &stream);
        let mut p = Planner::new();
        p.push(Op::new(IINIT, 0, &[iwb as i64], &[]));
        let mut want_hdr = false;
        if rng.below(4) == 0 && (iwb == 31 || iwb == 47) {
            want_hdr = p.push(Op::new(IGETHEADER, 0, &[8, 8, 8], &[])).ret == 0;
        }
        plan_inflate(&mut p, 0, &bad, &mut rng, None, &FLUSHES);
        if want_hdr {
            p.push(Op::new(IHDRDUMP, 0, &[], &[]));
        }
        p.push(Op::new(IMARK, 0, &[], &[]));
        p.push(Op::new(ICODES, 0, &[], &[]));
        if rng.below(3) == 0 {
            // inflateSync over the damaged stream
            p.push(Op::new(ISYNC, 0, &[], &bad));
            p.push(Op::new(IEND, 0, &[], &[]));
        } else {
            p.push(Op::new(IEND, 0, &[], &[]));
        }
        cases.push((format!("#{n} {name} {how} wbits {iwb}"), p.ops));
    }
    run_batches("corrupt", cases);
}

/// raw random bytes as input under every windowBits
#[test]
fn random_garbage_all_wbits() {
    let mut rng = Rng(0x9a2b_0000_0000_0003);
    let mut cases = Vec::new();
    for n in 0..600 {
        let len = 1 + rng.below(400) as usize;
        let mut data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        match n % 4 {
            0 => {
                data[0] = 0x78; // plausible zlib header start
                if len > 1 {
                    data[1] = [0x01, 0x5e, 0x9c, 0xda][rng.below(4) as usize];
                }
            }
            1 => {
                data[0] = 0x1f;
                if len > 1 {
                    data[1] = 0x8b;
                }
                if len > 2 {
                    data[2] = 8;
                }
            }
            _ => {}
        }
        let iwb = [15i64, -15, 31, 47, 0, 8, -8, 9, 16, 32, 63][rng.below(11) as usize];
        let mut p = Planner::new();
        let r = p.push(Op::new(IINIT, 0, &[iwb], &[]));
        if r.ret == 0 {
            plan_inflate(&mut p, 0, &data, &mut rng, Some(b"dictionary"), &FLUSHES);
            p.push(Op::new(IEND, 0, &[], &[]));
        }
        cases.push((format!("#{n} garbage len {len} wbits {iwb}"), p.ops));
    }
    run_batches("garbage", cases);
}

/// preset dictionaries: right, wrong, missing, set too early
#[test]
fn dictionaries() {
    let corpus = big_corpus();
    let mut rng = Rng(0xd1c7_0000_0000_0004);
    let mut cases = Vec::new();
    for n in 0..300 {
        let (name, data) = random_input(&mut rng, &corpus);
        let data = &data[..data.len().min(10000)];
        let dl = 1 + rng.below(5000) as usize;
        let dict: Vec<u8> = (0..dl)
            .map(|i| corpus[3].1[(i * 7) % corpus[3].1.len()])
            .collect();
        let raw = rng.below(3) == 0;
        let wb = if raw { -15 } else { 15 };
        let stream = make_stream(data, 1 + rng.below(9) as i32, wb, 0, Some(&dict));
        let mut p = Planner::new();
        p.push(Op::new(IINIT, 0, &[if raw { -15 } else { 15 }], &[]));
        if raw {
            // raw streams: the dictionary has to be set before inflating
            p.push(Op::new(
                ISETDICT,
                0,
                &[],
                if rng.below(4) == 0 {
                    &dict[..dl / 2]
                } else {
                    &dict
                },
            ));
        } else if rng.below(5) == 0 {
            p.push(Op::new(ISETDICT, 0, &[], &dict)); // too early for a zlib stream: Z_STREAM_ERROR
        }
        let use_dict: Option<&[u8]> = match rng.below(4) {
            0 => None,
            1 => Some(b"wrong dictionary"),
            _ => Some(&dict),
        };
        plan_inflate(&mut p, 0, &stream, &mut rng, use_dict, &FLUSH_PLAIN);
        p.push(Op::new(IGETDICT, 0, &[], &[]));
        p.push(Op::new(IEND, 0, &[], &[]));
        cases.push((format!("#{n} {name} dict {dl} raw {raw}"), p.ops));
    }
    run_batches("dict", cases);
}

/// gzip header collection with various buffer limits, including damaged headers
#[test]
fn gzip_header_collection() {
    let corpus = corpus();
    let data = &corpus[3].1[..3000];
    let mut rng = Rng(0x6e4d_0000_0000_0005);
    let mut cases = Vec::new();
    for n in 0..400 {
        // build a gzip stream with a full header by hand: flags text/hcrc/extra/name/comment
        let flg = rng.below(32) as u8 & 0x1f;
        let mut s = vec![
            0x1f,
            0x8b,
            8,
            flg,
            1,
            2,
            3,
            4,
            rng.below(3) as u8,
            rng.below(256) as u8,
        ];
        if flg & 4 != 0 {
            let n = rng.below(30) as usize;
            s.extend_from_slice(&(n as u16).to_le_bytes());
            s.extend((0..n).map(|_| rng.next() as u8));
        }
        for bit in [8u8, 16] {
            if flg & bit != 0 {
                let n = rng.below(30) as usize;
                s.extend((0..n).map(|_| 1 + rng.below(250) as u8));
                s.push(0);
            }
        }
        if flg & 2 != 0 {
            s.extend_from_slice(&[rng.next() as u8, rng.next() as u8]);
        }
        let mut body = make_stream(data, 6, -15, 0, None);
        s.append(&mut body);
        s.extend_from_slice(&crc32(0, data).to_le_bytes());
        s.extend_from_slice(&(data.len() as u32).to_le_bytes());
        if rng.below(4) == 0 {
            s = mutate(&mut rng, &s).1;
        }
        let mut p = Planner::new();
        p.push(Op::new(
            IINIT,
            0,
            &[[31i64, 47][rng.below(2) as usize]],
            &[],
        ));
        let mut want_hdr = false;
        if rng.below(6) != 0 {
            want_hdr =
                p.push(Op::new(
                    IGETHEADER,
                    0,
                    &[
                        rng.below(40) as i64,
                        rng.below(40) as i64,
                        rng.below(40) as i64,
                    ],
                    &[],
                ))
                .ret == 0;
        }
        plan_inflate(&mut p, 0, &s, &mut rng, None, &FLUSH_PLAIN);
        if want_hdr {
            p.push(Op::new(IHDRDUMP, 0, &[], &[]));
        }
        p.push(Op::new(IEND, 0, &[], &[]));
        cases.push((format!("#{n} flg {flg:#x}"), p.ops));
    }
    run_batches("gzhdr", cases);
}

/// inflateSync / inflateMark / inflatePrime / inflateCopy / inflateReset / inflateReset2 / inflateValidate /
/// inflateGetDictionary / inflateCodesUsed / inflateSyncPoint / inflateUndermine in random orders
#[test]
fn operation_sequences() {
    let corpus = big_corpus();
    let mut rng = Rng(0x0e71_0000_0000_0006);
    let mut cases = Vec::new();
    for n in 0..400 {
        let (name, data) = random_input(&mut rng, &corpus);
        let data = &data[..data.len().min(8000)];
        let wb = [15, -15, 31][rng.below(3) as usize];
        // a sync-flushed multi-segment stream so that inflateSync has something to find
        let mut d = Deflater::new(6, 8, wb, 8, 0).unwrap();
        let mut stream = Vec::new();
        let mut off = 0;
        while off < data.len() {
            let n = (1 + rng.below(1500) as usize).min(data.len() - off);
            let mut out = vec![0u8; n * 2 + 100];
            let last = off + n == data.len();
            let (_, _, co) = d.deflate(
                &data[off..off + n],
                &mut out,
                if last { Z_FINISH } else { Z_SYNC_FLUSH },
            );
            stream.extend_from_slice(&out[..co]);
            off += n;
        }
        if data.is_empty() {
            let mut out = vec![0u8; 100];
            let (_, _, co) = d.deflate(&[], &mut out, Z_FINISH);
            stream.extend_from_slice(&out[..co]);
        }
        let mut p = Planner::new();
        p.push(Op::new(IINIT, 0, &[wb as i64], &[]));
        let mut copies = Vec::new();
        for _ in 0..(2 + rng.below(8)) {
            match rng.below(12) {
                0 => {
                    p.push(Op::new(
                        IPRIME,
                        0,
                        &[rng.below(20) as i64 - 2, rng.below(70000) as i64],
                        &[],
                    ));
                }
                1 => {
                    let cut = rng.below(stream.len() as u64 + 1) as usize;
                    p.push(Op::new(ISYNC, 0, &[], &stream[cut..]));
                }
                2 => {
                    p.push(Op::new(IMARK, 0, &[], &[]));
                    p.push(Op::new(ICODES, 0, &[], &[]));
                    p.push(Op::new(ISYNCPT, 0, &[], &[]));
                }
                3 => {
                    p.push(Op::new(IRESET, 0, &[], &[]));
                }
                4 => {
                    p.push(Op::new(
                        IRESET2,
                        0,
                        &[[15i64, -15, 31, 47, 0, 9, -9, 16][rng.below(8) as usize]],
                        &[],
                    ));
                }
                5 => {
                    p.push(Op::new(IVALIDATE, 0, &[rng.below(2) as i64], &[]));
                }
                6 => {
                    p.push(Op::new(IGETDICT, 0, &[], &[]));
                }
                7 => {
                    p.push(Op::new(IUNDERMINE, 0, &[rng.below(2) as i64], &[]));
                }
                8 => {
                    let dst = 8 + copies.len() as u8;
                    if dst < 16 {
                        let r = p.push(Op::new(ICOPY, 0, &[dst as i64], &[]));
                        if r.ret == 0 {
                            copies.push(dst);
                        }
                    }
                }
                9 => {
                    if let Some(&c) = copies.last() {
                        plan_inflate(&mut p, c, &stream, &mut rng, None, &FLUSHES);
                    }
                }
                _ => plan_inflate(&mut p, 0, &stream, &mut rng, None, &FLUSHES),
            }
        }
        for c in copies {
            p.push(Op::new(IEND, c, &[], &[]));
        }
        p.push(Op::new(IEND, 0, &[], &[]));
        cases.push((format!("#{n} {name} wbits {wb}"), p.ops));
    }
    run_batches("inflate ops", cases);
}

/// inflateBack: valid and corrupt raw deflate streams, chunked input
#[test]
fn inflate_back() {
    let corpus = big_corpus();
    let mut rng = Rng(0xbac4_0000_0000_0007);
    let mut cases = Vec::new();
    for n in 0..500 {
        let (name, data) = random_input(&mut rng, &corpus);
        let data = &data[..data.len().min(20000)];
        let stream = make_stream(data, rng.below(10) as i32, -15, rng.below(5) as i32, None);
        let (how, s) = if rng.below(2) == 0 {
            ("valid".to_string(), stream)
        } else {
            mutate(&mut rng, &stream)
        };
        let wb = [15i64, 15, 15, 12, 9, 8, 7, 16][rng.below(8) as usize];
        let chunk = [0i64, 1, 3, 100, 4096][rng.below(5) as usize];
        cases.push((
            format!("#{n} {name} {how} wbits {wb} chunk {chunk}"),
            vec![Op::new(INFBACK, 0, &[wb, chunk], &s)],
        ));
    }
    run_batches("infback", cases);
}

/// compress2 / uncompress2 / compressBound over levels and edge sizes, including too-small destinations and
/// corrupt streams
#[test]
fn one_shot_functions() {
    let corpus = big_corpus();
    let mut rng = Rng(0x0235_0000_0000_0008);
    let mut cases = Vec::new();
    for n in 0..600 {
        let (name, data) = random_input(&mut rng, &corpus);
        let data = &data[..data.len().min(40000)];
        let level = rng.below(12) as i64 - 2; // includes invalid levels
        let bound = compress_bound(data.len() as u64) as i64;
        let cap = match rng.below(4) {
            0 => bound,
            1 => bound + 100,
            2 => (data.len() as i64) / 3,
            _ => rng.below(40) as i64,
        };
        let mut ops = vec![
            Op::new(COMPRESS2, 0, &[level, cap], data),
            Op::new(COMPRESSBOUND, 0, &[data.len() as i64], &[]),
        ];
        let stream = make_stream(data, 6, 15, 0, None);
        let bad = if rng.below(2) == 0 {
            stream.clone()
        } else {
            mutate(&mut rng, &stream).1
        };
        for dcap in [data.len() as i64, data.len() as i64 / 2, 0, 1 << 20] {
            ops.push(Op::new(UNCOMPRESS2, 0, &[dcap], &bad));
        }
        cases.push((format!("#{n} {name} level {level} cap {cap}"), ops));
    }
    run_batches("oneshot", cases);
    // compressBound over a spread of sizes, deflateBound for a spread of parameters
    let mut ops = Vec::new();
    for sz in (0..300).chain([
        1000,
        4095,
        4096,
        65535,
        65536,
        1 << 20,
        (1 << 32) - 1,
        1 << 32,
        1 << 40,
    ]) {
        ops.push(Op::new(COMPRESSBOUND, 0, &[sz], &[]));
    }
    for (level, wb, mem, strat) in [
        (6, 15, 8, 0),
        (0, 15, 8, 0),
        (9, 31, 9, 1),
        (1, -15, 1, 3),
        (6, 15, 8, 4),
        (6, 12, 4, 0),
        (6, 9, 1, 0),
    ] {
        ops.push(Op::new(DINIT, 1, &[level, 8, wb, mem, strat], &[]));
        for sz in [0i64, 1, 100, 65535, 1 << 20, 1 << 30] {
            ops.push(Op::new(DBOUND, 1, &[sz], &[]));
        }
        ops.push(Op::new(DEND, 1, &[], &[]));
    }
    assert_same("bounds", &ops);
}
