//! Write-path differential tests, part 1: the original C libpng (png-oracle) against rs-libpng. Written PNG bytes (and
//! the message trace) must be identical across filters, zlib parameters, interlace, write modes, buffer sizes and all
//! colour type / bit depth combinations, for synthetic seeded images and PngSuite/testpngs pixels decoded by C.
//!
//! `DIFFTEST_FILTER=<substring>` runs only matching cases.

use png_difftest::cases::{op, Rng};
use png_difftest::write_gen::*;
use png_oracle::ops::*;
use png_oracle::*;

/// Picks a write mode (and its parameter) from a random number.
fn set_mode(c: &mut WriteCase, r: u64) {
    match r % 6 {
        0 | 1 => c.mode = WM_ROWS,
        2 => c.mode = WM_IMAGE,
        3 => {
            c.mode = WM_ROWS_BULK;
            c.arg = 1 + (r / 7 % 5) as i64;
        }
        4 => {
            c.mode = WM_ROWS_BULK;
            c.arg = 1000;
        }
        _ => c.mode = WM_ROWS,
    }
}

fn il_ops(c: &mut WriteCase, rng: &mut Rng) {
    if c.interlace == 1 {
        let o = op(OP_INTERLACE_HANDLING);
        // Only after png_write_info is the interlace type known to png_set_interlace_handling (the IHDR is written
        // there); before it the call returns 1 pass and the image is incomplete: exercised in a minority of cases.
        if rng.below(12) == 0 {
            c.png_ops.push(o);
        } else {
            c.after_ops.push(o);
        }
    }
}

#[test]
fn write_filters() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0xfeed_f00d_0001);
    let masks: [(i64, &str); 13] = [
        (F_NONE, "none"),
        (F_SUB, "sub"),
        (F_UP, "up"),
        (F_AVG, "avg"),
        (F_PAETH, "paeth"),
        (F_ALL, "all"),
        (0, "zero"),
        (F_SUB | F_UP, "sub+up"),
        (F_AVG | F_PAETH, "avg+paeth"),
        (F_NONE | F_PAETH, "none+paeth"),
        (F_UP | F_AVG | F_PAETH, "up+avg+paeth"),
        (0x04, "badbit"),
        (0x1f8, "highbit"),
    ];
    let synth = synth_sources(&[(1, 1), (9, 7), (33, 19)], &[0, 1, 4], 0x1000);
    for s in &synth {
        for (m, mn) in masks {
            let mut c = s.case();
            c.interlace = if rng.below(3) == 0 { 1 } else { 0 };
            il_ops(&mut c, &mut rng);
            set_mode(&mut c, rng.next());
            c.png_ops.push(filter_op(m));
            cases.push((format!("filter {} {mn} il={}", s.name, c.interlace), c));
        }
    }
    for s in corpus_sources() {
        for (m, mn) in &masks[..6] {
            let mut c = s.case();
            c.interlace = if rng.below(3) == 0 { 1 } else { 0 };
            il_ops(&mut c, &mut rng);
            set_mode(&mut c, rng.next());
            c.png_ops.push(filter_op(*m));
            cases.push((format!("filter {} {mn}", s.name), c));
        }
    }
    // png_set_filter after png_write_info and with a custom method (mid-image changes cannot be scripted: the driver's
    // row_ops use i[0] as the trigger row)
    for s in synth_sources(&[(17, 21)], &[0, 5], 0x2000) {
        for (m, mn) in &masks[..6] {
            let mut c = s.case();
            c.after_ops.push(filter_op(*m));
            cases.push((format!("filter-after-info {} {mn}", s.name), c));
        }
        // the "method" argument of png_set_filter: 0 is the only valid one
        for method in [1i64, 64, 255, -1] {
            let mut c = s.case();
            c.png_ops.push(op(OP_FILTER).ints(&[method, F_PAETH]));
            cases.push((format!("filter-method{method} {}", s.name), c));
        }
        // adaptive filtering with png_set_filter_heuristics (unsupported in libpng 1.6: ignored)
        for hm in [0i64, 1, 2, 3, 9] {
            let mut c = s.case();
            c.png_ops.push(
                op(OP_FILTER_HEURISTICS)
                    .ints(&[hm, 3])
                    .blob(vec![0u8; 24])
                    .blob(vec![0u8; 48]),
            );
            c.png_ops.push(filter_op(F_ALL));
            cases.push((format!("filter-heur{hm} {}", s.name), c));
            let mut c = s.case();
            c.png_ops.push(
                op(OP_FILTER_HEURISTICS_FIXED)
                    .ints(&[hm, 2])
                    .blob(vec![1u8; 8])
                    .blob(vec![2u8; 24]),
            );
            cases.push((format!("filter-heurfixed{hm} {}", s.name), c));
        }
    }
    run_write("write_filters", cases, 80);
}

