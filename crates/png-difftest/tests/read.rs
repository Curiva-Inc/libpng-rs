//! Read-side differential tests: the original C libpng (png-oracle) against rs-libpng on the whole PngSuite,
//! contrib/testpngs and pngtest.png, through png_read_png, row-by-row reading, progressive reading with several
//! feeding sizes, with every transform (and combinations), option and chunk-handling setting. Transcripts (messages
//! in order, info fields, row hashes, return values) must be byte-identical.
//!
//! `DIFFTEST_FILTER=<substring>` runs only cases whose name contains it.
//! `cargo test -p png-difftest --release` pairs rs-libpng with the *default* config oracle;
//! `--features full-config` with the full-feature one.

use png_difftest::cases::*;
use png_difftest::corpus::all_pngs;
use png_oracle::ops::*;
use png_oracle::*;
use rs_libpng::*;

type Named = Vec<(String, ReadCase)>;

fn base(data: &[u8], mode: i32, arg: i64) -> ReadCase {
    ReadCase {
        data: data.to_vec(),
        mode,
        arg,
        flags: if std::env::var_os("DIFFTEST_VERBOSE").is_some() {
            RF_VERBOSE
        } else {
            0
        },
        ..Default::default()
    }
}

fn run(what: &str, cases: Named) {
    let v = oracle_variant();
    let total = cases.len();
    let fails = run_parallel(&cases, |c| compare_read(v, c));
    report(what, total, &fails);
}

const ALL_TRANSFORMS: [i32; 15] = [
    PNG_TRANSFORM_STRIP_16,
    PNG_TRANSFORM_STRIP_ALPHA,
    PNG_TRANSFORM_PACKING,
    PNG_TRANSFORM_PACKSWAP,
    PNG_TRANSFORM_EXPAND,
    PNG_TRANSFORM_INVERT_MONO,
    PNG_TRANSFORM_SHIFT,
    PNG_TRANSFORM_BGR,
    PNG_TRANSFORM_SWAP_ALPHA,
    PNG_TRANSFORM_SWAP_ENDIAN,
    PNG_TRANSFORM_INVERT_ALPHA,
    PNG_TRANSFORM_GRAY_TO_RGB,
    PNG_TRANSFORM_EXPAND_16,
    PNG_TRANSFORM_SCALE_16,
    PNG_TRANSFORM_STRIP_FILLER_BEFORE,
];

#[test]
fn read_png_transforms() {
    let mut cases: Named = Vec::new();
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for (name, data) in all_pngs() {
        let mut masks = vec![
            0,
            ALL_TRANSFORMS.iter().fold(0, |a, b| a | b),
            PNG_TRANSFORM_STRIP_FILLER_AFTER,
        ];
        masks.extend(ALL_TRANSFORMS);
        for _ in 0..6 {
            masks.push(
                ALL_TRANSFORMS
                    .iter()
                    .filter(|_| rng.below(3) == 0)
                    .fold(0, |a, b| a | b),
            );
        }
        for m in masks {
            cases.push((
                format!("png {name} t={m:x}"),
                base(&data, RM_IMAGE, m as i64),
            ));
        }
    }
    run("read_png", cases);
}

#[test]
fn read_rows_transforms() {
    let mut cases: Named = Vec::new();
    let singles = single_transforms();
    let combos = combo_transforms(10, 0xfeed_beef);
    for (name, data) in all_pngs() {
        for (tn, ops) in singles.iter().chain(combos.iter()) {
            for il in [true, false] {
                // non-interlaced handling only on the plain and a few transforms (keeps the case count sane)
                if !il
                    && !(tn == "none"
                        || tn.starts_with("expand")
                        || tn.starts_with("gamma")
                        || tn.starts_with("bg-"))
                {
                    continue;
                }
                let post = if il {
                    with_interlace(ops.clone())
                } else {
                    ops.clone()
                };
                let mut c = base(&data, RM_ROWS, RV_ROW);
                c.post = post;
                cases.push((format!("rows {name} {tn} il={il}"), c));
            }
        }
    }
    run("read_rows_transforms", cases);
}

