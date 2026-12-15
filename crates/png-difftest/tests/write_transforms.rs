//! Write-path differential tests, part 3: write transforms (invert, shift, pack, swap, filler, bgr, alpha handling,
//! user transform), png_write_png transform masks, flushing, png_write_chunk APIs, write status callback and the
//! png_struct level options. Bytes and trace (messages, user-transform and status callbacks, flush calls) must equal
//! the C original.

use png_difftest::cases::{op, Rng};
use png_difftest::write_gen::*;
use png_oracle::ops::*;
use png_oracle::*;
use rs_libpng::*;

/// Image with arbitrary (seeded noise / gradient mix) input bytes: for transforms the input layout differs from the
/// output (extra filler channel, one byte per packed sample, swapped bytes ...), so the row buffer is generously
/// sized and filled with noise; both libraries must treat it identically. Palette images get a full palette.
fn raw_case(ct: i32, bd: i32, w: u32, h: u32, seed: u64) -> WriteCase {
    let mut rng = Rng(seed | 1);
    for _ in 0..3 {
        rng.next();
    }
    let stride = w as usize * 8 + 8;
    let mut pix = vec![0u8; stride * h as usize];
    for (k, b) in pix.iter_mut().enumerate() {
        *b = if (k / stride) % 3 == 1 {
            (k % 251) as u8
        } else {
            rng.next() as u8
        };
    }
    let mut c = WriteCase {
        width: w,
        height: h,
        color_type: ct,
        bit_depth: bd,
        pix,
        row_stride: stride,
        ..Default::default()
    };
    if ct == 3 {
        let n = 1usize << bd.min(8);
        c.info_ops.push(plte_op(
            &(0..n * 3).map(|k| (k * 5 + 1) as u8).collect::<Vec<u8>>(),
        ));
    }
    c
}

fn place(c: &mut WriteCase, o: Vec<Op>, rng: &mut Rng) {
    match rng.below(3) {
        0 => c.png_ops.extend(o),
        1 => c.after_ops.extend(o),
        _ => {
            // transforms may also be set between png_write_info and the first row: same as after_ops
            c.after_ops.extend(o);
        }
    }
}

