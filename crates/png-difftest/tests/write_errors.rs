//! Write-path differential tests, part 4: invalid parameters. Fuzzes IHDR fields, keywords (tEXt/zTXt/iTXt/iCCP/sPLT/
//! pCAL), palettes and the numeric arguments of the chunk setters with boundary and random values; the error and
//! warning text and order, the abort point and the bytes written up to it must equal the C original.

use png_difftest::cases::{op, Rng};
use png_difftest::write_gen::*;
use png_oracle::ops::*;
use png_oracle::*;

fn pick<T: Copy>(rng: &mut Rng, v: &[T]) -> T {
    v[rng.below(v.len() as u64) as usize]
}

fn random_key(rng: &mut Rng) -> Vec<u8> {
    let alphabet: &[u8] = b"abcXYZ019 -_.\t\n\x01\x1f\x7f\x80\xa0\xa1\xe4\xff!~";
    let n = match rng.below(6) {
        0 => 0,
        1 => 1 + rng.below(3) as usize,
        2 => 70 + rng.below(20) as usize,
        _ => 1 + rng.below(20) as usize,
    };
    // mostly printable: only 1/4 of the bytes come from the full alphabet
    (0..n)
        .map(|_| {
            if rng.below(4) == 0 {
                pick(rng, alphabet)
            } else {
                b'a' + rng.below(26) as u8
            }
        })
        .collect()
}

fn random_text(rng: &mut Rng) -> Vec<u8> {
    let n = match rng.below(5) {
        0 => 0,
        1 => 1 + rng.below(8) as usize,
        2 => 300 + rng.below(300) as usize,
        _ => 10 + rng.below(80) as usize,
    };
    (0..n)
        .map(|_| match rng.below(10) {
            0 => 0u8,
            1 => 0xe4,
            2 => b'\n',
            _ => b'a' + rng.below(26) as u8,
        })
        .collect()
}

#[test]
fn write_error_ihdr_fuzz() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x1d0d_0001);
    for n in 0..3000usize {
        // start from a valid header, then damage each field with probability 1/6
        let (vct, vbd) = pick(&mut rng, &VALID_COMBOS);
        let mutate = |rng: &mut Rng| rng.below(6) == 0;
        let w = if mutate(&mut rng) {
            pick(
                &mut rng,
                &[
                    0u32,
                    1_000_000,
                    1_000_001,
                    0x7fff_ffff,
                    0x8000_0000,
                    u32::MAX,
                    200,
                ],
            )
        } else {
            1 + rng.below(40) as u32
        };
        let h = if mutate(&mut rng) {
            pick(&mut rng, &[0u32, 0x7fff_ffff, u32::MAX, 100])
        } else {
            1 + rng.below(20) as u32
        };
        let (ct, bd) = if mutate(&mut rng) {
            (
                pick(&mut rng, &[0i32, 2, 3, 4, 6, 1, 5, 7, 8, -1, 255, 256]),
                pick(
                    &mut rng,
                    &[
                        1i32, 2, 4, 8, 16, 0, 3, 5, 6, 7, 9, 12, 15, 17, 32, 255, 256, -1,
                    ],
                ),
            )
        } else {
            (vct, vbd)
        };
        let il = if mutate(&mut rng) {
            pick(&mut rng, &[2i32, 3, -1])
        } else {
            rng.below(2) as i32
        };
        let cm = if mutate(&mut rng) {
            pick(&mut rng, &[1i32, 2, 8, -1])
        } else {
            0
        };
        let ft = if mutate(&mut rng) {
            pick(&mut rng, &[1i32, 2, 64, -1])
        } else {
            0
        };
        // keep memory sane: only tiny images are given pixels, for huge sizes the header check must reject them first
        let (ww, hh) = (w.min(70), h.min(40));
        let valid_dims = w >= 1 && h >= 1 && w <= 1_000_000;
        let (w, h) = if valid_dims { (ww, hh) } else { (w, h.min(40)) };
        let stride = if w <= 70 {
            rowbytes(w, ct.clamp(0, 6), bd.clamp(1, 16)) + 8
        } else {
            16
        };
        let mut c = WriteCase {
            width: w,
            height: h,
            color_type: ct,
            bit_depth: bd,
            interlace: il,
            compression: cm,
            filter: ft,
            pix: (0..stride * h.min(40) as usize)
                .map(|k| (k * 7) as u8)
                .collect(),
            row_stride: stride,
            mode: [WM_ROWS, WM_IMAGE, WM_PNG][rng.below(3) as usize],
            ..Default::default()
        };
        if ct == 3 {
            c.info_ops.push(plte_op(
                &(0..768).map(|k| k as u8).collect::<Vec<_>>()[..3 * (1usize << bd.clamp(1, 8))],
            ));
        }
        if il == 1 {
            c.after_ops.push(op(OP_INTERLACE_HANDLING));
        }
        cases.push((
            format!("ihdr{n} {w}x{h} ct{ct} bd{bd} il{il} cm{cm} ft{ft}"),
            c,
        ));
    }
    run_write("write_error_ihdr_fuzz", cases, 5);
}

