//! Write-path differential tests, part 2: every ancillary chunk writer (png_set_* + png_write_info/png_write_end),
//! with valid and invalid values, for every colour type / bit depth. Written bytes and the warning/error text and
//! order must equal the C original.

use png_difftest::cases::{op, Rng};
use png_difftest::write_gen::*;
use png_oracle::ops::*;
use png_oracle::*;

/// Where the chunk ops go.
#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    Info,
    End,
}

struct Var {
    name: String,
    ops: Vec<Op>,
    at: At,
}

fn v(name: impl Into<String>, ops: Vec<Op>) -> Var {
    Var {
        name: name.into(),
        ops,
        at: At::Info,
    }
}
fn ve(name: impl Into<String>, ops: Vec<Op>) -> Var {
    Var {
        name: name.into(),
        ops,
        at: At::End,
    }
}

fn icc_profile(len: usize, seed: u8, valid_header: bool) -> Vec<u8> {
    let mut p = vec![0u8; len.max(1)];
    for (k, b) in p.iter_mut().enumerate() {
        *b = (k as u8).wrapping_mul(seed).wrapping_add(seed ^ 0x5a);
    }
    if len >= 128 && valid_header {
        p[0..4].copy_from_slice(&(len as u32).to_be_bytes());
        p[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes());
        p[12..16].copy_from_slice(b"mntr");
        p[16..20].copy_from_slice(b"RGB ");
        p[20..24].copy_from_slice(b"XYZ ");
        p[36..40].copy_from_slice(b"acsp");
        if len >= 132 {
            p[128..132].copy_from_slice(&0u32.to_be_bytes());
        }
    } else if len >= 4 && valid_header {
        p[0..4].copy_from_slice(&(len as u32).to_be_bytes());
    }
    p
}

fn gray_profile(len: usize) -> Vec<u8> {
    let mut p = icc_profile(len, 3, true);
    if len >= 24 {
        p[16..20].copy_from_slice(b"GRAY");
    }
    p
}

fn text(comp: i64, key: &str, txt: &str, lang: &str, lk: &str, nullbits: i64, len: i64) -> Op {
    op(OP_TEXT)
        .ints(&[comp, nullbits, 0, len])
        .blob(key.as_bytes())
        .blob(txt.as_bytes())
        .blob(lang.as_bytes())
        .blob(lk.as_bytes())
}

fn text_bytes(comp: i64, key: &[u8], txt: &[u8], lang: &[u8], lk: &[u8]) -> Op {
    op(OP_TEXT)
        .ints(&[comp, 0, 0, -1])
        .blob(key.to_vec())
        .blob(txt.to_vec())
        .blob(lang.to_vec())
        .blob(lk.to_vec())
}

