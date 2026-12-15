//! The `contrib/pngminim` feature-set smoke programs: Rust ports versus a C program that uses the same API subset,
//! linked (a) against the full C oracle libpng and (b) against the REAL minimal C libpng built from the pngminim
//! makefiles / pngusr.dfa / pngusr.h.
mod support_examples;
use support_examples::*;

fn src() -> std::path::PathBuf {
    root().join("crates/png-progs/tests/c/pngminim.c")
}

macro_rules! rs_exe {
    ($n:literal) => {
        std::path::PathBuf::from(env!(concat!("CARGO_BIN_EXE_", $n)))
    };
}

fn one(name: &str) -> Vec<u8> {
    corpus()
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no corpus file {name}"))
        .1
}

fn sample() -> Vec<(String, Vec<u8>)> {
    [
        "basn0g01.png",
        "basn0g16.png",
        "basn2c08.png",
        "basn2c16.png",
        "basn3p04.png",
        "basn3p08.png",
        "basn4a08.png",
        "basn4a16.png",
        "basn6a08.png",
        "basn6a16.png",
        "ibasn0g16.png",
        "ibasn3p08.png",
        "ibasn4a16.png",
        "ibasn6a08.png",
        "iftp1n3p08.png",
        "ftbbn3p08.png",
        "ftbwn0g16.png",
        "palette-4-1.8-tRNS.png",
        "gray-alpha-16-sRGB.png",
        "rgb-16-linear-tRNS.png",
        "ch1n3p04.png",
        "pngtest.png",
    ]
    .iter()
    .map(|n| (n.to_string(), one(n)))
    .collect()
}

/// The minimal libraries compile out most ancillary chunk readers (tRNS included), so the full C library only agrees
/// on inputs without a tRNS chunk; tRNS inputs are compared against the real minimal library only.
fn has_trns(data: &[u8]) -> bool {
    data.windows(4).any(|w| w == b"tRNS")
}

/// The minimal libraries are built without error and warning message text, so stderr is not compared against them.
fn no_stderr() -> Cmp<'static> {
    Cmp {
        stderr: false,
        norm: None,
    }
}

#[test]
fn decoder_vs_full_c() {
    let c = build_c("pngminim_decoder_full", &[src()], &["-DPROG_DECODER"]);
    let rs = rs_exe!("pngminim_decoder");
    let d = Diff { c: &c, rs: &rs };
    for (name, data) in corpus().into_iter().filter(|(_, d)| !has_trns(d)) {
        d.check(&name, &["in.png", "out.dump"], &[("in.png", &data)], &[]);
    }
    for (seed, (name, data)) in (1u32..).zip(sample().into_iter().filter(|(_, d)| !has_trns(d))) {
        for (tag, dm) in damaged(&data, seed) {
            d.check(
                &format!("{name}/{tag}"),
                &["in.png", "out.dump"],
                &[("in.png", &dm)],
                &[],
            );
        }
    }
    d.check("missing", &["nothere.png", "out.dump"], &[], &[]);
    d.check("empty", &["in.png", "out.dump"], &[("in.png", b"")], &[]);
}

#[test]
fn decoder_vs_minimal_c() {
    let lib = minimal_lib("decoder");
    let c = build_c_minimal("pngminim_decoder_min", &src(), "PROG_DECODER", &lib);
    let rs = rs_exe!("pngminim_decoder");
    let d = Diff { c: &c, rs: &rs };
    let cmp = no_stderr();
    let mut compared = 0;
    for (name, data) in corpus() {
        d.check_cmp(
            &name,
            &["in.png", "out.dump"],
            &[("in.png", &data)],
            &[],
            None,
            &cmp,
        );
        compared += 1;
    }
    for (seed, (name, data)) in (1u32..).zip(sample()) {
        for (tag, dm) in damaged(&data, seed) {
            d.check_cmp(
                &format!("{name}/{tag}"),
                &["in.png", "out.dump"],
                &[("in.png", &dm)],
                &[],
                None,
                &cmp,
            );
        }
    }
    d.check_cmp(
        "missing",
        &["nothere.png", "out.dump"],
        &[],
        &[],
        None,
        &cmp,
    );
    d.check_cmp(
        "empty",
        &["in.png", "out.dump"],
        &[("in.png", b"")],
        &[],
        None,
        &cmp,
    );
    assert!(compared > 100);
}

/// A PNG as a list of (chunk type, data) with all IDAT data joined and its 2-byte zlib header (CMF/FLG) dropped.
/// libpng rewrites that header for small images only when `PNG_WRITE_OPTIMIZE_CMF_SUPPORTED` is compiled in, which the
/// minimal encoder configuration (`everything = off`) is not; everything else must be identical.
fn normalized(png: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut idat = Vec::new();
    let mut p = 8;
    while p + 12 <= png.len() {
        let len = u32::from_be_bytes(png[p..p + 4].try_into().unwrap()) as usize;
        let kind = png[p + 4..p + 8].to_vec();
        let data = png[p + 8..(p + 8 + len).min(png.len())].to_vec();
        if kind == b"IDAT" {
            idat.extend_from_slice(&data);
        } else {
            if !idat.is_empty() {
                let skip = 2.min(idat.len());
                out.push((b"IDAT".to_vec(), idat.split_off(0)[skip..].to_vec()));
            }
            out.push((kind, data));
        }
        p += 12 + len;
    }
    if !idat.is_empty() {
        out.push((b"IDAT".to_vec(), idat[2.min(idat.len())..].to_vec()));
    }
    out
}

