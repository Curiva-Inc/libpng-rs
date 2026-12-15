//! Differential test: the original `contrib/pngminus/png2pnm.c` (compiled against the C oracle libpng) versus the
//! Rust `png2pnm`, on PngSuite, testpngs, crashers and the option/error paths.
mod toolsc_common;
use std::fs;
use std::path::{Path, PathBuf};
use toolsc_common::*;

fn c_png2pnm() -> PathBuf {
    build_c(
        "png2pnm",
        "contrib/pngminus",
        &[src("png2pnm.c")],
        &[],
        &[],
        &[],
        &[],
    )
}

const RUST: &str = env!("CARGO_BIN_EXE_png2pnm");

fn corpus() -> Vec<PathBuf> {
    let o = oracle_libpng();
    let mut v = vec![];
    for d in [
        "contrib/pngsuite",
        "contrib/pngsuite/interlaced",
        "contrib/testpngs",
        "contrib/testpngs/crashers",
        "contrib/testpngs/badpal",
    ] {
        v.extend(pngs_in(&o.join(d)));
    }
    v.push(o.join("pngtest.png"));
    assert!(v.len() > 150, "corpus too small: {}", v.len());
    v
}

/// Runs both programs with the same `args` in identical scratch dirs holding `in.png` (and optional extras).
fn both(
    test: &str,
    input: Option<&Path>,
    extras: &[(&str, &[u8])],
    args: &[&str],
    stdin: Option<&[u8]>,
) -> (Run, Run) {
    let c = c_png2pnm();
    let mut res = vec![];
    for (tag, exe) in [("c", c.as_path()), ("rust", Path::new(RUST))] {
        let d = scratch(test, tag);
        if let Some(i) = input {
            fs::copy(i, d.join("in.png")).unwrap();
        }
        for (n, data) in extras {
            fs::write(d.join(n), data).unwrap();
        }
        res.push(run(exe, args, stdin, &d));
    }
    let r = res.pop().unwrap();
    let c = res.pop().unwrap();
    (c, r)
}

fn check(label: &str, c: &Run, r: &Run, fails: &mut Vec<String>) {
    if let Some(m) = diff_runs(label, c, r) {
        fails.push(m);
    }
}