#[test]
fn write_error_keyword_fuzz() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x4e1d_0002);
    let s = synth(5, 4, 2, 8, 0, 0xf000);
    for n in 0..4000usize {
        let key = random_key(&mut rng);
        let txt = random_text(&mut rng);
        let lang = if rng.below(2) == 0 {
            Vec::new()
        } else {
            random_key(&mut rng)
        };
        let lk = random_text(&mut rng);
        let mut c = s.case();
        let kind = rng.below(7);
        let what = match kind {
            0..=3 => {
                let comp = [-1i64, 0, 2, 3][kind as usize];
                let o = op(OP_TEXT)
                    .ints(&[
                        comp,
                        rng.below(8) as i64 & if rng.below(4) == 0 { 7 } else { 0 },
                        0,
                        if rng.below(8) == 0 {
                            rng.below(40) as i64
                        } else {
                            -1
                        },
                    ])
                    .blob(key.clone())
                    .blob(txt.clone())
                    .blob(lang.clone())
                    .blob(lk.clone());
                // text_length larger than the text is a C over-read: clamp the override
                let mut o = o;
                if o.i[3] > txt.len() as i64 {
                    o.i[3] = -1;
                }
                c.info_ops.push(o);
                "text"
            }
            4 => {
                c.info_ops
                    .push(op(OP_ICCP).ints(&[0]).blob(key.clone()).blob({
                        let mut p = vec![0u8; 140];
                        p[0..4].copy_from_slice(&140u32.to_be_bytes());
                        p[36..40].copy_from_slice(b"acsp");
                        p
                    }));
                "iccp"
            }
            5 => {
                c.info_ops.push(
                    op(OP_SPLT)
                        .ints(&[pick(&mut rng, &[8i64, 16, 4])])
                        .blob(key.clone())
                        .blob(vec![1u8; 10 * rng.below(4) as usize]),
                );
                "splt"
            }
            _ => {
                c.info_ops.push(
                    op(OP_PCAL)
                        .ints(&[0, 255, 0, 2])
                        .blob(key.clone())
                        .blob(lang.clone())
                        .blob(b"1".to_vec())
                        .blob(b"2".to_vec()),
                );
                "pcal"
            }
        };
        if rng.below(3) == 0 {
            c.end_ops.push(
                op(OP_TEXT)
                    .ints(&[pick(&mut rng, &[-1i64, 0, 2, 3]), 0, 0, -1])
                    .blob(key.clone())
                    .blob(txt.clone())
                    .blob(lang)
                    .blob(lk),
            );
        }
        cases.push((
            format!("kw{n} {what} {:?}", String::from_utf8_lossy(&key)),
            c,
        ));
    }
    run_write("write_error_keyword_fuzz", cases, 20);
}