fn transforms() -> Vec<(String, Vec<Op>)> {
    let mut v: Vec<(String, Vec<Op>)> = Vec::new();
    let mut add = |n: &str, o: Vec<Op>| v.push((n.to_string(), o));
    add("none", vec![]);
    add("invert_mono", vec![op(OP_INVERT_MONO)]);
    add("pack", vec![op(OP_PACKING)]);
    add("packswap", vec![op(OP_PACKSWAP)]);
    add("pack+packswap", vec![op(OP_PACKING), op(OP_PACKSWAP)]);
    add("swap", vec![op(OP_SWAP)]);
    add("bgr", vec![op(OP_BGR)]);
    add("swap_alpha", vec![op(OP_SWAP_ALPHA)]);
    add("invert_alpha", vec![op(OP_INVERT_ALPHA)]);
    add(
        "invert_alpha+swap_alpha",
        vec![op(OP_INVERT_ALPHA), op(OP_SWAP_ALPHA)],
    );
    for val in [0i64, 0xab, 0xffff, 0x1_0000, -1] {
        for loc in [0i64, 1, 2, -1] {
            add(
                &format!("filler{val}@{loc}"),
                vec![op(OP_FILLER).ints(&[val, loc])],
            );
        }
    }
    for val in [0i64, 0x7f7f] {
        for loc in [0i64, 1] {
            add(
                &format!("add_alpha{val}@{loc}"),
                vec![op(OP_ADD_ALPHA).ints(&[val, loc])],
            );
        }
    }
    add("shift-1", vec![op(OP_SHIFT).ints(&[1, 1, 1, 1, 1])]);
    add("shift-3", vec![op(OP_SHIFT).ints(&[3, 3, 3, 3, 3])]);
    add("shift-5-4-3-2-1", vec![op(OP_SHIFT).ints(&[5, 4, 3, 2, 1])]);
    add("shift-0", vec![op(OP_SHIFT).ints(&[0, 0, 0, 0, 0])]);
    add(
        "shift-big",
        vec![op(OP_SHIFT).ints(&[200, 200, 200, 200, 200])],
    );
    add("shift-sbit", vec![op(OP_SHIFT).ints(&[0, 0, 0, 0, 0, 1])]);
    add("user-log", vec![op(OP_USER_TRANSFORM).ints(&[0, 0, 0, 0])]);
    add(
        "user-xor-5a",
        vec![op(OP_USER_TRANSFORM).ints(&[1, 0x5a, 0, 0])],
    );
    add(
        "user-xor-info",
        vec![op(OP_USER_TRANSFORM).ints(&[1, 0xff, 16, 4])],
    );
    add(
        "user-info-8-3",
        vec![op(OP_USER_TRANSFORM).ints(&[0, 0, 8, 3])],
    );
    add("status", vec![op(OP_STATUS_FN)]);
    add(
        "status+user",
        vec![
            op(OP_STATUS_FN),
            op(OP_USER_TRANSFORM).ints(&[1, 0x0f, 0, 0]),
        ],
    );
    add(
        "bgr+swap_alpha+invert_alpha",
        vec![op(OP_BGR), op(OP_SWAP_ALPHA), op(OP_INVERT_ALPHA)],
    );
    add(
        "filler+bgr",
        vec![op(OP_FILLER).ints(&[0x55, 1]), op(OP_BGR)],
    );
    add(
        "filler+swap",
        vec![op(OP_FILLER).ints(&[0x1234, 0]), op(OP_SWAP)],
    );
    add("pack+invert_mono", vec![op(OP_PACKING), op(OP_INVERT_MONO)]);
    add(
        "pack+shift",
        vec![op(OP_PACKING), op(OP_SHIFT).ints(&[1, 1, 1, 1, 1])],
    );
    add(
        "shift+invert_mono+swap",
        vec![
            op(OP_SHIFT).ints(&[2, 2, 2, 2, 2]),
            op(OP_INVERT_MONO),
            op(OP_SWAP),
        ],
    );
    add(
        "everything",
        vec![
            op(OP_PACKING),
            op(OP_PACKSWAP),
            op(OP_SWAP),
            op(OP_BGR),
            op(OP_INVERT_MONO),
            op(OP_INVERT_ALPHA),
            op(OP_SWAP_ALPHA),
            op(OP_SHIFT).ints(&[1, 1, 1, 1, 1]),
            op(OP_FILLER).ints(&[7, 1]),
            op(OP_STATUS_FN),
            op(OP_USER_TRANSFORM).ints(&[1, 3, 0, 0]),
        ],
    );
    v
}

#[test]
fn write_transforms_matrix() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0xa11c_e5ed_0001);
    for (ct, bd) in VALID_COMBOS {
        for (w, h) in [(7u32, 5u32), (33, 9)] {
            for (tn, ops) in transforms() {
                for il in [0, 1] {
                    // the full matrix for small images, a sample for the larger ones
                    if w > 7 && rng.below(2) == 0 {
                        continue;
                    }
                    let mut c = raw_case(ct, bd, w, h, rng.next());
                    c.interlace = il;
                    if tn.contains("sbit") {
                        c.info_ops.push(op(OP_SBIT).ints(&[1, 1, 1, 1, 1]));
                    }
                    place(&mut c, ops.clone(), &mut rng);
                    if il == 1 {
                        c.after_ops.push(op(OP_INTERLACE_HANDLING));
                    }
                    c.mode = [WM_ROWS, WM_IMAGE, WM_ROWS_BULK][rng.below(3) as usize];
                    c.arg = 3;
                    cases.push((format!("tr {tn} ct{ct}bd{bd} {w}x{h} il{il}"), c));
                }
            }
        }
    }
    run_write("write_transforms_matrix", cases, 25);
}