#[test]
fn write_compression_sweep() {
    let mut cases: NamedW = Vec::new();
    let picks = [
        synth(64, 48, 2, 8, 5, 0x3001),
        synth(64, 48, 6, 16, 3, 0x3002),
        synth(60, 50, 3, 8, 5, 0x3003),
        synth(63, 33, 0, 4, 1, 0x3004),
        synth(31, 70, 4, 8, 4, 0x3005),
        synth(80, 40, 0, 1, 3, 0x3006),
        synth(48, 48, 2, 16, 0, 0x3007),
        synth(100, 30, 6, 8, 1, 0x3008),
    ];
    for s in &picks {
        for level in -1..=9i64 {
            for strat in 0..=4i64 {
                let mut c = s.case();
                c.png_ops.push(filter_op(F_ALL));
                c.png_ops.push(complevel(level));
                c.png_ops.push(compstrategy(strat));
                cases.push((format!("level{level} strat{strat} {}", s.name), c));
            }
        }
        for wb in 8..=15i64 {
            for ml in 1..=9i64 {
                for level in [3i64, 9] {
                    let mut c = s.case();
                    c.png_ops.push(filter_op(F_ALL));
                    c.png_ops.push(complevel(level));
                    c.png_ops.push(compwindow(wb));
                    c.png_ops.push(compmem(ml));
                    cases.push((format!("win{wb} mem{ml} level{level} {}", s.name), c));
                }
            }
        }
    }
    run_write("write_compression_sweep", cases, 99);
}

#[test]
fn write_compression_random() {
    // all formats, random zlib parameter combinations, incl. invalid values
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0xc0de_0000_0042);
    let srcs = synth_sources(&[(7, 5), (40, 31)], &[0, 1, 3, 5], 0x4000);
    for k in 0..1800usize {
        let s = &srcs[rng.below(srcs.len() as u64) as usize];
        let mut c = s.case();
        // mostly valid values, an invalid one now and then (the error text then has to match too)
        let bad = |rng: &mut Rng| rng.below(10) == 0;
        let level = if bad(&mut rng) {
            [-2, 10, 11][rng.below(3) as usize]
        } else {
            rng.below(11) as i64 - 1
        };
        let strat = if bad(&mut rng) {
            [-1, 5, 6][rng.below(3) as usize]
        } else {
            rng.below(5) as i64
        };
        let wb = if bad(&mut rng) {
            [6, 7, 16, 0][rng.below(4) as usize]
        } else {
            rng.below(8) as i64 + 8
        };
        let ml = if bad(&mut rng) {
            [-1, 0, 10][rng.below(3) as usize]
        } else {
            rng.below(9) as i64 + 1
        };
        let mut ops = vec![
            complevel(level),
            compstrategy(strat),
            compwindow(wb),
            compmem(ml),
        ];
        if rng.below(4) == 0 {
            ops.push(op(OP_COMPRESSION_METHOD).ints(&[8 - rng.below(2) as i64 * 3]));
        }
        if rng.below(3) == 0 {
            ops.push(filter_op(
                [F_ALL, F_SUB, F_PAETH, F_UP | F_AVG, 0][rng.below(5) as usize],
            ));
        }
        // random order
        for i in (1..ops.len()).rev() {
            ops.swap(i, rng.below(i as u64 + 1) as usize);
        }
        c.png_ops = ops;
        c.interlace = rng.below(2) as i32;
        il_ops(&mut c, &mut rng);
        set_mode(&mut c, rng.next());
        cases.push((
            format!("zrand{k} {} l{level} s{strat} w{wb} m{ml}", s.name),
            c,
        ));
    }
    run_write("write_compression_random", cases, 50);
}