#[test]
fn write_error_numeric_fuzz() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x7e57_0003);
    let ints: [i64; 16] = [
        0,
        1,
        -1,
        2,
        100000,
        99999,
        100001,
        45455,
        21474,
        21475,
        214748,
        2147483647,
        -2147483648,
        65535,
        65536,
        31270,
    ];
    let ints = &ints[..];
    let formats = [(0, 8), (2, 8), (3, 8), (4, 16), (6, 8), (0, 1), (3, 2)];
    for n in 0..5000usize {
        let (ct, bd) = pick(&mut rng, &formats);
        let s = synth(5, 4, ct, bd, 1, 0xf100);
        let mut c = s.case();
        let r = |rng: &mut Rng| pick(rng, ints);
        let name;
        match rng.below(14) {
            0 => {
                name = "chrm_fixed";
                let v: Vec<i64> = (0..8).map(|_| r(&mut rng)).collect();
                c.info_ops.push(op(OP_CHRM_FIXED).ints(&v));
            }
            1 => {
                name = "chrm_xyz_fixed";
                let v: Vec<i64> = (0..9).map(|_| r(&mut rng)).collect();
                c.info_ops.push(op(OP_CHRM_XYZ_FIXED).ints(&v));
            }
            2 => {
                name = "gama_fixed";
                c.info_ops.push(op(OP_GAMA_FIXED).ints(&[r(&mut rng)]));
            }
            3 => {
                name = "scal_fixed";
                c.info_ops.push(op(OP_SCAL_FIXED).ints(&[
                    pick(&mut rng, &[0i64, 1, 2, 3]),
                    r(&mut rng),
                    r(&mut rng),
                ]));
            }
            4 => {
                name = "mdcv_fixed";
                let mut v: Vec<i64> = (0..8).map(|_| r(&mut rng)).collect();
                v.push(pick(
                    &mut rng,
                    &[0i64, 1, 1000, 100000, 4294967295, 2147483647, 214748364],
                ));
                v.push(pick(
                    &mut rng,
                    &[0i64, 1, 1000, 100000, 4294967295, 2147483647, 214748364],
                ));
                c.info_ops.push(op(OP_MDCV_FIXED).ints(&v));
            }
            5 => {
                name = "clli_fixed";
                c.info_ops.push(op(OP_CLLI_FIXED).ints(&[
                    pick(&mut rng, &[0i64, 1, 4294967295, 2147483647, 214748364]),
                    pick(&mut rng, &[0i64, 1, 4294967295, 2147483647, 5]),
                ]));
            }
            6 => {
                name = "cicp";
                let v: Vec<i64> = (0..4)
                    .map(|_| pick(&mut rng, &[0i64, 1, 2, 5, 9, 13, 16, 18, 22, 255]))
                    .collect();
                c.info_ops.push(op(OP_CICP).ints(&v));
            }
            7 => {
                name = "sbit";
                let v: Vec<i64> = (0..5)
                    .map(|_| pick(&mut rng, &[0i64, 1, 2, 4, 7, 8, 9, 15, 16, 17, 255]))
                    .collect();
                c.info_ops.push(op(OP_SBIT).ints(&v));
            }
            8 => {
                name = "bkgd";
                let v: Vec<i64> = (0..5)
                    .map(|_| pick(&mut rng, &[0i64, 1, 2, 3, 15, 16, 255, 256, 65535, 70000]))
                    .collect();
                c.info_ops.push(op(OP_BKGD).ints(&v));
            }
            9 => {
                name = "trns";
                let v: Vec<i64> = (0..5)
                    .map(|_| pick(&mut rng, &[0i64, 1, 2, 3, 15, 16, 255, 256, 65535]))
                    .collect();
                let mut o = op(OP_TRNS).ints(&v);
                o.i[5] = rng.below(2) as i64;
                o.i[6] = pick(&mut rng, &[-1i64, 0, 1, 2, 3, 5, 255, 256, 300]);
                o.i[7] = rng.below(2) as i64;
                o.blobs.push((0..300).map(|k| (k * 3) as u8).collect());
                c.info_ops.push(o);
            }
            10 => {
                name = "phys_offs";
                c.info_ops.push(op(OP_PHYS).ints(&[
                    pick(&mut rng, &[0i64, 1, 2835, 4294967295]),
                    pick(&mut rng, &[0i64, 1, 2835, 4294967295]),
                    pick(&mut rng, &[-1i64, 0, 1, 2, 3, 255]),
                ]));
                c.info_ops.push(op(OP_OFFS).ints(&[
                    pick(&mut rng, &[0i64, -5, 2147483647, -2147483648]),
                    pick(&mut rng, &[0i64, 7]),
                    pick(&mut rng, &[-1i64, 0, 1, 2, 3]),
                ]));
            }
            11 => {
                name = "time";
                let v: Vec<i64> = [65536i64, 13, 32, 24, 60, 61]
                    .iter()
                    .map(|&m| {
                        if rng.below(2) == 0 {
                            rng.below(m as u64 + 2) as i64
                        } else {
                            1
                        }
                    })
                    .collect();
                c.info_ops.push(op(OP_TIME).ints(&v));
            }
            12 => {
                name = "srgb";
                c.info_ops
                    .push(op(OP_SRGB).ints(&[pick(&mut rng, &[-1i64, 0, 1, 2, 3, 4, 100])]));
                if rng.below(2) == 0 {
                    c.info_ops.push(op(OP_GAMA_FIXED).ints(&[r(&mut rng)]));
                }
                if rng.below(2) == 0 {
                    c.info_ops.push(op(OP_CHRM_FIXED).ints(&[
                        31270,
                        32900,
                        64000,
                        33000,
                        30000,
                        60000,
                        15000,
                        r(&mut rng),
                    ]));
                }
            }
            _ => {
                name = "sbit+trns+bkgd";
                c.info_ops.push(op(OP_SBIT).ints(&[bd as i64; 5]));
                c.info_ops.push(trns_color_op(1, 2, 3, 1));
                c.info_ops.push(bkgd_op(0, 4, 5, 6, 2));
            }
        }
        c.interlace = rng.below(2) as i32;
        if c.interlace == 1 {
            c.after_ops.push(op(OP_INTERLACE_HANDLING));
        }
        cases.push((format!("num{n} {name} ct{ct}bd{bd}"), c));
    }
    run_write("write_error_numeric_fuzz", cases, 20);
}

