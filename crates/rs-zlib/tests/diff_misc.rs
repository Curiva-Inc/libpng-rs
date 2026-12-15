// Differential tests against the ORIGINAL C zlib 1.3.1 of the checksums, the combine functions, zError /
// zlibVersion / zlibCompileFlags and the whole gz* file API (write and read scripts, compared response by response,
// and the files written by both are compared byte for byte).
mod support;
use rs_zlib::*;
use std::path::PathBuf;
use support::*;

fn tmpdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn checksums_all_lengths_and_seeds() {
    let mut rng = Rng(0xc4c3_0000_0000_0001);
    let big: Vec<u8> = (0..300_000).map(|_| rng.next() as u8).collect();
    let mut ops = Vec::new();
    let init_vals = [
        0u64,
        1,
        0xffff_ffff,
        0x1234_5678,
        0xdead_beef,
        0x8000_0000,
        0xffff,
        0x0001_0000,
    ];
    // every length 0..=1100 (covers every tail of the 8 byte, 16 byte, 5*8 braid and 5552 block loops)
    for len in 0..=1100usize {
        let start = rng.below(64) as usize;
        let seed = init_vals[len % init_vals.len()];
        ops.push(Op::new(CRC32, 0, &[seed as i64], &big[start..start + len]));
        ops.push(Op::new(
            ADLER32,
            0,
            &[seed as i64],
            &big[start..start + len],
        ));
        ops.push(Op::new(
            CRC32_Z,
            0,
            &[seed as i64],
            &big[start..start + len],
        ));
        ops.push(Op::new(
            ADLER32_Z,
            0,
            &[seed as i64],
            &big[start..start + len],
        ));
    }
    // large buffers and the 5552 / 65521 boundaries
    for len in [
        5551usize,
        5552,
        5553,
        5552 * 2,
        5552 * 3 + 17,
        65520,
        65521,
        65522,
        100_000,
        299_999,
        300_000,
    ] {
        for seed in init_vals {
            ops.push(Op::new(CRC32, 0, &[seed as i64], &big[..len]));
            ops.push(Op::new(ADLER32, 0, &[seed as i64], &big[..len]));
        }
    }
    // all 0xff bytes: the adler32 sum overflow edge
    let ff = vec![0xffu8; 20000];
    for len in [1usize, 5551, 5552, 5553, 20000] {
        ops.push(Op::new(ADLER32, 0, &[1], &ff[..len]));
        ops.push(Op::new(ADLER32, 0, &[0xffff_ffff], &ff[..len]));
    }
    for chunk in ops.chunks(2000) {
        assert_same("checksums", chunk);
    }
}

#[test]
fn combine_functions() {
    let mut rng = Rng(0xc0b1_0000_0000_0002);
    let data: Vec<u8> = (0..70_000).map(|_| rng.next() as u8).collect();
    let mut ops = Vec::new();
    for case in 0..1500 {
        let l1 = rng.below(5000) as usize;
        let l2 = if case % 10 == 0 {
            rng.below(60000) as usize
        } else {
            rng.below(3000) as usize
        };
        let (a, b) = (&data[..l1], &data[l1..l1 + l2]);
        let (c1, c2) = (crc32(0, a), crc32(0, b));
        let (a1, a2) = (adler32(1, a), adler32(1, b));
        ops.push(Op::new(
            CRC32_COMBINE,
            0,
            &[c1 as i64, c2 as i64, l2 as i64],
            &[],
        ));
        ops.push(Op::new(
            ADLER32_COMBINE,
            0,
            &[a1 as i64, a2 as i64, l2 as i64],
            &[],
        ));
        ops.push(Op::new(CRC32_COMBINE_GEN, 0, &[l2 as i64], &[]));
        // arbitrary (not real) checksums too
        ops.push(Op::new(
            CRC32_COMBINE,
            0,
            &[
                rng.next() as u32 as i64,
                rng.next() as u32 as i64,
                l2 as i64,
            ],
            &[],
        ));
        ops.push(Op::new(
            ADLER32_COMBINE,
            0,
            &[
                rng.next() as u32 as i64,
                rng.next() as u32 as i64,
                l2 as i64,
            ],
            &[],
        ));
    }
    for len in [
        0i64,
        1,
        2,
        3,
        4,
        7,
        8,
        9,
        31,
        32,
        33,
        1 << 10,
        1 << 20,
        (1 << 31) - 1,
        1 << 31,
        (1 << 32) + 5,
        1 << 40,
        1 << 62,
    ] {
        ops.push(Op::new(CRC32_COMBINE_GEN, 0, &[len], &[]));
        ops.push(Op::new(
            CRC32_COMBINE,
            0,
            &[0x1234_5678, 0x9abc_def0, len],
            &[],
        ));
        ops.push(Op::new(
            ADLER32_COMBINE,
            0,
            &[0x0123_4567, 0x89ab_cdef, len],
            &[],
        ));
    }
    for len in [-1i64, -100, i64::MIN] {
        ops.push(Op::new(
            ADLER32_COMBINE,
            0,
            &[0x0123_4567, 0x89ab_cdef, len],
            &[],
        ));
    }
    for case in 0..300 {
        let n = rng.below(1 << 24);
        let c = crc32(0, &data[..(n % 1000) as usize]);
        let _ = case;
        ops.push(Op::new(CRC32_COMBINE_GEN, 0, &[n as i64], &[]));
        let op_val = crc32_combine_gen(n as i64);
        ops.push(Op::new(
            CRC32_COMBINE_OP,
            0,
            &[c as i64, rng.next() as u32 as i64, op_val as i64],
            &[],
        ));
    }
    for chunk in ops.chunks(1500) {
        assert_same("combine", chunk);
    }
}

