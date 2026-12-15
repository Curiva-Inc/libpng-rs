//! Differential tests: the original C programs of `contrib/examples` (and `example.c`), compiled with gcc against the
//! C oracle libpng, versus their Rust ports, on the same inputs.
mod support_examples;
use support_examples::*;

fn lp() -> std::path::PathBuf {
    oracle_libpng()
}

fn c_exe(name: &str) -> std::path::PathBuf {
    build_c(name, &[lp().join("contrib/examples").join(format!("{name}.c"))], &[])
}

macro_rules! rs_exe {
    ($n:literal) => {
        std::path::PathBuf::from(env!(concat!("CARGO_BIN_EXE_", $n)))
    };
}

fn one(name: &str) -> Vec<u8> {
    corpus().into_iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no corpus file {name}")).1
}

/// A few files covering every colour type / depth / interlace for the heavier cross-product tests.
fn sample() -> Vec<(String, Vec<u8>)> {
    let names = [
        "basn0g01.png", "basn0g16.png", "basn2c08.png", "basn2c16.png", "basn3p04.png", "basn3p08.png", "basn4a08.png",
        "basn4a16.png", "basn6a08.png", "basn6a16.png", "ibasn0g16.png", "ibasn3p08.png", "ibasn4a16.png",
        "ibasn6a08.png", "iftp1n3p08.png", "ftbbn3p08.png", "ftbwn0g16.png", "palette-4-1.8-tRNS.png",
        "gray-alpha-16-sRGB.png", "rgb-16-linear-tRNS.png", "ch1n3p04.png", "pngtest.png",
    ];
    names.iter().map(|n| (n.to_string(), one(n))).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// pngtopng
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn pngtopng_corpus() {
    let c = c_exe("pngtopng");
    let rs = rs_exe!("pngtopng");
    let d = Diff { c: &c, rs: &rs };
    let mut n = 0;
    for (name, data) in corpus() {
        d.check(&name, &["in.png", "out.png"], &[("in.png", &data)], &[]);
        n += 1;
    }
    assert!(n > 100, "corpus too small: {n}");
}

#[test]
fn pngtopng_damaged_and_arguments() {
    let c = c_exe("pngtopng");
    let rs = rs_exe!("pngtopng");
    let d = Diff { c: &c, rs: &rs };
    let mut seed = 1;
    for (name, data) in sample() {
        for (tag, dm) in damaged(&data, seed) {
            d.check(&format!("{name}/{tag}"), &["in.png", "out.png"], &[("in.png", &dm)], &[]);
        }
        seed += 1;
    }
    let good = one("basn6a16.png");
    // argument forms
    d.check("no args", &[], &[], &[]);
    d.check("one arg", &["in.png"], &[("in.png", &good)], &[]);
    d.check("three args", &["in.png", "a.png", "b.png"], &[("in.png", &good)], &[]);
    d.check("missing input", &["nothere.png", "out.png"], &[], &[]);
    d.check("input is a directory", &["dir", "out.png"], &[], &["dir"]);
    d.check("empty input", &["in.png", "out.png"], &[("in.png", b"")], &[]);
    d.check("not a png", &["in.png", "out.png"], &[("in.png", b"hello world, not a png at all")], &[]);
    d.check("output dir missing", &["in.png", "nodir/out.png"], &[("in.png", &good)], &[]);
    d.check("output is a directory", &["in.png", "out.png"], &[("in.png", &good)], &["out.png"]);
    d.check("output over input", &["in.png", "in.png"], &[("in.png", &good)], &[]);
    d.check("output exists", &["in.png", "out.png"], &[("in.png", &good), ("out.png", b"old")], &[]);
    d.check("empty names", &["", ""], &[], &[]);
}