#[test]
fn write_error_double_single_bad() {
    // the double-precision setters, one bad value at a time (when several arguments are bad the C compiler's argument
    // evaluation order decides which error is reported: not part of the contract)
    let mut cases: NamedW = Vec::new();
    let s = synth(5, 4, 2, 8, 1, 0xf200);
    let bads = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.0,
        -0.0,
        0.0,
        1e-300,
        1e300,
        21474.83647,
        21474.83648,
        429496.7295,
        429497.0,
        0.5,
        2.0,
        1e10,
        -1e10,
    ];
    let good8 = [0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06];
    let good9 = [
        0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505,
    ];
    let good10 = [
        0.3127, 0.329, 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 1000.0, 0.0001,
    ];
    for bad in bads {
        for k in 0..8 {
            let mut d = good8;
            d[k] = bad;
            let mut c = s.case();
            c.info_ops.push(op(OP_CHRM).dbls(&d));
            cases.push((format!("chrm[{k}]={bad}"), c));
        }
        for k in 0..9 {
            let mut d = good9;
            d[k] = bad;
            let mut c = s.case();
            c.info_ops.push(op(OP_CHRM_XYZ).dbls(&d));
            cases.push((format!("chrm_xyz[{k}]={bad}"), c));
        }
        for k in 0..10 {
            let mut d = good10;
            d[k] = bad;
            let mut c = s.case();
            c.info_ops.push(op(OP_MDCV).dbls(&d));
            cases.push((format!("mdcv[{k}]={bad}"), c));
        }
        for k in 0..2 {
            let mut d = [1000.0, 400.0];
            d[k] = bad;
            let mut c = s.case();
            c.info_ops.push(op(OP_CLLI).dbls(&d));
            cases.push((format!("clli[{k}]={bad}"), c));
            let mut d = [0.0254, 0.0127];
            d[k] = bad;
            let mut c = s.case();
            c.info_ops.push(op(OP_SCAL).ints(&[1]).dbls(&d));
            cases.push((format!("scal[{k}]={bad}"), c));
        }
        let mut c = s.case();
        c.info_ops.push(op(OP_GAMA).dbls(&[bad]));
        cases.push((format!("gama={bad}"), c));
    }
    run_write("write_error_double_single_bad", cases, 10);
}

#[test]
fn write_error_palette_fuzz() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x9a1e_0004);
    for n in 0..1500usize {
        let (ct, bd) = pick(
            &mut rng,
            &[
                (3, 1),
                (3, 2),
                (3, 4),
                (3, 8),
                (3, 8),
                (2, 8),
                (6, 8),
                (0, 8),
                (4, 8),
            ],
        );
        let s = synth(6, 5, ct, bd, 0, 0xf300 + n as u64);
        let mut c = s.case();
        c.info_ops.clear();
        let np = pick(
            &mut rng,
            &[0usize, 1, 2, 3, 4, 5, 15, 16, 17, 100, 255, 256, 257, 300],
        );
        let rgb: Vec<u8> = (0..np * 3).map(|k| (k * 11) as u8).collect();
        let num = pick(
            &mut rng,
            &[-1i64, -1, -1, 0, 1, np as i64 / 2, np as i64, np as i64 + 1],
        );
        let num = if num > np as i64 { np as i64 } else { num }; // more entries than supplied: C over-read
        if rng.below(8) != 0 {
            c.info_ops.push(op(OP_PLTE).ints(&[num]).blob(rgb));
        }
        if rng.below(2) == 0 {
            let nt = pick(&mut rng, &[0usize, 1, 2, 5, 16, 255, 256, 300]);
            let mut o = op(OP_TRNS).ints(&[0, 0, 0, 0, 0, 0, nt as i64, 1]);
            o.blobs.push(vec![0x80; nt.max(1)]);
            c.info_ops.push(o);
        }
        if rng.below(3) == 0 {
            c.info_ops
                .push(bkgd_op(pick(&mut rng, &[0i64, 1, 5, 255, 256]), 0, 0, 0, 0));
        }
        if rng.below(3) == 0 {
            c.png_ops
                .push(op(OP_CHECK_INVALID_INDEX).ints(&[rng.below(2) as i64]));
        }
        if rng.below(4) == 0 {
            c.png_ops
                .push(op(OP_BENIGN_ERRORS).ints(&[rng.below(2) as i64]));
        }
        cases.push((format!("pal{n} ct{ct}bd{bd} np{np} num{num}"), c));
    }
    run_write("write_error_palette_fuzz", cases, 10);
}