#[test]
fn version_flags_and_errors() {
    let mut ops = vec![Op::new(FLAGS, 0, &[], &[])];
    for e in -7..=2 {
        ops.push(Op::new(ZERROR, 0, &[e], &[]));
    }
    assert_same("flags and errors", &ops);
    // outside -7..=2 the C reads out of bounds (undefined); the Rust function must just not panic
    for e in [-8, 3, 100, -100, i32::MAX, i32::MIN] {
        assert_eq!(z_error(e), "");
    }
}

// ---------------------------------------------------------------------------------------------------- gz*

fn open_op(slot: u8, path: &std::path::Path, mode: &str) -> Op {
    let mut b = path.to_str().unwrap().as_bytes().to_vec();
    b.push(0);
    b.extend_from_slice(mode.as_bytes());
    b.push(0);
    Op::new(GZOPEN, slot, &[], &b)
}

/// A random gz write script on `slot` (already opened).
fn write_script(rng: &mut Rng, slot: u8, corpus: &[(String, Vec<u8>)], ops: &mut Vec<Op>) {
    for _ in 0..(3 + rng.below(14)) {
        let (_, data) = random_input(rng, corpus);
        let data = &data[..data.len().min(30000)];
        match rng.below(12) {
            0 => ops.push(Op::new(GZPUTC, slot, &[rng.below(256) as i64], &[])),
            1 => {
                let s: Vec<u8> = (0..rng.below(80))
                    .map(|_| 32 + rng.below(90) as u8)
                    .collect();
                ops.push(Op::new(GZPUTS, slot, &[], &s));
            }
            2 => {
                let s: Vec<u8> = (0..rng.below(8000))
                    .map(|_| 32 + rng.below(90) as u8)
                    .collect();
                ops.push(Op::new(GZPRINTF, slot, &[], &s));
            }
            3 => ops.push(Op::new(
                GZFLUSH,
                slot,
                &[[0i64, 1, 2, 3, 4, 5][rng.below(6) as usize]],
                &[],
            )),
            4 => ops.push(Op::new(
                GZSETPARAMS,
                slot,
                &[rng.below(11) as i64 - 1, rng.below(5) as i64],
                &[],
            )),
            5 => ops.push(Op::new(GZTELL, slot, &[], &[])),
            6 => ops.push(Op::new(GZOFFSET, slot, &[], &[])),
            7 => {
                let size = 1 + rng.below(8) as usize;
                ops.push(Op::new(
                    GZFWRITE,
                    slot,
                    &[size as i64, (data.len() / size) as i64],
                    data,
                ));
            }
            _ => ops.push(Op::new(GZWRITE, slot, &[], data)),
        }
    }
}