fn le16s(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn splt(name: &str, depth: i64, entries: &[[u16; 5]]) -> Op {
    let b: Vec<u8> = entries.iter().flat_map(|e| le16s(e)).collect();
    op(OP_SPLT).ints(&[depth]).blob(name.as_bytes()).blob(b)
}

fn unknown(name: &[u8], data: &[u8], loc: i64) -> Op {
    op(OP_UNKNOWN)
        .ints(&[loc])
        .blob(name.to_vec())
        .blob(data.to_vec())
}

fn pcal(purpose: &str, x0: i64, x1: i64, ty: i64, units: &str, params: &[&str]) -> Op {
    let mut o = op(OP_PCAL)
        .ints(&[x0, x1, ty, params.len() as i64])
        .blob(purpose.as_bytes())
        .blob(units.as_bytes());
    for p in params {
        o.blobs.push(p.as_bytes().to_vec());
    }
    o
}

fn scal_s(unit: i64, w: &str, h: &str) -> Op {
    op(OP_SCAL_S)
        .ints(&[unit])
        .blob(w.as_bytes())
        .blob(h.as_bytes())
}

fn time(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> Op {
    op(OP_TIME).ints(&[y, mo, d, h, mi, s])
}

fn sbit(r: i64, g: i64, b: i64, gray: i64, a: i64) -> Op {
    op(OP_SBIT).ints(&[r, g, b, gray, a])
}

/// All chunk variants for an image of the given format (they are independent of the pixel data).
fn variants(_ct: i32, bd: i32) -> Vec<Var> {
    let mut out: Vec<Var> = Vec::new();
    let maxv = (1i64 << bd.min(16)) - 1;
    // ---- PLTE (suggested palette for colour images, error for grey) --------------------------------------------
    let pal = |n: usize| -> Vec<u8> { (0..n * 3).map(|k| (k * 7 + 3) as u8).collect() };
    for n in [0usize, 1, 2, 3, 4, 16, 17, 255, 256, 257] {
        out.push(v(format!("plte-n{n}"), vec![plte_op(&pal(n))]));
    }
    // (a count larger than the supplied entries would make the C library read out of bounds: only smaller ones)
    out.push(v(
        "plte-count-less",
        vec![op(OP_PLTE).ints(&[4]).blob(pal(10))],
    ));
    out.push(v(
        "plte-count-zero",
        vec![op(OP_PLTE).ints(&[0]).blob(pal(10))],
    ));
    out.push(v(
        "plte-count-neg",
        vec![op(OP_PLTE).ints(&[-1]).blob(vec![])],
    ));
    out.push(v(
        "plte-count-max",
        vec![op(OP_PLTE).ints(&[256]).blob(pal(256))],
    ));
    out.push(v("plte-twice", vec![plte_op(&pal(4)), plte_op(&pal(8))]));
    // ---- tRNS ----------------------------------------------------------------------------------------------------
    for n in [0usize, 1, 2, 5, 16, 17, 255, 256, 257, 300] {
        out.push(v(
            format!("trns-pal-n{n}"),
            vec![trns_palette_op(
                &(0..n).map(|k| (k * 11) as u8).collect::<Vec<u8>>(),
            )],
        ));
    }
    out.push(v(
        "trns-pal-numtrans-over",
        vec![op(OP_TRNS)
            .ints(&[0, 0, 0, 0, 0, 0, 40, 1])
            .blob(vec![7u8; 40])],
    ));
    out.push(v(
        "trns-pal-numtrans-less",
        vec![op(OP_TRNS)
            .ints(&[0, 0, 0, 0, 0, 0, 3, 1])
            .blob(vec![7u8; 40])],
    ));
    out.push(v(
        "trns-pal-neg",
        vec![op(OP_TRNS)
            .ints(&[0, 0, 0, 0, 0, 0, 0, 1])
            .blob(vec![7u8; 10])],
    ));
    out.push(v(
        "trns-null-both",
        vec![op(OP_TRNS).ints(&[0, 0, 0, 0, 0, 1, 3, 1])],
    ));
    for (r, g, b, gr) in [
        (0, 0, 0, 0),
        (1, 2, 3, 1),
        (maxv, maxv, maxv, maxv),
        (maxv + 1, 0, 0, maxv + 1),
        (255, 255, 255, 255),
        (65535, 65535, 65535, 65535),
        (256, 0, 1, 300),
    ] {
        out.push(v(
            format!("trns-color-{r}-{g}-{b}-{gr}"),
            vec![trns_color_op(r, g, b, gr)],
        ));
    }
    out.push(v(
        "trns-both",
        vec![trns_palette_op(&[1, 2, 3]), trns_color_op(1, 1, 1, 1)],
    ));
    // ---- bKGD ----------------------------------------------------------------------------------------------------
    for (idx, r, g, b, gr) in [
        (0, 0, 0, 0, 0),
        (1, 1, 2, 3, 1),
        (3, 255, 128, 0, 77),
        (255, 65535, 65535, 65535, 65535),
        (maxv + 1, maxv + 1, 0, 0, maxv + 1),
        (300, 300, 300, 300, 300),
    ] {
        out.push(v(
            format!("bkgd-{idx}-{r}-{g}-{b}-{gr}"),
            vec![bkgd_op(idx, r, g, b, gr)],
        ));
    }
    // ---- cHRM / gAMA / sRGB ----------------------------------------------------------------------------------------
    let chrm = [
        31270.0, 32900.0, 64000.0, 33000.0, 30000.0, 60000.0, 15000.0, 6000.0,
    ];
    out.push(v(
        "chrm-srgb-fixed",
        vec![op(OP_CHRM_FIXED).ints(&[31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000])],
    ));
    out.push(v(
        "chrm-double",
        vec![op(OP_CHRM).dbls(&chrm.map(|x| x / 100000.0))],
    ));
    out.push(v("chrm-zero", vec![op(OP_CHRM_FIXED).ints(&[0; 8])]));
    out.push(v(
        "chrm-neg",
        vec![op(OP_CHRM_FIXED).ints(&[-1, 32900, 64000, 33000, 30000, 60000, 15000, 6000])],
    ));
    out.push(v(
        "chrm-big",
        vec![op(OP_CHRM_FIXED).ints(&[2147483647, 1, 2, 3, 4, 5, 6, 7])],
    ));
    out.push(v(
        "chrm-bigsum",
        vec![op(OP_CHRM_FIXED).ints(&[80000, 80000, 64000, 33000, 30000, 60000, 15000, 6000])],
    ));
    out.push(v(
        "chrm-double-nan",
        vec![op(OP_CHRM).dbls(&[f64::NAN, 0.3, 0.6, 0.3, 0.3, 0.6, 0.15, 0.06])],
    ));
    out.push(v(
        "chrm-double-inf",
        vec![op(OP_CHRM).dbls(&[f64::INFINITY, 0.3, 0.6, 0.3, 0.3, 0.6, 0.15, 0.06])],
    ));
    out.push(v(
        "chrm-double-neg",
        vec![op(OP_CHRM).dbls(&[-0.3, 0.3, 0.6, 0.3, 0.3, 0.6, 0.15, 0.06])],
    ));
    out.push(v(
        "chrm-double-huge",
        vec![op(OP_CHRM).dbls(&[1e30, 0.3, 0.6, 0.3, 0.3, 0.6, 0.15, 0.06])],
    ));
    out.push(v(
        "chrm-xyz",
        vec![op(OP_CHRM_XYZ).dbls(&[
            0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505,
        ])],
    ));
    out.push(v(
        "chrm-xyz-fixed",
        vec![op(OP_CHRM_XYZ_FIXED)
            .ints(&[41240, 21260, 1930, 35760, 71520, 11920, 18050, 7220, 95050])],
    ));
    out.push(v(
        "chrm-xyz-zero",
        vec![op(OP_CHRM_XYZ_FIXED).ints(&[0; 9])],
    ));
    out.push(v(
        "chrm-xyz-bad",
        vec![op(OP_CHRM_XYZ_FIXED)
            .ints(&[41240, 21260, 1930, 35760, 71520, 11920, 18050, 7220, -95050])],
    ));
    out.push(v(
        "chrm-xyz-badY",
        vec![op(OP_CHRM_XYZ_FIXED).ints(&[41240, 1, 1930, 35760, 1, 11920, 18050, 1, 95050])],
    ));
    for g in [
        0.45455f64,
        0.0,
        1.0,
        0.5,
        2.2,
        1e-9,
        21474.0,
        21475.0,
        -1.0,
        f64::NAN,
        1e10,
    ] {
        out.push(v(format!("gama-{g}"), vec![op(OP_GAMA).dbls(&[g])]));
    }
    for g in [
        45455i64,
        0,
        100000,
        -1,
        i64::from(i32::MAX),
        i64::from(i32::MIN),
        1,
        220000,
    ] {
        out.push(v(
            format!("gama-fixed-{g}"),
            vec![op(OP_GAMA_FIXED).ints(&[g])],
        ));
    }
    for i in [-1i64, 0, 1, 2, 3, 4, 9, 255] {
        out.push(v(format!("srgb-{i}"), vec![op(OP_SRGB).ints(&[i])]));
        out.push(v(
            format!("srgb-gama-chrm-{i}"),
            vec![op(OP_SRGB_GAMA_CHRM).ints(&[i])],
        ));
    }
    out.push(v(
        "srgb+gama-match",
        vec![op(OP_GAMA_FIXED).ints(&[45455]), op(OP_SRGB).ints(&[0])],
    ));
    out.push(v(
        "srgb+gama-mismatch",
        vec![op(OP_GAMA_FIXED).ints(&[100000]), op(OP_SRGB).ints(&[0])],
    ));
    out.push(v(
        "srgb+chrm-mismatch",
        vec![
            op(OP_CHRM_FIXED).ints(&[30000, 30000, 60000, 30000, 30000, 60000, 15000, 6000]),
            op(OP_SRGB).ints(&[1]),
        ],
    ));
    out.push(v(
        "srgb+chrm-match",
        vec![
            op(OP_CHRM_FIXED).ints(&[31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000]),
            op(OP_SRGB).ints(&[1]),
        ],
    ));
    out.push(v(
        "srgb+iccp",
        vec![
            op(OP_SRGB).ints(&[0]),
            op(OP_ICCP)
                .ints(&[0])
                .blob("sRGB")
                .blob(icc_profile(3144, 5, true)),
        ],
    ));
    out.push(v(
        "iccp+srgb",
        vec![
            op(OP_ICCP)
                .ints(&[0])
                .blob("sRGB")
                .blob(icc_profile(3144, 5, true)),
            op(OP_SRGB).ints(&[0]),
        ],
    ));
    // ---- iCCP ------------------------------------------------------------------------------------------------------
    for (nm, len, seed, validh) in [
        ("prof", 128usize, 3u8, true),
        ("p", 129, 7, true),
        ("big profile", 4096, 1, true),
        ("rnd", 1000, 99, false),
        ("exactly", 132, 2, true),
        ("short", 4, 1, true),
        ("tiny", 3, 1, false),
        ("empty", 0, 1, false),
        ("large", 70000, 9, true),
    ] {
        out.push(v(
            format!("iccp-{nm}-{len}"),
            vec![op(OP_ICCP)
                .ints(&[0])
                .blob(nm)
                .blob(icc_profile(len, seed, validh))],
        ));
    }
    out.push(v(
        "iccp-gray-profile",
        vec![op(OP_ICCP).ints(&[0]).blob("gray").blob(gray_profile(300))],
    ));
    out.push(v(
        "iccp-gray-profile-bad-len",
        vec![op(OP_ICCP).ints(&[0]).blob("gray").blob({
            let mut p = gray_profile(300);
            p.truncate(200);
            p
        })],
    ));
    out.push(v(
        "iccp-comp1",
        vec![op(OP_ICCP)
            .ints(&[1])
            .blob("c")
            .blob(icc_profile(500, 4, true))],
    ));
    for (k, key) in [
        "",
        " lead",
        "trail ",
        "dou  ble",
        "ctl\u{1}x",
        &"k".repeat(79),
        &"k".repeat(80),
        &"k".repeat(200),
        "ünïcode",
    ]
    .iter()
    .enumerate()
    {
        out.push(v(
            format!("iccp-key{k}"),
            vec![op(OP_ICCP)
                .ints(&[0])
                .blob(key.to_string())
                .blob(icc_profile(200, 6, true))],
        ));
    }
    // ---- sBIT -----------------------------------------------------------------------------------------------------
    for (r, g, b, gr, a) in [
        (1, 1, 1, 1, 1),
        (bd as i64, bd as i64, bd as i64, bd as i64, bd as i64),
        (0, 0, 0, 0, 0),
        (maxv.min(255), 2, 3, 4, 5),
        (8, 8, 8, 8, 8),
        (16, 16, 16, 16, 16),
        (17, 3, 3, 3, 3),
        (3, 0, 3, 3, 3),
        (255, 255, 255, 255, 255),
    ] {
        out.push(v(
            format!("sbit-{r}-{g}-{b}-{gr}-{a}"),
            vec![sbit(r, g, b, gr, a)],
        ));
    }
    // ---- sPLT -------------------------------------------------------------------------------------------------------
    let ents = |n: usize| -> Vec<[u16; 5]> {
        (0..n)
            .map(|k| {
                [
                    k as u16 * 3,
                    255 - k as u16,
                    k as u16 * 700,
                    65535 - k as u16 * 9,
                    (k * 5) as u16,
                ]
            })
            .collect()
    };
    for (nm, depth, n) in [("pal8", 8i64, 5usize), ("pal16", 16, 3), ("empty", 8, 0), ("depth4", 4, 2), ("depth0", 0, 1), ("big", 16, 300), ("", 8, 1), (" lead", 8, 1), ("a very long palette name that goes beyond the seventy-nine byte limit of keywords in png!", 8, 1)] {
        out.push(v(format!("splt-{nm}-{depth}-{n}"), vec![splt(nm, depth, &ents(n))]));
    }
    out.push(v(
        "splt-twice",
        vec![splt("one", 8, &ents(2)), splt("two", 16, &ents(3))],
    ));
    out.push(v(
        "splt-dup-name",
        vec![splt("same", 8, &ents(2)), splt("same", 8, &ents(3))],
    ));
    // ---- text / ztxt / itxt -----------------------------------------------------------------------------------------
    let long = "The quick brown fox jumps over the lazy dog. ".repeat(40);
    for comp in [-1i64, 0, 1, 2, 3, 4, 5, -2, 100] {
        for (tn, key, txt) in [
            ("plain", "Title", "A title".to_string()),
            ("long", "Description", long.clone()),
            ("empty", "Comment", String::new()),
        ] {
            out.push(v(
                format!("text-c{comp}-{tn}"),
                vec![text(comp, key, &txt, "en-US", "Titel", 0, -1)],
            ));
        }
    }
    out.push(v(
        "text-null-text",
        vec![text(-1, "Null", "", "", "", 1, -1)],
    ));
    out.push(v(
        "ztxt-null-text",
        vec![text(0, "Null", "", "", "", 1, -1)],
    ));
    out.push(v(
        "itxt-null-text",
        vec![text(2, "Null", "", "l", "k", 1, -1)],
    ));
    out.push(v(
        "itxt-null-lang",
        vec![text(2, "Lang", "hello", "", "", 2, -1)],
    ));
    out.push(v(
        "itxt-null-langkey",
        vec![text(3, "LangKey", "hello", "de", "", 4, -1)],
    ));
    out.push(v(
        "itxt-null-all",
        vec![text(3, "All", "hello", "", "", 7, -1)],
    ));
    out.push(v(
        "text-len-short",
        vec![text(-1, "Short", "abcdefghij", "", "", 0, 3)],
    ));
    out.push(v(
        "ztxt-len-short",
        vec![text(0, "Short", "abcdefghij", "", "", 0, 4)],
    ));
    out.push(v(
        "itxt-len-short",
        vec![text(2, "Short", "abcdefghij", "l", "k", 0, 4)],
    ));
    out.push(v(
        "itxt-len-zero",
        vec![text(3, "Zero", "abcdefghij", "l", "k", 0, 0)],
    ));
    out.push(v(
        "text-nul-inside",
        vec![text_bytes(-1, b"Nul", b"ab\0cd\0", b"", b"")],
    ));
    out.push(v(
        "itxt-nul-inside",
        vec![text_bytes(2, b"Nul", b"ab\0cd\0e", b"en", b"k")],
    ));
    out.push(v(
        "itxt-utf8",
        vec![text_bytes(
            2,
            b"Titel",
            "Zeichen: \u{e4}\u{f6}\u{fc} \u{20ac} \u{1f600}".as_bytes(),
            b"de-DE",
            "T\u{ef}tel".as_bytes(),
        )],
    ));
    out.push(v(
        "itxt-comp-utf8",
        vec![text_bytes(
            3,
            b"Titel",
            &"\u{e4}\u{f6}\u{fc} ".repeat(200).into_bytes(),
            b"x-klingon",
            b"k",
        )],
    ));
    out.push(v(
        "itxt-lang-bad",
        vec![
            text(2, "Lang", "t", "en US!", "key", 0, -1),
            text(2, "Lang2", "t", &"l".repeat(100), "key", 0, -1),
        ],
    ));
    out.push(v(
        "itxt-langkey-long",
        vec![text(2, "LK", "t", "en", &"k".repeat(300), 0, -1)],
    ));
    out.push(v(
        "text-latin1",
        vec![text_bytes(
            -1,
            b"Latin",
            &[0xe4, 0xf6, 0xfc, 0xdf, b' ', 0xa9],
            b"",
            b"",
        )],
    ));
    for (k, key) in [
        "",
        " ",
        "  x",
        "x  ",
        "a  b",
        "a b",
        "a\tb",
        "a\nb",
        "\u{7f}del",
        "a\u{e4}b",
        "ok-Key_1",
        &"x".repeat(79),
        &"x".repeat(80),
        &"x".repeat(81),
        &"x".repeat(300),
        "\u{a0}nbsp",
        "z\u{ff}",
        "a\u{80}b",
    ]
    .iter()
    .enumerate()
    {
        for comp in [-1i64, 0, 2, 3] {
            out.push(v(
                format!("textkey{k}-c{comp}"),
                vec![text_bytes(
                    comp,
                    key.as_bytes(),
                    b"value of the text chunk",
                    b"en",
                    b"Key",
                )],
            ));
        }
    }
    for k in 0..6usize {
        out.push(v(
            format!("text-many{k}"),
            (0..=k)
                .map(|j| {
                    text(
                        [-1i64, 0, 2, 3][j % 4],
                        &format!("Key{j}"),
                        &long[..60 + j * 40],
                        "en",
                        "kk",
                        0,
                        -1,
                    )
                })
                .collect(),
        ));
    }
    out.push(v(
        "text-direct-null",
        vec![op(OP_TEXT_DIRECT_NULL).ints(&[0])],
    ));
    out.push(v(
        "text-direct-null-n5",
        vec![op(OP_TEXT_DIRECT_NULL).ints(&[5])],
    ));
    out.push(v(
        "text-direct-null-neg",
        vec![op(OP_TEXT_DIRECT_NULL).ints(&[-1])],
    ));
    out.push(v(
        "text-compress-levels",
        vec![
            op(OP_TEXT_COMPRESSION_LEVEL).ints(&[9]),
            op(OP_TEXT_COMPRESSION_STRATEGY).ints(&[1]),
            op(OP_TEXT_COMPRESSION_WINDOW_BITS).ints(&[9]),
            op(OP_TEXT_COMPRESSION_MEM_LEVEL).ints(&[1]),
            text(0, "Z", &long, "", "", 0, -1),
            text(3, "I", &long, "en", "x", 0, -1),
        ],
    ));
    out.push(v(
        "text-compress-level0",
        vec![
            op(OP_TEXT_COMPRESSION_LEVEL).ints(&[0]),
            text(0, "Z", &long, "", "", 0, -1),
        ],
    ));
    out.push(v(
        "text-compress-bad",
        vec![
            op(OP_TEXT_COMPRESSION_LEVEL).ints(&[12]),
            op(OP_TEXT_COMPRESSION_STRATEGY).ints(&[9]),
            op(OP_TEXT_COMPRESSION_WINDOW_BITS).ints(&[3]),
            op(OP_TEXT_COMPRESSION_MEM_LEVEL).ints(&[0]),
            op(OP_TEXT_COMPRESSION_METHOD).ints(&[5]),
            text(0, "Z", &long, "", "", 0, -1),
        ],
    ));
    for lv in -1..=9i64 {
        for st in 0..=4i64 {
            out.push(v(
                format!("text-lvl{lv}-st{st}"),
                vec![
                    op(OP_TEXT_COMPRESSION_LEVEL).ints(&[lv]),
                    op(OP_TEXT_COMPRESSION_STRATEGY).ints(&[st]),
                    text(0, "Z", &long, "", "", 0, -1),
                    text(3, "I", &long, "en", "x", 0, -1),
                ],
            ));
        }
    }
    for wb in 8..=15i64 {
        for ml in [1i64, 5, 9] {
            out.push(v(
                format!("text-win{wb}-mem{ml}"),
                vec![
                    op(OP_TEXT_COMPRESSION_WINDOW_BITS).ints(&[wb]),
                    op(OP_TEXT_COMPRESSION_MEM_LEVEL).ints(&[ml]),
                    text(0, "Z", &long, "", "", 0, -1),
                ],
            ));
        }
    }
    // text chunks written after the image data
    out.push(ve(
        "end-text",
        vec![
            text(-1, "After", "written after the IDAT", "", "", 0, -1),
            text(0, "AfterZ", &long, "", "", 0, -1),
            text(3, "AfterI", &long, "en", "x", 0, -1),
        ],
    ));
    out.push(ve("end-time", vec![time(2024, 5, 17, 13, 44, 7)]));
    out.push(ve("end-time-bad", vec![time(2024, 13, 17, 13, 44, 7)]));
    out.push(ve(
        "end-exif",
        vec![op(OP_EXIF)
            .ints(&[-1])
            .blob(b"II*\0\x08\0\0\0\0\0".to_vec())],
    ));
    out.push(ve(
        "end-unknown",
        vec![
            unknown(b"teSt", b"trailing", 8),
            unknown(b"TeSt", b"unsafe", 8),
        ],
    ));
    out.push(ve(
        "end-unknown-badloc",
        vec![unknown(b"teSt", b"trailing", 2)],
    ));
    out.push(ve(
        "end-gama-ignored",
        vec![
            op(OP_GAMA_FIXED).ints(&[45455]),
            op(OP_PHYS).ints(&[1, 2, 1]),
        ],
    ));
    out.push(ve(
        "end-many",
        vec![
            text(-1, "A", "1", "", "", 0, -1),
            time(1999, 12, 31, 23, 59, 60),
            unknown(b"zzZz", b"", 8),
            text(2, "B", "2", "x", "y", 0, -1),
        ],
    ));
    // ---- tIME -------------------------------------------------------------------------------------------------------
    for (y, mo, d, h, mi, s) in [
        (2024, 5, 17, 13, 44, 7),
        (1970, 1, 1, 0, 0, 0),
        (2000, 2, 29, 23, 59, 60),
        (65535, 12, 31, 23, 59, 60),
        (2024, 0, 1, 0, 0, 0),
        (2024, 13, 1, 0, 0, 0),
        (2024, 1, 0, 0, 0, 0),
        (2024, 1, 32, 0, 0, 0),
        (2024, 1, 1, 24, 0, 0),
        (2024, 1, 1, 0, 60, 0),
        (2024, 1, 1, 0, 0, 61),
        (70000, 1, 1, 0, 0, 0),
        (-1, 1, 1, 0, 0, 0),
        (2024, 255, 255, 255, 255, 255),
    ] {
        out.push(v(
            format!("time-{y}-{mo}-{d}-{h}-{mi}-{s}"),
            vec![time(y, mo, d, h, mi, s)],
        ));
    }
    // ---- hIST -------------------------------------------------------------------------------------------------------
    for n in [0usize, 1, 3, 4, 16, 255, 256] {
        out.push(v(
            format!("hist-n{n}"),
            vec![
                plte_op(
                    &(0..(n.max(1)) * 3)
                        .map(|k| (k * 5) as u8)
                        .collect::<Vec<u8>>(),
                ),
                op(OP_HIST).blob(le16s(
                    &(0..n as u16).map(|k| k * 9 + 1).collect::<Vec<u16>>(),
                )),
            ],
        ));
    }
    out.push(v(
        "hist-no-plte",
        vec![op(OP_HIST).blob(le16s(&[1, 2, 3, 4]))],
    ));
    // ---- oFFs / pHYs / sCAL / pCAL -----------------------------------------------------------------------------
    for (x, y, u) in [
        (0, 0, 0),
        (10, -20, 1),
        (i32::MAX as i64, i32::MIN as i64, 1),
        (5, 6, 2),
        (5, 6, -1),
        (1, 1, 255),
    ] {
        out.push(v(
            format!("offs-{x}-{y}-{u}"),
            vec![op(OP_OFFS).ints(&[x, y, u])],
        ));
    }
    for (x, y, u) in [
        (0, 0, 0),
        (2835, 2835, 1),
        (4294967295, 4294967295, 1),
        (1, 1, 2),
        (1, 1, -1),
        (72, 96, 0),
        (0, 5, 1),
        (5, 0, 1),
    ] {
        out.push(v(
            format!("phys-{x}-{y}-{u}"),
            vec![op(OP_PHYS).ints(&[x, y, u])],
        ));
    }
    for (u, w, h) in [
        (1i64, 0.0254f64, 0.0127f64),
        (2, 8.5, 11.0),
        (1, 1e-10, 1e10),
        (0, 1.0, 1.0),
        (3, 1.0, 1.0),
        (1, 0.0, 1.0),
        (1, 1.0, -1.0),
        (1, f64::NAN, 1.0),
        (1, 1.0, f64::INFINITY),
        (1, 123456789.123_456_79, 0.000001234),
    ] {
        out.push(v(
            format!("scal-{u}-{w}-{h}"),
            vec![op(OP_SCAL).ints(&[u]).dbls(&[w, h])],
        ));
    }
    for (u, w, h) in [
        (1i64, 100000i64, 50000i64),
        (2, 1, 1),
        (1, 0, 5),
        (1, -5, 5),
        (0, 1, 1),
        (1, i32::MAX as i64, 1),
    ] {
        out.push(v(
            format!("scal-fixed-{u}-{w}-{h}"),
            vec![op(OP_SCAL_FIXED).ints(&[u, w, h])],
        ));
    }
    for (u, w, h) in [
        (1i64, "0.0254", "0.0127"),
        (2, "8.5", "11"),
        (1, "1e-3", "2E+4"),
        (1, "", "1"),
        (1, "1", ""),
        (1, "abc", "1"),
        (1, "-1", "1"),
        (1, "0", "1"),
        (1, "1.", ".5"),
        (1, "1.5.5", "1"),
        (1, "+1", "1"),
        (1, "1e", "1"),
        (1, "  1", "1"),
        (1, "1 ", "1"),
        (3, "1", "1"),
        (0, "1", "1"),
    ] {
        out.push(v(format!("scal-s-{u}-{w}-{h}"), vec![scal_s(u, w, h)]));
    }
    out.push(v(
        "pcal-linear",
        vec![pcal("Example", 0, 4095, 0, "units", &["-100.5", "250"])],
    ));
    out.push(v(
        "pcal-exp",
        vec![pcal("Example", 0, 4095, 1, "u", &["0", "1", "2.5"])],
    ));
    out.push(v(
        "pcal-base",
        vec![pcal("Example", -5, 65535, 2, "u", &["1", "2", "3"])],
    ));
    out.push(v(
        "pcal-hyper",
        vec![pcal("Example", 0, 255, 3, "m", &["1", "2", "3", "4"])],
    ));
    out.push(v(
        "pcal-x0-eq-x1",
        vec![pcal("Example", 5, 5, 0, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-badtype",
        vec![pcal("Example", 0, 5, 4, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-negtype",
        vec![pcal("Example", 0, 5, -1, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-wrong-nparams",
        vec![pcal("Example", 0, 255, 1, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-extra-nparams",
        vec![pcal("Example", 0, 255, 0, "u", &["1", "2", "3"])],
    ));
    out.push(v(
        "pcal-bad-param",
        vec![pcal("Example", 0, 255, 0, "u", &["1.5x", "2"])],
    ));
    out.push(v(
        "pcal-empty-param",
        vec![pcal("Example", 0, 255, 0, "u", &["", "2"])],
    ));
    out.push(v(
        "pcal-empty-units",
        vec![pcal("Example", 0, 255, 0, "", &["1", "2"])],
    ));
    out.push(v(
        "pcal-empty-purpose",
        vec![pcal("", 0, 255, 0, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-long-purpose",
        vec![pcal(&"p".repeat(100), 0, 255, 0, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-purpose-spaces",
        vec![pcal("  a  b ", 0, 255, 0, "u", &["1", "2"])],
    ));
    out.push(v(
        "pcal-long-params",
        vec![pcal(
            "Example",
            0,
            255,
            1,
            "u",
            &[&"9".repeat(200), "2", "3"],
        )],
    ));
    // ---- cICP / cLLI / mDCV / eXIf -------------------------------------------------------------------------------
    for (cp, tc, mc, fr) in [
        (1, 13, 0, 1),
        (9, 16, 0, 1),
        (12, 18, 0, 0),
        (1, 1, 1, 0),
        (1, 13, 0, 2),
        (0, 0, 0, 0),
        (255, 255, 255, 255),
        (1, 13, 5, 1),
        (22, 14, 0, 1),
    ] {
        out.push(v(
            format!("cicp-{cp}-{tc}-{mc}-{fr}"),
            vec![op(OP_CICP).ints(&[cp, tc, mc, fr])],
        ));
    }
    // (when both values overflow, which of the two errors is reported depends on the C compiler's evaluation
    // order of the arguments of png_set_cLLI: only one overflowing value per case)
    for (a, b) in [
        (1000.0f64, 400.0f64),
        (0.0, 0.0),
        (4000.0, 1000.0),
        (1e9, 1.0),
        (1.0, 1e9),
        (-1.0, 1.0),
        (1.0, -1.0),
        (6553.5, 0.0001),
        (429496.7295, 1.0),
        (1.0, 429496.7295),
        (429497.0, 1.0),
    ] {
        out.push(v(format!("clli-{a}-{b}"), vec![op(OP_CLLI).dbls(&[a, b])]));
    }
    for (a, b) in [
        (10_000_000i64, 4_000_000i64),
        (0, 0),
        (4294967295, 4294967295),
        (1, 1),
    ] {
        out.push(v(
            format!("clli-fixed-{a}-{b}"),
            vec![op(OP_CLLI_FIXED).ints(&[a, b])],
        ));
    }
    out.push(v(
        "mdcv-p3",
        vec![op(OP_MDCV).dbls(&[
            0.3127, 0.329, 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 1000.0, 0.0001,
        ])],
    ));
    out.push(v("mdcv-zero", vec![op(OP_MDCV).dbls(&[0.0; 10])]));
    out.push(v(
        "mdcv-neg",
        vec![op(OP_MDCV).dbls(&[
            -0.3127, 0.329, 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 1000.0, 0.0001,
        ])],
    ));
    out.push(v(
        "mdcv-big",
        vec![op(OP_MDCV).dbls(&[
            3.0, 0.329, 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 1e12, 0.0001,
        ])],
    ));
    out.push(v(
        "mdcv-fixed",
        vec![op(OP_MDCV_FIXED).ints(&[
            31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000, 10_000_000, 1,
        ])],
    ));
    out.push(v(
        "mdcv-fixed-bad",
        vec![op(OP_MDCV_FIXED).ints(&[
            -1, 32900, 68000, 32000, 26500, 69000, 15000, 6000, 10_000_000, 1,
        ])],
    ));
    out.push(v(
        "mdcv-fixed-big",
        vec![op(OP_MDCV_FIXED).ints(&[
            70000, 32900, 68000, 32000, 26500, 69000, 15000, 6000, 4294967295, 4294967295,
        ])],
    ));
    for (nm, data) in [
        ("tiff-le", b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()),
        ("tiff-be", b"MM\0*\0\0\0\x08\0\0\0\0\0\0".to_vec()),
        ("bad-header", b"XXXXXXXX".to_vec()),
        ("two", vec![b'I', b'I']),
        ("one", vec![b'I']),
        ("empty", vec![]),
        ("big", (0..5000u32).map(|k| (k * 7) as u8).collect()),
        ("odd-len", b"II*\0\x08\0\0".to_vec()),
    ] {
        out.push(v(
            format!("exif-{nm}"),
            vec![op(OP_EXIF).ints(&[-1]).blob(data.clone())],
        ));
    }
    out.push(v(
        "exif-len-shorter",
        vec![op(OP_EXIF).ints(&[6]).blob(b"II*\0\x08\0\0\0\0\0".to_vec())],
    ));
    out.push(v(
        "exif-len-zero",
        vec![op(OP_EXIF).ints(&[0]).blob(b"II*\0\x08\0\0\0\0\0".to_vec())],
    ));
    out.push(v("exif-old", vec![op(OP_EXIF_OLD)]));
    // ---- unknown chunks ----------------------------------------------------------------------------------------
    for loc in [1i64, 2, 8, 3, 9, 10, 11, 0, 4, 16, 255, -1] {
        out.push(v(
            format!("unk-loc{loc}"),
            vec![unknown(b"teSt", b"some data", loc)],
        ));
        out.push(v(
            format!("unk-unsafe-loc{loc}"),
            vec![unknown(b"TEST", b"some data", loc)],
        ));
    }
    for (nm, name) in [
        ("lower-reserved", b"tesT"),
        ("ihdr", b"IHDR"),
        ("plte", b"PLTE"),
        ("idat", b"IDAT"),
        ("iend", b"IEND"),
        ("text", b"tEXt"),
        ("gama", b"gAMA"),
        ("digit", b"te5t"),
        ("sp", b"te t"),
        ("hi", b"t\xe9st"),
    ] {
        out.push(v(format!("unk-name-{nm}"), vec![unknown(name, b"abc", 1)]));
    }
    out.push(v("unk-empty-data", vec![unknown(b"teSt", b"", 2)]));
    out.push(v(
        "unk-big-data",
        vec![unknown(
            b"teSt",
            &(0..20000u32).map(|k| (k * 13) as u8).collect::<Vec<u8>>(),
            2,
        )],
    ));
    out.push(v(
        "unk-multiple",
        vec![
            unknown(b"aaAa", b"1", 1),
            unknown(b"bbBb", b"2", 2),
            unknown(b"ccCc", b"3", 8),
            unknown(b"AAAA", b"4", 1),
            unknown(b"BBBB", b"5", 2),
        ],
    ));
    out.push(v(
        "unk-relocate",
        vec![
            unknown(b"aaAa", b"1", 1),
            op(OP_UNKNOWN_LOCATION).ints(&[0, 2]),
        ],
    ));
    out.push(v(
        "unk-relocate-bad",
        vec![
            unknown(b"aaAa", b"1", 1),
            op(OP_UNKNOWN_LOCATION).ints(&[5, 2]),
        ],
    ));
    out.push(v(
        "unk-relocate-badloc",
        vec![
            unknown(b"aaAa", b"1", 1),
            op(OP_UNKNOWN_LOCATION).ints(&[0, 77]),
        ],
    ));
    for keep in [0i64, 1, 2, 3, 4, 9] {
        out.push(v(
            format!("unk-keep{keep}"),
            vec![
                op(OP_KEEP_UNKNOWN).ints(&[keep]),
                unknown(b"aaAa", b"safe", 1),
                unknown(b"AAAA", b"unsafe", 2),
                unknown(b"vpAg", b"safe2", 8),
            ],
        ));
        let mut list = Vec::new();
        list.extend_from_slice(b"aaAa\0");
        out.push(v(
            format!("unk-keep-list{keep}"),
            vec![
                op(OP_KEEP_UNKNOWN).ints(&[keep]).blob(list),
                unknown(b"aaAa", b"safe", 1),
                unknown(b"bbBb", b"b", 2),
                unknown(b"AAAA", b"unsafe", 2),
            ],
        ));
    }
    // png_set_keep_unknown_chunks for known chunks: suppresses their writing
    for (nm, name) in [
        ("gAMA", b"gAMA\0"),
        ("tEXt", b"tEXt\0"),
        ("pHYs", b"pHYs\0"),
        ("tIME", b"tIME\0"),
        ("sBIT", b"sBIT\0"),
        ("PLTE", b"PLTE\0"),
        ("iCCP", b"iCCP\0"),
        ("bKGD", b"bKGD\0"),
        ("eXIf", b"eXIf\0"),
        ("sRGB", b"sRGB\0"),
        ("cHRM", b"cHRM\0"),
        ("zTXt", b"zTXt\0"),
        ("iTXt", b"iTXt\0"),
    ] {
        out.push(v(
            format!("keep-known-{nm}"),
            vec![
                op(OP_KEEP_UNKNOWN).ints(&[1]).blob(name.to_vec()),
                op(OP_GAMA_FIXED).ints(&[45455]),
                op(OP_PHYS).ints(&[1, 1, 1]),
                time(2000, 1, 1, 1, 1, 1),
                text(-1, "k", "v", "", "", 0, -1),
                text(0, "z", "zz", "", "", 0, -1),
                text(2, "i", "ii", "l", "k", 0, -1),
                sbit(1, 1, 1, 1, 1),
                bkgd_op(0, 1, 1, 1, 1),
                op(OP_EXIF)
                    .ints(&[-1])
                    .blob(b"II*\0\x08\0\0\0\0\0".to_vec()),
                op(OP_SRGB).ints(&[0]),
                op(OP_CHRM_FIXED).ints(&[31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000]),
            ],
        ));
    }
    // ---- png_set_invalid: suppress chunks that were set -----------------------------------------------------------
    let setall = || {
        vec![
            op(OP_GAMA_FIXED).ints(&[45455]),
            sbit(1, 1, 1, 1, 1),
            op(OP_CHRM_FIXED).ints(&[31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000]),
            bkgd_op(0, 1, 1, 1, 1),
            op(OP_PHYS).ints(&[2835, 2835, 1]),
            op(OP_OFFS).ints(&[1, 2, 1]),
            time(2001, 2, 3, 4, 5, 6),
            pcal("Example", 0, 255, 0, "u", &["1", "2"]),
            op(OP_SRGB).ints(&[0]),
            splt("s", 8, &[[1, 2, 3, 4, 5]]),
            op(OP_SCAL).ints(&[1]).dbls(&[1.0, 2.0]),
            op(OP_EXIF)
                .ints(&[-1])
                .blob(b"II*\0\x08\0\0\0\0\0".to_vec()),
            op(OP_CICP).ints(&[1, 13, 0, 1]),
            op(OP_CLLI_FIXED).ints(&[1000, 400]),
            op(OP_MDCV_FIXED).ints(&[
                31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000, 10_000_000, 1,
            ]),
        ]
    };
    out.push(v("setall", setall()));
    for bit in 0..24u32 {
        let mut o = setall();
        o.push(op(OP_INVALID).ints(&[1i64 << bit]));
        out.push(v(format!("invalid-bit{bit}"), o));
    }
    let mut o = setall();
    o.push(op(OP_INVALID).ints(&[0x1ffff]));
    out.push(v("invalid-all", o));
    out
}

/// Formats and sizes the chunk variants are written with: all colour types, a few depths each.
fn bases(small: bool) -> Vec<Src> {
    let mut v = Vec::new();
    for (k, &(ct, bd)) in VALID_COMBOS.iter().enumerate() {
        if small
            && !matches!(
                (ct, bd),
                (0, 8) | (2, 8) | (3, 8) | (3, 2) | (4, 8) | (6, 16) | (0, 1) | (2, 16)
            )
        {
            continue;
        }
        v.push(synth(6, 5, ct, bd, 1, 0x9000 + k as u64));
    }
    v
}

fn build(src: &Src, var: &Var, rng: &mut Rng) -> WriteCase {
    let mut c = src.case();
    match var.at {
        At::Info => c.info_ops.extend(var.ops.iter().cloned()),
        At::End => c.end_ops.extend(var.ops.iter().cloned()),
    }
    if rng.below(5) == 0 {
        c.interlace = 1;
        c.after_ops.push(op(OP_INTERLACE_HANDLING));
    }
    c
}

#[test]
fn write_chunks_all_variants() {
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x1357_9bdf_0001);
    for src in bases(false) {
        for var in variants(src.ct, src.bd) {
            // The full matrix for the 8 representative formats, a sample for the remaining ones.
            let full = matches!(
                (src.ct, src.bd),
                (0, 8) | (2, 8) | (3, 8) | (3, 2) | (4, 8) | (6, 16) | (0, 1) | (2, 16)
            );
            if !full && rng.below(3) != 0 {
                continue;
            }
            let c = build(&src, &var, &mut rng);
            cases.push((format!("chunk {} ct{}bd{}", var.name, src.ct, src.bd), c));
        }
    }
    run_write("write_chunks_all_variants", cases, 50);
}

#[test]
fn write_chunks_without_plte_and_ihdr_corner_cases() {
    // palette-image / PLTE interplay and IHDR-level problems
    let mut cases: NamedW = Vec::new();
    for bd in [1, 2, 4, 8] {
        let s = synth(7, 3, 3, bd, 0, 0xa000);
        let full = 1usize << bd;
        // no PLTE at all
        let mut c = s.case();
        c.info_ops.clear();
        cases.push((format!("no-plte bd{bd}"), c));
        // palette sizes around the legal range for the bit depth
        for n in [0usize, 1, full / 2, full - 1, full, full + 1, 255, 256, 257] {
            let mut c = s.case();
            c.info_ops = vec![plte_op(
                &(0..n * 3).map(|k| (k * 3) as u8).collect::<Vec<u8>>(),
            )];
            cases.push((format!("plte-size{n} bd{bd}"), c));
            let mut c = s.case();
            c.info_ops = vec![plte_op(
                &(0..n * 3).map(|k| (k * 3) as u8).collect::<Vec<u8>>(),
            )];
            c.png_ops.push(op(OP_CHECK_INVALID_INDEX).ints(&[0]));
            cases.push((format!("plte-size{n}-nocheck bd{bd}"), c));
        }
        // PLTE after/instead set late: set after png_write_info is too late, set before IHDR is overwritten?
        let mut c = s.case();
        c.png_ops.push(plte_op(&[1, 2, 3, 4, 5, 6]));
        cases.push((format!("plte-before-ihdr bd{bd}"), c));
        // trns/hist/bkgd without a palette
        let mut c = s.case();
        c.info_ops = vec![
            trns_palette_op(&[1, 2, 3]),
            bkgd_op(2, 0, 0, 0, 0),
            op(OP_HIST).blob(le16s(&[1, 2, 3])),
        ];
        cases.push((format!("no-plte-but-trns bd{bd}"), c));
    }
    // IHDR parameter errors: widths/heights/depths/colour types/compression/filter/interlace
    for (ct, bd) in [
        (0, 8),
        (2, 8),
        (3, 8),
        (4, 8),
        (6, 8),
        (0, 1),
        (2, 16),
        (3, 4),
    ] {
        for (nm, w, h, ctt, bdd, il, cm, ft) in [
            ("ok", 4u32, 4u32, ct, bd, 0, 0, 0),
            ("w0", 0, 4, ct, bd, 0, 0, 0),
            ("h0", 4, 0, ct, bd, 0, 0, 0),
            ("w-huge", 0x7fff_ffff, 1, ct, bd, 0, 0, 0),
            ("w-over", 0x8000_0000, 1, ct, bd, 0, 0, 0),
            ("w-max", u32::MAX, 1, ct, bd, 0, 0, 0),
            ("h-huge", 1, 0x7fff_ffff, ct, bd, 0, 0, 0),
            ("w-1M", 1_000_001, 1, ct, bd, 0, 0, 0),
            ("hw-product", 100_000, 100_000, ct, bd, 0, 0, 0),
            ("bd0", 4, 4, ct, 0, 0, 0, 0),
            ("bd3", 4, 4, ct, 3, 0, 0, 0),
            ("bd5", 4, 4, ct, 5, 0, 0, 0),
            ("bd32", 4, 4, ct, 32, 0, 0, 0),
            ("bd-1", 4, 4, ct, -1, 0, 0, 0),
            ("ct1", 4, 4, 1, bd, 0, 0, 0),
            ("ct5", 4, 4, 5, bd, 0, 0, 0),
            ("ct7", 4, 4, 7, bd, 0, 0, 0),
            ("ct-1", 4, 4, -1, bd, 0, 0, 0),
            ("il2", 4, 4, ct, bd, 2, 0, 0),
            ("il-1", 4, 4, ct, bd, -1, 0, 0),
            ("cm1", 4, 4, ct, bd, 0, 1, 0),
            ("cm8", 4, 4, ct, bd, 0, 8, 0),
            ("ft1", 4, 4, ct, bd, 0, 0, 1),
            ("ft64", 4, 4, ct, bd, 0, 0, 64),
            ("ft-1", 4, 4, ct, bd, 0, 0, -1),
            ("ct2-bd1", 4, 4, 2, 1, 0, 0, 0),
            ("ct2-bd2", 4, 4, 2, 2, 0, 0, 0),
            ("ct2-bd4", 4, 4, 2, 4, 0, 0, 0),
            ("ct3-bd16", 4, 4, 3, 16, 0, 0, 0),
            ("ct4-bd1", 4, 4, 4, 1, 0, 0, 0),
            ("ct4-bd4", 4, 4, 4, 4, 0, 0, 0),
            ("ct6-bd2", 4, 4, 6, 2, 0, 0, 0),
            ("ct0-bd16", 4, 4, 0, 16, 0, 0, 0),
        ] {
            let mut c = WriteCase {
                width: w,
                height: h,
                color_type: ctt,
                bit_depth: bdd,
                interlace: il,
                compression: cm,
                filter: ft,
                pix: vec![0x5a; 4 * 8 * 4],
                row_stride: 16,
                ..Default::default()
            };
            if ctt == 3 {
                c.info_ops
                    .push(plte_op(&[0, 0, 0, 255, 255, 255, 9, 9, 9, 1, 2, 3]));
            }
            // Never let the C driver allocate or read a huge image: rows are sized by row_stride (zero padded), the
            // height is clamped; only widths the library rejects (> 1M) may have a stride that does not fit.
            if h > 100 {
                c.height = 1;
            }
            if w <= 200_000 && bdd > 0 && (0..=6).contains(&ctt) {
                c.row_stride = rowbytes(w, ctt, bdd);
            }
            cases.push((format!("ihdr-{nm} ct{ct}bd{bd}"), c));
        }
    }
    // png_write_info called without png_set_IHDR
    for (ct, bd) in [(2, 8), (3, 8)] {
        let mut c = synth(3, 3, ct, bd, 0, 0xb000).case();
        c.flags |= WF_NO_IHDR;
        cases.push((format!("no-ihdr ct{ct}"), c));
    }
    run_write("write_chunks_without_plte_and_ihdr_corner_cases", cases, 10);
}

fn combined(what: &str, only_ok: bool, count: usize, seed: u64, min_done: usize) {
    // Random sets of chunk variants written together (order of the chunks, interaction warnings), random formats,
    // text/zlib parameters and write modes. With `only_ok` the variants are those that complete when written alone, so
    // most combinations complete too and the chunk writers' interplay (not the first error) is what is compared.
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(seed);
    let srcs = bases(false);
    let mut pool: Vec<Vec<Var>> = Vec::new();
    for s in srcs.iter() {
        // hIST variants are left out of the combinations: a PLTE set after a hIST with a larger palette makes the C
        // library write uninitialised heap bytes as the extra histogram entries (non-deterministic, not comparable).
        let all: Vec<Var> = variants(s.ct, s.bd)
            .into_iter()
            .filter(|x| !x.name.starts_with("hist-"))
            .collect();
        let vars: Vec<Var> = if only_ok {
            all.into_iter()
                .filter(|var| {
                    let mut r = Rng(1);
                    let c = build(s, var, &mut r);
                    write_session(png_difftest::cases::oracle_variant(), &c)
                        .trace
                        .contains("\nDONE\n")
                })
                .collect()
        } else {
            all
        };
        pool.push(vars);
    }
    for n in 0..count {
        let k = rng.below(srcs.len() as u64) as usize;
        let vars = &pool[k];
        let cnt = 2 + rng.below(8) as usize;
        let mut c = srcs[k].case();
        let mut names = Vec::new();
        for _ in 0..cnt {
            let var = &vars[rng.below(vars.len() as u64) as usize];
            names.push(var.name.clone());
            match var.at {
                At::Info => c.info_ops.extend(var.ops.iter().cloned()),
                At::End => c.end_ops.extend(var.ops.iter().cloned()),
            }
        }
        c.interlace = rng.below(2) as i32;
        if c.interlace == 1 {
            c.after_ops.push(op(OP_INTERLACE_HANDLING));
        }
        c.mode = [WM_ROWS, WM_IMAGE, WM_ROWS_BULK][rng.below(3) as usize];
        c.arg = 2;
        match rng.below(8) {
            0 => c.flags |= WF_END_NULL,
            1 => c.flags |= WF_INFO_AS_END,
            2 => c.flags |= WF_NO_END,
            _ => {}
        }
        if rng.below(4) == 0 {
            c.png_ops.push(complevel(rng.below(10) as i64));
        }
        cases.push((
            format!(
                "{what}{n} ct{}bd{} [{}]",
                srcs[k].ct,
                srcs[k].bd,
                names.join(", ")
            ),
            c,
        ));
    }
    run_write(what, cases, min_done);
}

#[test]
fn write_chunks_combined_random() {
    combined(
        "write_chunks_combined_random",
        false,
        1500,
        0xdead_beef_4242,
        10,
    );
}

#[test]
fn write_chunks_combined_valid_random() {
    combined(
        "write_chunks_combined_valid_random",
        true,
        4000,
        0xdead_beef_9999,
        50,
    );
}

#[test]
fn write_chunks_from_corpus_files() {
    // the chunks PngSuite/testpngs files carry, rewritten with the original pixels
    let mut cases: NamedW = Vec::new();
    let mut rng = Rng(0x2468_ace0);
    for s in corpus_sources() {
        for il in [0, 1] {
            let mut c = s.case_meta();
            c.interlace = il;
            if il == 1 {
                c.after_ops.push(op(OP_INTERLACE_HANDLING));
            }
            c.end_ops.push(time(2020, 6, 1, 12, 0, 0));
            c.end_ops
                .push(text_op(0, "Software", "libpng-rs difftest", "", ""));
            c.flags |= [0, WF_INFO_AS_END, 0][rng.below(3) as usize];
            cases.push((format!("corpus-chunks {} il{il}", s.name), c));
        }
    }
    run_write("write_chunks_from_corpus_files", cases, 80);
}