#[test]
fn write_buffer_sizes() {
    let mut cases: NamedW = Vec::new();
    let srcs = [
        synth(200, 120, 2, 8, 5, 0x5001),
        synth(150, 90, 6, 16, 0, 0x5002),
        synth(99, 99, 3, 8, 0, 0x5003),
        synth(64, 64, 0, 2, 3, 0x5004),
    ];
    for s in &srcs {
        for bs in [
            0i64,
            1,
            2,
            3,
            5,
            8,
            15,
            16,
            64,
            100,
            255,
            1000,
            4096,
            8192,
            65536,
            1 << 20,
            i64::MAX,
        ] {
            for level in [1i64, 9] {
                let mut c = s.case();
                c.png_ops.push(bufsize(bs));
                c.png_ops.push(complevel(level));
                cases.push((format!("bufsize{bs} level{level} {}", s.name), c));
            }
            // buffer size set after png_write_info (the buffer is already allocated)
            let mut c = s.case();
            c.after_ops.push(bufsize(bs));
            cases.push((format!("bufsize-late{bs} {}", s.name), c));
            // with text chunks (the buffer is also used for compressed text and iCCP)
            let mut c = s.case();
            c.png_ops.push(bufsize(bs));
            c.info_ops
                .push(text_op(0, "Title", &"abcdefghij ".repeat(300), "", ""));
            c.info_ops.push(text_op(
                -1,
                "Comment",
                &"zzzzzzzzzzzzzzz ".repeat(100),
                "",
                "",
            ));
            c.info_ops.push(text_op(
                1,
                "Description",
                &"zlib compressed text ".repeat(50),
                "",
                "",
            ));
            cases.push((format!("bufsize-text{bs} {}", s.name), c));
        }
    }
    run_write("write_buffer_sizes", cases, 60);
}

#[test]
fn write_interlace_and_modes() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x1234_9876_aaaa);
    let sizes = [
        (1, 1),
        (1, 9),
        (9, 1),
        (2, 2),
        (3, 5),
        (8, 8),
        (17, 13),
        (33, 10),
        (64, 5),
    ];
    for s in synth_sources(&sizes, &[0, 1], 0x6000) {
        for il in [0i32, 1, 2] {
            for (mn, mode, arg) in [
                ("rows", WM_ROWS, 0i64),
                ("image", WM_IMAGE, 0),
                ("bulk1", WM_ROWS_BULK, 1),
                ("bulk3", WM_ROWS_BULK, 3),
                ("bulk-all", WM_ROWS_BULK, 1000),
            ] {
                let mut c = s.case();
                c.interlace = il;
                c.mode = mode;
                c.arg = arg;
                if il == 1 {
                    il_ops(&mut c, &mut rng);
                }
                if il == 1 && rng.below(10) == 0 {
                    // forgetting png_set_interlace_handling: the library must behave exactly like C
                    c.png_ops.clear();
                    c.after_ops.clear();
                }
                cases.push((format!("il{il} {mn} {}", s.name), c));
            }
            // WM_PNG
            let mut c = s.case();
            c.interlace = il;
            c.mode = WM_PNG;
            c.arg = 0;
            cases.push((format!("il{il} write_png {}", s.name), c));
        }
    }
    run_write("write_interlace_and_modes", cases, 60);
}

#[test]
fn write_corpus_images() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x00ab_cdef_0123);
    for s in corpus_sources() {
        let variants: Vec<(&str, Vec<Op>, i32, i32)> = vec![
            ("default", vec![], 0, WM_ROWS),
            ("best", vec![complevel(9), filter_op(F_ALL)], 0, WM_ROWS),
            ("level0", vec![complevel(0)], 0, WM_IMAGE),
            (
                "fast-none",
                vec![complevel(1), filter_op(F_NONE)],
                0,
                WM_ROWS,
            ),
            (
                "huffman-paeth",
                vec![compstrategy(2), filter_op(F_PAETH)],
                1,
                WM_ROWS,
            ),
            (
                "rle-sub",
                vec![compstrategy(3), filter_op(F_SUB)],
                1,
                WM_IMAGE,
            ),
            (
                "filtered-all",
                vec![compstrategy(1), filter_op(F_ALL), complevel(6)],
                1,
                WM_ROWS,
            ),
            (
                "small-window",
                vec![compwindow(9), compmem(1), complevel(9)],
                0,
                WM_ROWS_BULK,
            ),
        ];
        for (vn, ops, il, mode) in variants {
            let mut c = s.case_meta();
            c.png_ops.extend(ops);
            c.interlace = il;
            c.mode = mode;
            c.arg = 1 + rng.below(4) as i64;
            il_ops(&mut c, &mut rng);
            cases.push((format!("corpus {} {vn}", s.name), c));
        }
        // the source with everything it carries, interlaced both ways
        for il in [0, 1] {
            let mut c = s.case_meta();
            c.interlace = il;
            il_ops(&mut c, &mut rng);
            cases.push((format!("corpus-meta {} il{il}", s.name), c));
        }
    }
    run_write("write_corpus_images", cases, 90);
}