#[test]
fn gz_write_scripts() {
    let corpus = big_corpus();
    let dir = tmpdir("gzw");
    let mut rng = Rng(0x6a20_0000_0000_0003);
    let modes = [
        "wb", "wb9", "wb1", "wb6f", "wbh", "wbR", "wbF", "wb0", "w", "wb4F", "ab", "wb3 ", "wxb",
        "wb9",
    ];
    for case in 0..160 {
        let mode = modes[rng.below(modes.len() as u64) as usize];
        let (pc, pr) = (
            dir.join(format!("c{case}.gz")),
            dir.join(format!("r{case}.gz")),
        );
        let mut body = Vec::new();
        if rng.below(10) == 0 {
            body.push(Op::new(
                GZBUFFER,
                0,
                &[[0i64, 1, 8, 100, 65536, 1 << 20][rng.below(6) as usize]],
                &[],
            ));
        }
        write_script(&mut rng, 0, &corpus, &mut body);
        body.push(Op::new(GZCLOSE, 0, &[], &[]));
        let mk = |p: &PathBuf| {
            let mut v = vec![open_op(0, p, mode)];
            v.extend(body.iter().cloned());
            v
        };
        // "ab" appends: start both from the same existing file
        if mode == "ab" {
            let seed: Vec<u8> = corpus[3].1[..2000].to_vec();
            let _ = std::fs::write(&pc, &seed);
            let _ = std::fs::write(&pr, &seed);
        }
        let (oc, orr) = (mk(&pc), mk(&pr));
        let c = run_c(&oc);
        let rs = run_rs(&orr);
        compare(&format!("gz write case {case} mode {mode}"), &oc, &c, &rs);
        let (fc, fr) = (
            std::fs::read(&pc).unwrap_or_default(),
            std::fs::read(&pr).unwrap_or_default(),
        );
        assert_eq!(
            fc.len(),
            fr.len(),
            "case {case} mode {mode}: written file size"
        );
        assert!(fc == fr, "case {case} mode {mode}: written file differs");
    }
}

/// source files for the read scripts: valid gz of several kinds, concatenated members, junk, damage, plain files
fn read_sources(dir: &std::path::Path) -> Vec<(String, PathBuf)> {
    let corpus = big_corpus();
    let mut rng = Rng(0x5ead_0000_0000_0004);
    let mut v = Vec::new();
    let mut add = |name: &str, bytes: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        v.push((name.to_string(), p));
    };
    let gz = |data: &[u8], level: i32| -> Vec<u8> {
        let mut d = Deflater::new(level, 8, 31, 8, 0).unwrap();
        let mut out = vec![0u8; data.len() * 2 + 100];
        let (_, _, co) = d.deflate(data, &mut out, Z_FINISH);
        out.truncate(co);
        out
    };
    let text = &corpus[3].1;
    let rnd = &corpus[4].1;
    add("text.gz", &gz(&text[..20000], 6));
    add("random.gz", &gz(&rnd[..9000], 1));
    add("empty.gz", &gz(&[], 6));
    add("big.gz", &gz(&corpus[2].1, 9));
    let mut multi = gz(&text[..3000], 6);
    multi.extend(gz(&text[3000..9000], 9));
    multi.extend(gz(&[], 6));
    multi.extend(gz(&rnd[..500], 0));
    add("multi.gz", &multi);
    let mut junk = gz(&text[..4000], 6);
    junk.extend_from_slice(b"trailing junk that is not gzip");
    add("junk.gz", &junk);
    let mut trunc = gz(&text[..20000], 6);
    trunc.truncate(trunc.len() / 2);
    add("trunc.gz", &trunc);
    let mut flip = gz(&text[..20000], 6);
    let n = flip.len() / 3;
    flip[n] ^= 0x10;
    add("flip.gz", &flip);
    let mut crc = gz(&text[..5000], 6);
    let n = crc.len();
    crc[n - 6] ^= 1;
    add("badcrc.gz", &crc);
    add("plain.txt", &text[..30000]);
    add("plain_empty", &[]);
    add("plain_random", &rnd[..7000]);
    add("one_byte", b"x");
    add("magic_only", &[0x1f, 0x8b]);
    add("magic_junk", &[0x1f, 0x8b, 8, 0, 0, 0]);
    let mut g = gz(&text[..100], 6);
    g[3] = 0x1e; // header flags: ftext excluded, extra/name/comment/hcrc on a stream that has none
    add("badflags.gz", &g);
    let mut raw = Vec::new();
    for _ in 0..3 {
        raw.extend(gz(&text[(rng.below(1000)) as usize..][..2500], 6));
    }
    add("three.gz", &raw);
    v
}