#[test]
fn write_transforms_random_combos() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x7777_1234);
    let tr = transforms();
    for n in 0..1500usize {
        let (ct, bd) = VALID_COMBOS[rng.below(15) as usize];
        let mut c = raw_case(
            ct,
            bd,
            1 + rng.below(20) as u32,
            1 + rng.below(12) as u32,
            rng.next(),
        );
        let mut names = vec![];
        let cnt = 1 + rng.below(4);
        for _ in 0..cnt {
            let (tn, ops) = &tr[rng.below(tr.len() as u64) as usize];
            names.push(tn.clone());
            place(&mut c, ops.clone(), &mut rng);
        }
        c.interlace = rng.below(2) as i32;
        if c.interlace == 1 {
            c.after_ops.push(op(OP_INTERLACE_HANDLING));
        }
        c.mode = [WM_ROWS, WM_IMAGE, WM_ROWS_BULK][rng.below(3) as usize];
        c.arg = 2;
        if rng.below(3) == 0 {
            c.png_ops.push(filter_op(F_ALL));
        }
        cases.push((format!("trrand{n} ct{ct}bd{bd} [{}]", names.join("+")), c));
    }
    run_write("write_transforms_random_combos", cases, 25);
}

#[test]
fn write_png_transform_masks() {
    // png_write_png with every combination of the supported PNG_TRANSFORM_* flags
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0xbead_beef);
    let flags = [
        PNG_TRANSFORM_INVERT_MONO,
        PNG_TRANSFORM_SHIFT,
        PNG_TRANSFORM_PACKING,
        PNG_TRANSFORM_PACKSWAP,
        PNG_TRANSFORM_SWAP_ENDIAN,
        PNG_TRANSFORM_INVERT_ALPHA,
        PNG_TRANSFORM_STRIP_FILLER_BEFORE,
        PNG_TRANSFORM_STRIP_FILLER_AFTER,
        PNG_TRANSFORM_BGR,
        PNG_TRANSFORM_SWAP_ALPHA,
        // read-only flags are ignored by png_write_png: make sure they stay ignored
        PNG_TRANSFORM_STRIP_16,
        PNG_TRANSFORM_EXPAND,
        PNG_TRANSFORM_GRAY_TO_RGB,
    ];
    for (ct, bd) in VALID_COMBOS {
        let mut masks: Vec<i32> = vec![0];
        masks.extend(flags);
        masks.push(flags.iter().fold(0, |a, b| a | b));
        for _ in 0..24 {
            masks.push(
                flags
                    .iter()
                    .filter(|_| rng.below(3) == 0)
                    .fold(0, |a, b| a | b),
            );
        }
        for m in masks {
            for il in [0, 1] {
                let mut c = raw_case(ct, bd, 9, 7, rng.next());
                c.interlace = il;
                c.mode = WM_PNG;
                c.arg = m as i64;
                if rng.below(2) == 0 {
                    c.info_ops
                        .push(op(OP_SBIT).ints(&[(bd / 2).max(1) as i64; 5]));
                }
                cases.push((format!("write_png ct{ct}bd{bd} il{il} t={m:x}"), c));
            }
        }
    }
    // png_write_png without rows
    let mut c = raw_case(2, 8, 4, 4, 1);
    c.mode = WM_PNG;
    cases.push(("write_png-basic".into(), c));
    run_write("write_png_transform_masks", cases, 20);
}