#[test]
fn read_row_variants() {
    let mut cases: Named = Vec::new();
    for (name, data) in all_pngs() {
        for il in [true, false] {
            let post = if il {
                vec![op(OP_INTERLACE_HANDLING)]
            } else {
                vec![]
            };
            for (vn, var, arg2) in [
                ("row-display", RV_ROW_DISPLAY, 0),
                ("display", RV_DISPLAY_ONLY, 0),
                ("skip", RV_SKIP, 0),
                ("rows3", RV_ROWS, 3),
                ("rows5-dsp", RV_ROWS, 5 | 0x10000),
                ("image", RV_IMAGE, 0),
            ] {
                for (en, flags) in [
                    ("end", 0),
                    ("noend", RF_NO_END),
                    ("endnull", RF_END_NULL),
                    ("endsame", RF_END_SAME_INFO),
                    ("start", RF_START_IMAGE),
                    ("noupdate", RF_NO_UPDATE),
                ] {
                    if (en == "start" || en == "noupdate")
                        && !(vn == "row-display" || vn == "image")
                    {
                        continue;
                    }
                    let mut c = base(&data, RM_ROWS, var);
                    c.arg2 = arg2;
                    c.flags = flags;
                    c.post = post.clone();
                    cases.push((format!("variants {name} {vn} {en} il={il}"), c));
                }
            }
        }
        let mut c = base(&data, RM_INFO, 0);
        cases.push((format!("info {name}"), c.clone()));
        c.flags = RF_NO_END;
        cases.push((format!("info-noend {name}"), c));
    }
    run("read_row_variants", cases);
}

#[test]
fn read_progressive() {
    let mut cases: Named = Vec::new();
    let singles = single_transforms();
    let pick = [
        "none",
        "expand",
        "gamma-file",
        "bg-screen",
        "strip_16",
        "gray_to_rgb",
        "packing",
        "rgb_to_gray-2",
        "user-log",
        "status",
        "quantize-file8",
        "alpha_mode-standard-2.2",
    ];
    for (name, data) in all_pngs() {
        for chunk in [0i64, 1, 7, 64, 1000, 4096] {
            for (tn, ops) in singles.iter().filter(|(n, _)| pick.contains(&n.as_str())) {
                for il in [true, false] {
                    if chunk != 0 && chunk != 1 && chunk != 64 && !(tn == "none") {
                        continue;
                    }
                    let mut c = base(&data, RM_PROG, chunk);
                    c.post = if il {
                        with_interlace(ops.clone())
                    } else {
                        ops.clone()
                    };
                    cases.push((format!("prog {name} chunk={chunk} {tn} il={il}"), c));
                }
            }
        }
        let mut c = base(&data, RM_PROG, 100);
        c.flags = RF_PROG_ROWS_NULL | RF_START_IMAGE;
        c.post = vec![op(OP_INTERLACE_HANDLING)];
        cases.push((format!("prog {name} start_image rows_null"), c));
    }
    run("read_progressive", cases);
}

