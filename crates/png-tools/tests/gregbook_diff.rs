//! Differential tests for the gregbook decoder libraries: the original `readpng.c`, `readpng2.c` and `readppm.c`
//! (compiled against the C oracle libpng, driven by the small C drivers `gregbook_driver_a.c` / `_b.c`) versus the
//! Rust library modules driven by `gregbook_headless`. `readpng.c` and `readppm.c` need one repair each to compile
//! at all (an unterminated `fprintf (...,` before `return NULL;`; readppm.c also needs `PROGNAME`).
mod toolsc_common;
use std::fs;
use std::path::{Path, PathBuf};
use toolsc_common::*;

const RUST: &str = env!("CARGO_BIN_EXE_gregbook_headless");

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

const FPRINTF_FIX: (&str, &str) = (
    "too large\\n\",\n        return NULL;",
    "too large\\n\");\n        return NULL;",
);

fn c_readpng() -> PathBuf {
    build_c(
        "gb_readpng",
        "contrib/gregbook",
        &[src_patched("readpng.c", vec![FPRINTF_FIX])],
        &[],
        &[tests_dir().join("gregbook_driver_a.c")],
        &[],
        &[],
    )
}

fn c_readppm() -> PathBuf {
    build_c(
        "gb_readppm",
        "contrib/gregbook",
        &[src_patched("readppm.c", vec![FPRINTF_FIX])],
        &[],
        &[tests_dir().join("gregbook_driver_a.c")],
        &["-DPROGNAME=\"readppm\""],
        &[],
    )
}

/// `intended`: `png_set_keep_unknown_chunks (png_ptr, -1 /* PNG_HANDLE_CHUNK_NEVER */, ...)` repaired to pass 1
/// (as shipped the call raises "invalid keep" and `readpng2_init` always fails).
fn c_readpng2(intended: bool) -> PathBuf {
    let s = if intended {
        src_patched(
            "readpng2.c",
            vec![(
                "png_set_keep_unknown_chunks(png_ptr, -1 /* PNG_HANDLE_CHUNK_NEVER */,",
                "png_set_keep_unknown_chunks(png_ptr, 1 /* PNG_HANDLE_CHUNK_NEVER */,",
            )],
        )
    } else {
        src("readpng2.c")
    };
    build_c(
        if intended {
            "gb_readpng2i"
        } else {
            "gb_readpng2"
        },
        "contrib/gregbook",
        &[s],
        &[],
        &[tests_dir().join("gregbook_driver_b.c")],
        &[],
        &[],
    )
}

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
    assert!(v.len() > 150);
    v
}

/// Runs the C driver `cexe cargs...` and the Rust driver `RUST mode rargs...` on the same staged file.
fn pair(test: &str, cexe: &Path, mode: &str, arg: &str, file: &Path) -> (Run, Run) {
    let mut res = vec![];
    for (tag, rust) in [("c", false), ("rust", true)] {
        let d = scratch(test, tag);
        fs::copy(file, d.join("in")).unwrap();
        let r = if rust {
            run(Path::new(RUST), &[mode, arg, "in"], None, &d)
        } else {
            run(cexe, &[arg, "in"], None, &d)
        };
        res.push(r);
    }
    let r = res.pop().unwrap();
    (res.pop().unwrap(), r)
}