#[test]
fn write_all_formats_dimensions() {
    // every valid format at many dimensions (incl. the Adam7 corner cases: widths/heights 1..9 and around 8/16)
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x77aa_77aa);
    for (ct, bd) in VALID_COMBOS {
        for w in [1u32, 2, 3, 4, 5, 6, 7, 8, 9, 15, 16, 17, 31] {
            for h in [1u32, 2, 3, 5, 8, 9, 17] {
                if (w * 7 + h * 3) % 4 != 0 && w > 9 {
                    continue;
                }
                let s = synth(
                    w,
                    h,
                    ct,
                    bd,
                    rng.below(6) as usize,
                    0x7000 + u64::from(w * 100 + h),
                );
                for il in [0, 1] {
                    let mut c = s.case();
                    c.interlace = il;
                    il_ops(&mut c, &mut rng);
                    set_mode(&mut c, rng.next());
                    if rng.below(2) == 0 {
                        c.png_ops.push(filter_op(F_ALL));
                    }
                    cases.push((format!("dim {} il{il}", s.name), c));
                }
            }
        }
    }
    run_write("write_all_formats_dimensions", cases, 95);
}

#[test]
fn write_larger_images() {
    // multi-row-buffer and multi-IDAT sized images (more than 8192 compressed bytes => several IDAT chunks)
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x5151_5151);
    for (ct, bd) in [
        (2, 8),
        (6, 8),
        (0, 8),
        (3, 8),
        (2, 16),
        (4, 16),
        (0, 1),
        (3, 4),
    ] {
        for kind in [0usize, 5] {
            let s = synth(300, 200, ct, bd, kind, 0x8000);
            for il in [0, 1] {
                for (level, filt) in [(-1i64, F_ALL), (6, 0), (9, F_ALL), (1, F_SUB), (0, F_NONE)] {
                    let mut c = s.case();
                    c.interlace = il;
                    il_ops(&mut c, &mut rng);
                    c.png_ops.push(complevel(level));
                    if filt != 0 {
                        c.png_ops.push(filter_op(filt));
                    }
                    set_mode(&mut c, rng.next());
                    cases.push((format!("large {} il{il} l{level} f{filt}", s.name), c));
                }
            }
        }
    }
    run_write("write_larger_images", cases, 100);
}

#[test]
fn write_against_simd_oracle() {
    // The C original built with its NEON/SSE2 filter code must write the same bytes as the scalar port.
    let v = if cfg!(feature = "full-config") {
        Variant::FullSimd
    } else {
        Variant::DefaultSimd
    };
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x51d0_0001);
    for s in synth_sources(&[(1, 1), (3, 3), (17, 9), (64, 40)], &[0, 1, 5], 0xa100) {
        for m in [F_SUB, F_UP, F_AVG, F_PAETH, F_ALL, 0] {
            let mut c = s.case();
            c.interlace = rng.below(2) as i32;
            il_ops(&mut c, &mut rng);
            if m != 0 {
                c.png_ops.push(filter_op(m));
            }
            cases.push((format!("simd {} f{m}", s.name), c));
        }
    }
    for s in corpus_sources() {
        let mut c = s.case_meta();
        c.png_ops.push(filter_op(F_ALL));
        cases.push((format!("simd corpus {}", s.name), c));
    }
    run_write_with("write_against_simd_oracle", cases, 95, v);
}