#[test]
fn write_flush_and_status() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x0f10_0001);
    for (ct, bd) in [(2, 8), (0, 1), (3, 8), (6, 16), (4, 8)] {
        for flush in [-5i64, -1, 0, 1, 2, 3, 7, 100, 1_000_000] {
            for il in [0, 1] {
                for after in [false, true] {
                    let s = synth(21, 17, ct, bd, 0, 0xc000 + flush as u64);
                    let mut c = s.case();
                    c.interlace = il;
                    let f = op(OP_SET_FLUSH).ints(&[flush]);
                    if after {
                        c.after_ops.push(f);
                    } else {
                        c.png_ops.push(f);
                    }
                    if il == 1 {
                        c.after_ops.push(op(OP_INTERLACE_HANDLING));
                    }
                    c.mode = [WM_ROWS, WM_ROWS_BULK][rng.below(2) as usize];
                    c.arg = 4;
                    if rng.below(2) == 0 {
                        c.after_ops.push(op(OP_STATUS_FN));
                    }
                    cases.push((
                        format!("set_flush{flush} ct{ct}bd{bd} il{il} after={after}"),
                        c,
                    ));
                }
            }
        }
        // png_write_flush at assorted times (after png_write_info, then after chosen row counts, at the end)
        for at in [1i64, 2, 5, 8, 17, 30] {
            let s = synth(21, 17, ct, bd, 1, 0xc100);
            let mut c = s.case();
            c.after_ops.push(op(OP_WRITE_FLUSH));
            c.row_ops.push(op(OP_WRITE_FLUSH).ints(&[at]));
            c.row_ops.push(op(OP_WRITE_FLUSH).ints(&[at + 1]));
            c.end_ops.push(op(OP_WRITE_FLUSH));
            cases.push((format!("write_flush at{at} ct{ct}bd{bd}"), c));
            let mut c = s.case();
            c.interlace = 1;
            c.after_ops.push(op(OP_INTERLACE_HANDLING));
            c.row_ops.push(op(OP_WRITE_FLUSH).ints(&[at * 3]));
            c.row_ops.push(op(OP_WRITE_FLUSH).ints(&[at * 5]));
            c.mode = WM_ROWS;
            cases.push((format!("write_flush-il at{at} ct{ct}bd{bd}"), c));
        }
        // flush before png_write_info / png_write_end omitted / NULL end info
        let s = synth(5, 5, ct, bd, 0, 0xc200);
        let mut c = s.case();
        c.png_ops.push(op(OP_WRITE_FLUSH));
        cases.push((format!("write_flush-before-info ct{ct}bd{bd}"), c));
        for flags in [
            WF_NO_END,
            WF_END_NULL,
            WF_INFO_AS_END,
            WF_NO_END | WF_END_NULL,
        ] {
            let mut c = s.case();
            c.flags = flags;
            c.after_ops.push(op(OP_STATUS_FN));
            c.after_ops.push(op(OP_SET_FLUSH).ints(&[2]));
            cases.push((format!("end-flags{flags} ct{ct}bd{bd}"), c));
        }
    }
    run_write("write_flush_and_status", cases, 90);
}