#[test]
fn encoder_vs_full_and_minimal_c() {
    let full = build_c("pngminim_encoder_full", &[src()], &["-DPROG_ENCODER"]);
    let lib = minimal_lib("encoder");
    let min = build_c_minimal("pngminim_encoder_min", &src(), "PROG_ENCODER", &lib);
    let rs = rs_exe!("pngminim_encoder");
    let combos: &[(&str, &str)] = &[
        ("0", "1"),
        ("0", "2"),
        ("0", "4"),
        ("0", "8"),
        ("0", "16"),
        ("2", "8"),
        ("2", "16"),
        ("3", "1"),
        ("3", "2"),
        ("3", "4"),
        ("3", "8"),
        ("4", "8"),
        ("4", "16"),
        ("6", "8"),
        ("6", "16"),
        ("3", "16"),
        ("2", "4"),
        ("5", "8"),
    ];
    let mut cases: Vec<(String, Vec<&str>)> = Vec::new();
    for (color, depth) in combos {
        for (w, h) in [
            ("1", "1"),
            ("7", "5"),
            ("33", "17"),
            ("0", "4"),
            ("4", "0"),
            ("300", "40"),
        ] {
            for xf in ["", "i", "p", "ip"] {
                cases.push((
                    format!("c={color} d={depth} {w}x{h} xf={xf}"),
                    vec![w, h, color, depth, xf, "out.png"],
                ));
            }
        }
    }
    cases.push((
        "bad dir".into(),
        vec!["4", "4", "2", "8", "", "nodir/out.png"],
    ));

    // against the full C library: byte identical (minus 16-bit samples, which the minimal library cannot write)
    let d = Diff { c: &full, rs: &rs };
    for (label, a) in cases.iter().filter(|(_, a)| a[3] != "16") {
        d.check(label, a, &[], &[]);
    }

    // against the real minimal C library: identical up to the zlib header of the IDAT stream
    let mut same_exact = 0;
    for (label, a) in &cases {
        let c = run_in_scratch(&min, a, &[], &[], None);
        let r = run_in_scratch(&rs, a, &[], &[], None);
        assert_eq!(
            (&c.stdout, c.status),
            (&r.stdout, r.status),
            "[{label}] {a:?}"
        );
        match (c.files.get("out.png"), r.files.get("out.png")) {
            (Some(Some(x)), Some(Some(y))) => {
                if x == y {
                    same_exact += 1;
                }
                assert_eq!(
                    normalized(x),
                    normalized(y),
                    "[{label}] {a:?}: PNG chunks differ beyond the zlib header"
                );
            }
            (x, y) => assert_eq!(x, y, "[{label}] {a:?}"),
        }
    }
    assert!(same_exact > 0);
}

#[test]
fn preader_vs_full_and_minimal_c() {
    let full = build_c("pngminim_preader_full", &[src()], &["-DPROG_PREADER"]);
    let lib = minimal_lib("preader");
    let min = build_c_minimal("pngminim_preader_min", &src(), "PROG_PREADER", &lib);
    let rs = rs_exe!("pngminim_preader");
    let strict = Cmp::default();
    for (c, cmp, skip_trns) in [(&full, &strict, true), (&min, &no_stderr(), false)] {
        let d = Diff { c, rs: &rs };
        let ok = |data: &[u8]| !(skip_trns && has_trns(data));
        for (name, data) in corpus().into_iter().filter(|(_, d)| ok(d)) {
            d.check_cmp(
                &name,
                &["4096", "in.png", "out.dump"],
                &[("in.png", &data)],
                &[],
                None,
                cmp,
            );
        }
        for (name, data) in sample().into_iter().filter(|(_, d)| ok(d)) {
            for chunk in ["1", "13", "1000000"] {
                d.check_cmp(
                    &format!("{name} chunk={chunk}"),
                    &[chunk, "in.png", "out.dump"],
                    &[("in.png", &data)],
                    &[],
                    None,
                    cmp,
                );
            }
        }
        for (seed, (name, data)) in (40u32..).zip(sample().into_iter().filter(|(_, d)| ok(d))) {
            for (tag, dm) in damaged(&data, seed) {
                d.check_cmp(
                    &format!("{name}/{tag}"),
                    &["64", "in.png", "out.dump"],
                    &[("in.png", &dm)],
                    &[],
                    None,
                    cmp,
                );
            }
        }
        d.check_cmp(
            "empty",
            &["10", "in.png", "out.dump"],
            &[("in.png", b"")],
            &[],
            None,
            cmp,
        );
    }
}