#[test]
fn corpus_all_modes() {
    let mut fails = vec![];
    let mut n_ok = 0;
    let mut n_err = 0;
    for p in corpus() {
        let name = p
            .strip_prefix(oracle_libpng())
            .unwrap()
            .display()
            .to_string();
        let modes: [(&str, Vec<&str>); 6] = [
            ("raw-stdout", vec!["in.png"]),
            ("noraw-stdout", vec!["-n", "in.png"]),
            ("raw-file", vec!["-r", "in.png", "out.pnm"]),
            ("noraw-file", vec!["-noraw", "in.png", "out.pnm"]),
            ("alpha-raw", vec!["-a", "alpha.pgm", "in.png", "out.pnm"]),
            (
                "alpha-noraw",
                vec!["-n", "-alpha", "alpha.pgm", "in.png", "out.pnm"],
            ),
        ];
        for (mname, args) in modes {
            let (c, r) = both("corpus", Some(&p), &[], &args, None);
            if c.code == Some(0) {
                n_ok += 1;
            } else {
                n_err += 1;
            }
            check(&format!("{name} {mname}"), &c, &r, &mut fails);
        }
        // stdin -> stdout
        let data = fs::read(&p).unwrap();
        let (c, r) = both("stdin", None, &[], &[], Some(&data));
        check(&format!("{name} stdin"), &c, &r, &mut fails);
    }
    println!("png2pnm corpus: {n_ok} successful and {n_err} failing conversions compared");
    assert!(
        n_ok > 300 && n_err > 20,
        "corpus exercised too little: ok={n_ok} err={n_err}"
    );
    assert!(
        fails.is_empty(),
        "{} differences:\n{}",
        fails.len(),
        fails.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn options_and_errors() {
    let o = oracle_libpng();
    let good = o.join("contrib/pngsuite/basn2c08.png");
    let mut fails = vec![];
    let cases: Vec<(&str, Vec<&str>, Option<&Path>)> = vec![
        ("help-h", vec!["-h"], None),
        ("help-q", vec!["-?"], None),
        ("help-then-bad", vec!["-hello", "in.png"], Some(&good)),
        ("unknown-opt", vec!["-x"], None),
        ("unknown-opt-bare-dash", vec!["-"], None),
        ("missing-file", vec!["nonexistent.png"], None),
        ("empty-name", vec![""], None),
        ("too-many", vec!["in.png", "a.pnm", "b.pnm"], Some(&good)),
        (
            "uncreatable-out",
            vec!["in.png", "no/such/dir/out.pnm"],
            Some(&good),
        ),
        (
            "uncreatable-alpha",
            vec!["-a", "no/such/dir/alpha.pgm", "in.png"],
            Some(&good),
        ),
        (
            "alpha-on-opaque",
            vec!["-a", "alpha.pgm", "in.png", "out.pnm"],
            Some(&good),
        ),
        (
            "opts-after-files",
            vec!["in.png", "out.pnm", "-n"],
            Some(&good),
        ),
        (
            "raw-then-noraw",
            vec!["-r", "-n", "-r", "in.png"],
            Some(&good),
        ),
    ];
    for (label, args, input) in cases {
        let (c, r) = both("opts", input, &[], &args, None);
        check(label, &c, &r, &mut fails);
    }
    // not a PNG / empty / truncated input through a file and through stdin
    let bad_inputs: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("text", b"hello world, this is not a png\n".to_vec()),
        ("sig-only", vec![137, 80, 78, 71, 13, 10, 26, 10]),
        ("truncated", fs::read(&good).unwrap()[..70].to_vec()),
    ];
    for (label, data) in bad_inputs {
        let (c, r) = both(
            "badin",
            None,
            &[("in.png", &data)],
            &["in.png", "out.pnm"],
            None,
        );
        check(&format!("badin-file-{label}"), &c, &r, &mut fails);
        let (c, r) = both("badin", None, &[], &[], Some(&data));
        check(&format!("badin-stdin-{label}"), &c, &r, &mut fails);
    }
    assert!(
        fails.is_empty(),
        "{} differences:\n{}",
        fails.len(),
        fails.join("\n")
    );
}

/// The behaviour of `contrib/pngminus/test_png2pnm.sh` (the converted file names/args of the script).
#[test]
fn test_png2pnm_sh() {
    let o = oracle_libpng();
    let mut fails = vec![];
    let kinds = [
        "0g01", "0g02", "0g04", "0g08", "0g16", "2c08", "2c16", "3p01", "3p02", "3p04", "3p08",
        "4a08", "4a16",
    ];
    for k in kinds {
        let png = o.join(format!("contrib/pngsuite/basn{k}.png"));
        let ext = if k.starts_with('0') || k.starts_with('4') {
            "pgm"
        } else {
            "ppm"
        };
        for (pre, flag) in [("basn", "-noraw"), ("rawn", "-raw")] {
            let out = format!("{pre}{k}.{ext}");
            let (c, r) = both("sh", Some(&png), &[], &[flag, "in.png", &out], None);
            check(&out, &c, &r, &mut fails);
            assert_eq!(
                c.code,
                Some(0),
                "{out}: C failed: {}",
                String::from_utf8_lossy(&c.stderr)
            );
        }
    }
    for k in ["6a08", "6a16"] {
        let png = o.join(format!("contrib/pngsuite/basn{k}.png"));
        for (pre, flag) in [("basn", "-noraw"), ("rawn", "-raw")] {
            let a = format!("{pre}{k}.pgm");
            let out = format!("{pre}{k}.ppm");
            let (c, r) = both(
                "sh",
                Some(&png),
                &[],
                &[flag, "-alpha", &a, "in.png", &out],
                None,
            );
            check(&out, &c, &r, &mut fails);
            assert_eq!(c.code, Some(0));
            assert!(c.files.contains_key(&a) && r.files.contains_key(&a));
        }
    }
    assert!(
        fails.is_empty(),
        "{} differences:\n{}",
        fails.len(),
        fails.join("\n")
    );
}