#[test]
fn write_chunk_api() {
    // png_write_chunk / png_write_chunk_start/_data/_end at various points of the stream
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x0c4a_0004);
    let big: Vec<u8> = (0..70_000u32).map(|k| (k * 31 + k / 7) as u8).collect();
    let datas: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("one", vec![0x42]),
        ("small", b"hello chunk data".to_vec()),
        ("mid", (0..3000u32).map(|k| k as u8).collect()),
        ("big", big),
    ];
    let names: [&[u8]; 8] = [
        b"teSt", b"TEST", b"tEXt", b"IDAT", b"IEND", b"abc", b"abcde", b"1234",
    ];
    let s = synth(11, 7, 2, 8, 1, 0xd000);
    for (dn, data) in &datas {
        for name in names {
            for phase in 0..4 {
                let mut c = s.case();
                let o = op(OP_WRITE_CHUNK).blob(name.to_vec()).blob(data.clone());
                match phase {
                    0 => c.png_ops.push(o),
                    1 => c.after_ops.push(o),
                    2 => c.row_ops.push({
                        let mut o = o;
                        o.i[0] = 3;
                        o
                    }),
                    _ => c.end_ops.push(o),
                }
                cases.push((
                    format!(
                        "write_chunk {} {dn} phase{phase}",
                        String::from_utf8_lossy(name)
                    ),
                    c,
                ));
            }
        }
        for piece in [1i64, 2, 7, 100, 4096, 100_000, 0, -1] {
            for phase in 0..3 {
                let mut c = s.case();
                let o = op(OP_WRITE_CHUNK_PIECES)
                    .ints(&[piece])
                    .blob(b"piEc".to_vec())
                    .blob(data.clone());
                match phase {
                    0 => c.after_ops.push(o),
                    1 => c.end_ops.push(o),
                    _ => c.png_ops.push(o),
                }
                cases.push((format!("write_chunk_pieces{piece} {dn} phase{phase}"), c));
            }
        }
    }
    // several chunks in a row, with interlace and with the IDAT compression buffer small
    for k in 0..200usize {
        let mut c = s.case();
        for j in 0..(1 + rng.below(5)) {
            let (_, d) = &datas[rng.below(4) as usize];
            c.after_ops.push(
                op(OP_WRITE_CHUNK)
                    .blob(format!("zz{}{}", (b'a' + (k % 26) as u8) as char, j).into_bytes())
                    .blob(d.clone()),
            );
        }
        if rng.below(2) == 0 {
            c.png_ops.push(bufsize(1 + rng.below(40) as i64));
        }
        cases.push((format!("write_chunk-multi{k}"), c));
    }
    run_write("write_chunk_api", cases, 60);
}

#[test]
fn write_struct_options() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x0b7_1011);
    let s = synth(9, 6, 3, 4, 0, 0xe000);
    let g = synth(9, 6, 0, 16, 0, 0xe001);
    for (src, sn) in [(&s, "pal"), (&g, "gray16")] {
        for opt in -1..=30i64 {
            for onoff in [0i64, 1, 2, 3, 4, -1] {
                let mut c = src.case();
                c.png_ops.push(op(OP_SET_OPTION).ints(&[opt, onoff]));
                cases.push((format!("set_option {opt} {onoff} {sn}"), c));
            }
        }
        for flags in [0i64, 1, 2, 4, 8, 0xff, -1, 0x7fff_ffff] {
            let mut c = src.case();
            c.png_ops.push(op(OP_PERMIT_MNG).ints(&[flags]));
            cases.push((format!("permit_mng {flags} {sn}"), c));
        }
        for sig in [-1i64, 0, 1, 2, 4, 7, 8, 9, 100] {
            let mut c = src.case();
            c.png_ops.push(op(OP_SIG_BYTES).ints(&[sig]));
            cases.push((format!("sig_bytes {sig} {sn}"), c));
            let mut c = src.case();
            c.after_ops.push(op(OP_SIG_BYTES).ints(&[sig]));
            cases.push((format!("sig_bytes-late {sig} {sn}"), c));
        }
        for (wl, hl) in [
            (0i64, 0i64),
            (1, 1),
            (8, 5),
            (9, 6),
            (10, 100),
            (100, 5),
            (4294967295, 4294967295),
        ] {
            let mut c = src.case();
            c.png_ops.push(op(OP_USER_LIMITS).ints(&[wl, hl]));
            cases.push((format!("user_limits {wl}x{hl} {sn}"), c));
        }
        for benign in [0i64, 1, 2, -1] {
            for badpal in [false, true] {
                let mut c = src.case();
                c.png_ops.push(op(OP_BENIGN_ERRORS).ints(&[benign]));
                if badpal {
                    // palette smaller than the indexes used: benign error vs warning
                    c.info_ops = vec![plte_op(&[1, 2, 3, 4, 5, 6])];
                }
                cases.push((format!("benign{benign} badpal={badpal} {sn}"), c));
            }
        }
        for chk in [0i64, 1, 2, -1] {
            let mut c = src.case();
            c.info_ops = vec![plte_op(&[1, 2, 3, 4, 5, 6])];
            c.png_ops.push(op(OP_CHECK_INVALID_INDEX).ints(&[chk]));
            cases.push((format!("check_invalid_index{chk} {sn}"), c));
        }
        for cs in [0i64, 1, 10, 1000, 4_000_000_000, -1] {
            let mut c = src.case();
            c.png_ops.push(op(OP_CHUNK_CACHE_MAX).ints(&[cs]));
            c.png_ops.push(op(OP_CHUNK_MALLOC_MAX).ints(&[cs]));
            cases.push((format!("chunk_limits {cs} {sn}"), c));
        }
        // read-side only calls on a write struct
        for crc in [0i64, 1, 2, 3, 4, 5] {
            let mut c = src.case();
            c.png_ops.push(op(OP_CRC_ACTION).ints(&[crc, crc]));
            cases.push((format!("crc_action {crc} {sn}"), c));
        }
    }
    // text compression parameter calls after png_write_info / during the image
    for _ in 0..200 {
        let mut c = s.case();
        c.png_ops
            .push(op(OP_TEXT_COMPRESSION_LEVEL).ints(&[rng.below(10) as i64]));
        c.png_ops
            .push(op(OP_TEXT_COMPRESSION_STRATEGY).ints(&[rng.below(5) as i64]));
        c.info_ops.push(text_op(
            1,
            "k",
            "some text to compress for the chunk",
            "",
            "",
        ));
        c.end_ops.push(text_op(
            1,
            "k2",
            &"more text to compress for the chunk".repeat(10),
            "",
            "",
        ));
        cases.push((format!("textopts{}", cases.len()), c));
    }
    run_write("write_struct_options", cases, 60);
}