/// png_struct options before png_read_info: CRC actions, unknown-chunk handling, limits, benign errors, sig bytes.
#[test]
fn read_options() {
    let mut cases: Named = Vec::new();
    let mut opts: Vec<(String, Vec<Op>)> = Vec::new();
    for crit in 0..=6 {
        for anc in [0, 1, 2, 3, 4, 5, 9] {
            if (crit + anc) % 3 == 0 || crit == 1 {
                opts.push((
                    format!("crc-{crit}-{anc}"),
                    vec![op(OP_CRC_ACTION).ints(&[crit, anc])],
                ));
            }
        }
    }
    for keep in 0..=4 {
        opts.push((
            format!("keep-{keep}"),
            vec![op(OP_KEEP_UNKNOWN).ints(&[keep])],
        ));
        opts.push((
            format!("keep-{keep}-uc"),
            vec![
                op(OP_KEEP_UNKNOWN).ints(&[keep]),
                op(OP_USER_CHUNK_FN).ints(&[1]),
            ],
        ));
    }
    for ret in [-1i64, 0, 1] {
        opts.push((
            format!("userchunk-{ret}"),
            vec![op(OP_USER_CHUNK_FN).ints(&[ret])],
        ));
        opts.push((
            format!("userchunk-{ret}-keep3"),
            vec![
                op(OP_USER_CHUNK_FN).ints(&[ret]),
                op(OP_KEEP_UNKNOWN).ints(&[3]),
            ],
        ));
    }
    let list: Vec<u8> = [
        b"tEXt\0", b"gAMA\0", b"IDAT\0", b"PLTE\0", b"vpAg\0", b"sRGB\0", b"IHDR\0",
    ]
    .iter()
    .flat_map(|c| c.iter().copied())
    .collect();
    for keep in [1, 2, 3] {
        opts.push((
            format!("keeplist-{keep}"),
            vec![
                op(OP_KEEP_UNKNOWN).ints(&[0]),
                op(OP_KEEP_UNKNOWN).ints(&[keep]).blob(list.clone()),
            ],
        ));
        opts.push((
            format!("keeplist-{keep}-all"),
            vec![
                op(OP_KEEP_UNKNOWN).ints(&[3]),
                op(OP_KEEP_UNKNOWN).ints(&[keep]).blob(list.clone()),
            ],
        ));
    }
    opts.push(("keep-bad".into(), vec![op(OP_KEEP_UNKNOWN).ints(&[9])]));
    for (w, h) in [
        (1, 1),
        (16, 16),
        (31, 31),
        (32, 32),
        (33, 33),
        (0, 0),
        (100000, 100000),
    ] {
        opts.push((
            format!("limits-{w}x{h}"),
            vec![op(OP_USER_LIMITS).ints(&[w, h])],
        ));
    }
    for n in [0, 1, 2, 5] {
        opts.push((
            format!("chunk_cache_max-{n}"),
            vec![op(OP_CHUNK_CACHE_MAX).ints(&[n])],
        ));
    }
    for n in [0, 10, 20, 100, 1000] {
        opts.push((
            format!("chunk_malloc_max-{n}"),
            vec![op(OP_CHUNK_MALLOC_MAX).ints(&[n])],
        ));
    }
    for b in [0, 1] {
        opts.push((format!("benign-{b}"), vec![op(OP_BENIGN_ERRORS).ints(&[b])]));
        opts.push((
            format!("invalid_index-{b}"),
            vec![op(OP_CHECK_INVALID_INDEX).ints(&[b])],
        ));
    }
    for m in [0, 1, 4, 8, 5] {
        opts.push((format!("mng-{m}"), vec![op(OP_PERMIT_MNG).ints(&[m])]));
    }
    opts.push((
        "compression_buffer_size".into(),
        vec![op(OP_COMPRESSION_BUFFER_SIZE).ints(&[16])],
    ));
    opts.push((
        "compression_buffer_size-0".into(),
        vec![op(OP_COMPRESSION_BUFFER_SIZE).ints(&[0])],
    ));
    for (o, on) in [
        (0, 0),
        (0, 1),
        (1, 1),
        (2, 2),
        (2, 3),
        (3, 0),
        (4, 3),
        (6, 2),
        (8, 3),
        (99, 1),
        (-1, 1),
    ] {
        opts.push((
            format!("set_option-{o}-{on}"),
            vec![op(OP_SET_OPTION).ints(&[o, on])],
        ));
    }
    for (name, data) in all_pngs() {
        for (on, ops) in &opts {
            for mode in [RM_ROWS, RM_PROG] {
                let mut c = base(&data, mode, if mode == RM_PROG { 50 } else { RV_ROW });
                c.pre = ops.clone();
                c.post = vec![op(OP_INTERLACE_HANDLING)];
                cases.push((format!("opt {name} {on} mode={mode}"), c));
            }
        }
        for skip in [1, 4, 8, 9, 100000] {
            for mode in [RM_ROWS, RM_PROG] {
                let mut c = base(&data, mode, if mode == RM_PROG { 17 } else { RV_ROW });
                c.sig_skip = skip;
                cases.push((format!("sigskip {name} {skip} mode={mode}"), c));
            }
        }
    }
    run("read_options", cases);
}

#[test]
fn read_damaged_inputs() {
    let mut cases: Named = Vec::new();
    let mut rng = Rng(0x0bad_cafe_1234_5678);
    let singles = single_transforms();
    let pick = [
        "none",
        "expand",
        "gamma-file",
        "bg-screen",
        "alpha_mode-standard-2.2",
    ];
    for (name, data) in all_pngs() {
        for (dn, d) in damaged(&name, &data, &mut rng) {
            let mut c = base(&d, RM_ROWS, RV_ROW);
            c.post = vec![op(OP_INTERLACE_HANDLING)];
            cases.push((format!("damaged {dn} rows"), c));
            cases.push((format!("damaged {dn} png"), base(&d, RM_IMAGE, 0)));
            for chunk in [1, 100] {
                cases.push((
                    format!("damaged {dn} prog{chunk}"),
                    base(&d, RM_PROG, chunk),
                ));
            }
            for (tn, ops) in singles.iter().filter(|(n, _)| pick.contains(&n.as_str())) {
                let mut c = base(&d, RM_ROWS, RV_ROW);
                c.post = with_interlace(ops.clone());
                c.pre = vec![op(OP_CRC_ACTION).ints(&[3, 3])];
                cases.push((format!("damaged {dn} {tn} crc33"), c));
            }
        }
    }
    run("read_damaged", cases);
}

/// The C original itself must not depend on scalar/SIMD (sanity check of the oracle build).
#[test]
fn oracle_scalar_equals_simd() {
    let singles = single_transforms();
    let mut bad = Vec::new();
    for (name, data) in all_pngs() {
        for (tn, ops) in singles.iter().take(12) {
            let mut c = base(&data, RM_ROWS, RV_ROW);
            c.post = with_interlace(ops.clone());
            for (sc, si) in [
                (Variant::Default, Variant::DefaultSimd),
                (Variant::Full, Variant::FullSimd),
            ] {
                let (a, b) = (read_session(sc, &c), read_session(si, &c));
                if a != b {
                    bad.push(format!("{name} {tn} {}: {}", si.name(), first_diff(&a, &b)));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} oracle variants differ:\n{}",
        bad.len(),
        bad.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
}