fn report(fails: &[String]) {
    assert!(
        fails.is_empty(),
        "{} differences:\n{}",
        fails.len(),
        fails.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn readpng_corpus() {
    let c = c_readpng();
    let mut fails = vec![];
    let (mut ok, mut bad) = (0, 0);
    for p in corpus() {
        let name = p
            .strip_prefix(oracle_libpng())
            .unwrap()
            .display()
            .to_string();
        for exp in ["2.2", "1.0", "1.45"] {
            let (rc, rr) = pair("readpng", &c, "readpng", exp, &p);
            if rc.code == Some(0) && !String::from_utf8_lossy(&rc.stdout).contains("image NULL") {
                ok += 1;
            } else {
                bad += 1;
            }
            if let Some(m) = diff_runs(&format!("readpng {name} exp={exp}"), &rc, &rr) {
                fails.push(m);
            }
        }
    }
    println!("readpng: {ok} decoded, {bad} rejected/failed");
    assert!(ok > 300 && bad > 20);
    report(&fails);
}

#[test]
fn readpng2_corpus_as_shipped() {
    readpng2_corpus_impl(false);
}

#[test]
fn readpng2_corpus_intended() {
    readpng2_corpus_impl(true);
}

fn readpng2_corpus_impl(intended: bool) {
    let c = c_readpng2(intended);
    let mode = if intended {
        "readpng2-intended"
    } else {
        "readpng2"
    };
    let mut fails = vec![];
    let (mut ok, mut bad) = (0, 0);
    for p in corpus() {
        let name = p
            .strip_prefix(oracle_libpng())
            .unwrap()
            .display()
            .to_string();
        for chunk in ["1", "7", "100", "4096", "1048576"] {
            let (rc, rr) = pair(&format!("readpng2-{intended}"), &c, mode, chunk, &p);
            if rc.code == Some(0) && String::from_utf8_lossy(&rc.stdout).contains("done=1") {
                ok += 1;
            } else {
                bad += 1;
            }
            if let Some(m) = diff_runs(&format!("readpng2 {name} chunk={chunk}"), &rc, &rr) {
                fails.push(m);
            }
        }
    }
    println!("readpng2 (intended={intended}): {ok} decoded to the end, {bad} rejected/failed");
    if intended {
        assert!(ok > 400 && bad > 30);
    } else {
        assert!(
            ok == 0,
            "the shipped readpng2_init is expected to fail for every input"
        );
    }
    report(&fails);
}

fn ppm(w: usize, h: usize, maxval: &str, extra_header: &str, payload: usize) -> Vec<u8> {
    let mut v = format!("P6\n{extra_header}{w} {h}\n{maxval}\n").into_bytes();
    for i in 0..payload {
        v.push((i * 7 % 256) as u8);
    }
    v
}

#[test]
fn readppm_cases() {
    let c = c_readppm();
    let mut fails = vec![];
    let mut inputs: Vec<(String, Vec<u8>)> = vec![
        ("ok-3x2".into(), ppm(3, 2, "255", "", 18)),
        ("ok-comment".into(), ppm(3, 2, "255", "# hi\n# there\n", 18)),
        ("short-data".into(), ppm(3, 2, "255", "", 10)),
        ("maxval-65535".into(), ppm(3, 2, "65535", "", 36)),
        ("p5".into(), b"P5\n2 2\n255\n\x01\x02\x03\x04".to_vec()),
        ("p3".into(), b"P3\n1 1\n255\n1 2 3\n".to_vec()),
        ("not-ppm".into(), b"hello\n".to_vec()),
        ("empty".into(), vec![]),
        ("zero-width".into(), ppm(0, 5, "255", "", 0)),
        ("zero-height".into(), ppm(5, 0, "255", "", 0)),
        ("junk-dims".into(), b"P6\nabc def\n255\n".to_vec()),
        ("negative".into(), b"P6\n-3 2\n255\n\x00".to_vec()),
        ("huge".into(), ppm(1 << 40, 1 << 40, "255", "", 4)),
        ("no-maxval".into(), b"P6\n2 2\n".to_vec()),
    ];
    // real images through the C png2pnm
    let c2p = build_c(
        "png2pnm",
        "contrib/pngminus",
        &[src("png2pnm.c")],
        &[],
        &[],
        &[],
        &[],
    );
    for k in ["2c08", "3p08", "0g08", "6a08"] {
        let d = scratch("mkppm", "c");
        fs::copy(
            oracle_libpng().join(format!("contrib/pngsuite/basn{k}.png")),
            d.join("in.png"),
        )
        .unwrap();
        let r = run(&c2p, &["in.png", "out.pnm"], None, &d);
        inputs.push((format!("png2pnm-{k}"), r.files["out.pnm"].clone()));
    }
    for (label, data) in &inputs {
        let f = scratch("readppm-in", "x").join("f");
        fs::write(&f, data).unwrap();
        let (rc, rr) = pair("readppm", &c, "readppm", "2.2", &f);
        if let Some(m) = diff_runs(&format!("readppm {label}"), &rc, &rr) {
            fails.push(m);
        }
    }
    report(&fails);
}