#[test]
fn write_transforms_valid_combos() {
    // random combinations of transforms that are individually valid for the format (so most combinations complete
    // and the interplay of the transforms is compared, not the first rejected one)
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x5eed_7a11);
    let tr = transforms();
    let v = png_difftest::cases::oracle_variant();
    for (ct, bd) in VALID_COMBOS {
        let ok: Vec<&(String, Vec<Op>)> = tr
            .iter()
            .filter(|(n, ops)| {
                let mut c = raw_case(ct, bd, 7, 5, 99);
                if n.contains("sbit") {
                    c.info_ops.push(op(OP_SBIT).ints(&[1, 1, 1, 1, 1]));
                }
                c.after_ops.extend(ops.iter().cloned());
                write_session(v, &c).trace.contains("\nDONE\n")
            })
            .collect();
        for n in 0..150usize {
            let mut c = raw_case(
                ct,
                bd,
                1 + rng.below(24) as u32,
                1 + rng.below(13) as u32,
                rng.next(),
            );
            let mut names = vec![];
            for _ in 0..(2 + rng.below(4)) {
                let (tn, ops) = ok[rng.below(ok.len() as u64) as usize];
                names.push(tn.clone());
                if tn.contains("sbit") {
                    c.info_ops.push(op(OP_SBIT).ints(&[1, 1, 1, 1, 1]));
                }
                place(&mut c, ops.clone(), &mut rng);
            }
            c.interlace = rng.below(2) as i32;
            if c.interlace == 1 {
                c.after_ops.push(op(OP_INTERLACE_HANDLING));
            }
            c.mode = [WM_ROWS, WM_IMAGE, WM_ROWS_BULK][rng.below(3) as usize];
            c.arg = 2;
            if rng.below(3) == 0 {
                c.png_ops.push(filter_op(F_ALL));
            }
            cases.push((format!("trvalid{n} ct{ct}bd{bd} [{}]", names.join("+")), c));
        }
    }
    run_write("write_transforms_valid_combos", cases, 40);
}