fn read_script(rng: &mut Rng, ops: &mut Vec<Op>) {
    for _ in 0..(4 + rng.below(16)) {
        match rng.below(16) {
            0 => ops.push(Op::new(GZGETC, 0, &[], &[])),
            1 => ops.push(Op::new(GZUNGETC, 0, &[rng.below(300) as i64 - 20], &[])),
            2 => ops.push(Op::new(GZGETS, 0, &[rng.below(200) as i64 - 3], &[])),
            3 => ops.push(Op::new(
                GZSEEK,
                0,
                &[
                    rng.below(40000) as i64 - 5000,
                    [0i64, 1][rng.below(2) as usize],
                ],
                &[],
            )),
            4 => ops.push(Op::new(GZSEEK, 0, &[rng.below(300) as i64, 2], &[])),
            5 => ops.push(Op::new(GZTELL, 0, &[], &[])),
            6 => ops.push(Op::new(GZOFFSET, 0, &[], &[])),
            7 => ops.push(Op::new(GZEOF, 0, &[], &[])),
            8 => ops.push(Op::new(GZDIRECT, 0, &[], &[])),
            9 => ops.push(Op::new(GZREWIND, 0, &[], &[])),
            10 => ops.push(Op::new(GZCLEARERR, 0, &[], &[])),
            11 => ops.push(Op::new(
                GZFREAD,
                0,
                &[1 + rng.below(7) as i64, rng.below(2000) as i64],
                &[],
            )),
            12 => ops.push(Op::new(
                GZBUFFER,
                0,
                &[[0i64, 2, 100, 8192][rng.below(4) as usize]],
                &[],
            )),
            _ => ops.push(Op::new(
                GZREAD,
                0,
                &[[0i64, 1, 7, 100, 4096, 70000][rng.below(6) as usize]],
                &[],
            )),
        }
    }
}

#[test]
fn gz_read_scripts() {
    let dir = tmpdir("gzr");
    let sources = read_sources(&dir);
    let mut rng = Rng(0x6a21_0000_0000_0005);
    for case in 0..500 {
        let (name, path) = &sources[rng.below(sources.len() as u64) as usize];
        let mut ops = vec![open_op(0, path, "rb")];
        if rng.below(8) == 0 {
            ops.push(Op::new(
                GZBUFFER,
                0,
                &[[1i64, 5, 64, 1 << 16][rng.below(4) as usize]],
                &[],
            ));
        }
        read_script(&mut rng, &mut ops);
        // drain to the end
        for _ in 0..4 {
            ops.push(Op::new(GZREAD, 0, &[100000], &[]));
        }
        ops.push(if rng.below(2) == 0 {
            Op::new(GZCLOSE_R, 0, &[], &[])
        } else {
            Op::new(GZCLOSE, 0, &[], &[])
        });
        assert_same(&format!("gz read case {case} source {name}"), &ops);
    }
    // missing file, empty path, bad modes
    for mode in ["rb", "wb", "r+", "", "xyz", "rw"] {
        let p = dir.join("does_not_exist/nofile.gz");
        assert_same("gz open failure", &[open_op(0, &p, mode)]);
    }
}

#[test]
fn gz_read_write_mix() {
    // gzdirect / gzseek on write streams, gzread on a write handle, gzwrite on a read handle
    let dir = tmpdir("gzm");
    let corpus = corpus();
    let p = dir.join("m.gz");
    let ops = vec![
        open_op(0, &p, "wb"),
        Op::new(GZREAD, 0, &[10], &[]),
        Op::new(GZWRITE, 0, &[], &corpus[3].1[..1000]),
        Op::new(GZSEEK, 0, &[500, 1], &[]),
        Op::new(GZSEEK, 0, &[-5, 1], &[]),
        Op::new(GZTELL, 0, &[], &[]),
        Op::new(GZDIRECT, 0, &[], &[]),
        Op::new(GZGETC, 0, &[], &[]),
        Op::new(GZEOF, 0, &[], &[]),
        Op::new(GZCLOSE, 0, &[], &[]),
    ];
    let p2 = dir.join("m2.gz");
    let ops2: Vec<Op> = ops
        .iter()
        .map(|o| {
            if o.code == GZOPEN {
                open_op(0, &p2, "wb")
            } else {
                o.clone()
            }
        })
        .collect();
    let c = run_c(&ops);
    let rs = run_rs(&ops2);
    compare("gz misuse", &ops, &c, &rs);
    assert_eq!(std::fs::read(&p).unwrap(), std::fs::read(&p2).unwrap());
    let src = dir.join("r.gz");
    std::fs::write(&src, std::fs::read(&p).unwrap()).unwrap();
    let ops = vec![
        open_op(0, &src, "rb"),
        Op::new(GZWRITE, 0, &[], b"abc"),
        Op::new(GZPUTC, 0, &[65], &[]),
        Op::new(GZFLUSH, 0, &[2], &[]),
        Op::new(GZSETPARAMS, 0, &[1, 0], &[]),
        Op::new(GZREAD, 0, &[50], &[]),
        Op::new(GZCLOSE, 0, &[], &[]),
    ];
    assert_same("gz misuse 2", &ops);
}
