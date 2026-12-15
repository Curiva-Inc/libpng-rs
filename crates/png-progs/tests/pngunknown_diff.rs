//! `pngunknown` (Rust port) against the original `contrib/libtests/pngunknown.c` (built with gcc against the C oracle
//! libpng): same arguments and files, stdout / stderr / exit status / `--touch` file compared byte for byte.
mod cprogs;

use cprogs::*;
use std::path::{Path, PathBuf};

fn rust_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pngunknown"))
}

fn c_exe() -> PathBuf {
    c_prog("pngunknown", "contrib/libtests/pngunknown.c", "default")
}

fn check(label: &str, argv: &[String], cwd: &Path) -> Run {
    let outs = ["touch.out"];
    let c = run(&c_exe(), "pngunknown", argv, cwd, &outs);
    let r = run(&rust_exe(), "pngunknown", argv, cwd, &outs);
    if let Some(d) = diff(&c, &r) {
        panic!("{label}: pngunknown {argv:?}: {d}");
    }
    c
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn with(opts: &[&str], file: &str) -> Vec<String> {
    let mut v: Vec<String> = opts.iter().map(|s| s.to_string()).collect();
    v.push(file.to_string());
    v
}

/// The option sets of the upstream CMake tests, the autotools variant and more.
const OPTION_SETS: &[&[&str]] = &[
    &["--strict", "default=discard"],
    &["--strict", "default=discard", "IDAT=save"],
    &["--strict", "default=if-safe"],
    &[
        "--strict",
        "bKGD=save",
        "cHRM=save",
        "gAMA=save",
        "all=discard",
        "iCCP=save",
        "sBIT=save",
        "sRGB=save",
    ],
    &[
        "--strict",
        "bKGD=save",
        "cHRM=save",
        "gAMA=save",
        "all=discard",
        "iCCP=save",
        "sBIT=save",
        "sRGB=save",
        "eXIf=save",
    ],
    &["--strict", "default=save"],
    &["--strict", "sTER=if-safe"],
    &["--strict", "vpAg=if-safe"],
    &["--default"],
    &["--strict", "--default"],
    &["default=default"],
    &["tEXt=discard", "zTXt=save", "iTXt=if-safe", "tIME=default"],
    &["all=save", "IDAT=discard"],
    &[
        "pHYs=save",
        "default=discard",
        "oFFs=if-safe",
        "sCAL=save",
        "pCAL=save",
        "hIST=save",
        "tRNS=save",
        "PLTE=save",
    ],
    &[
        "sPLT=save",
        "eXIf=save",
        "cICP=save",
        "mDCV=save",
        "cLLI=save",
        "sTER=save",
        "vpAg=save",
        "IEND=save",
    ],
];

#[test]
fn corpus_matches_c() {
    let cwd = scratch("pngunknown_corpus");
    let files: Vec<String> = corpus().iter().map(|p| s(p)).collect();
    assert!(files.len() > 100);
    let (mut ok, mut nok) = (0, 0);
    for f in &files {
        for opts in OPTION_SETS {
            let c = check("corpus", &with(opts, f), &cwd);
            if c.code == 0 {
                ok += 1;
            } else {
                nok += 1;
            }
        }
    }
    eprintln!(
        "pngunknown corpus: {} files x {} option sets, {ok} exit-0, {nok} nonzero",
        files.len(),
        OPTION_SETS.len()
    );
    assert!(ok > 0 && nok > 0);
}

#[test]
fn usage_and_touch() {
    let cwd = scratch("pngunknown_usage");
    let good = s(&oracle_libpng().join("pngtest.png"));
    std::fs::write(cwd.join("garbage.png"), b"not a png").unwrap();
    std::fs::write(cwd.join("empty.png"), b"").unwrap();
    for argv in [
        args::<&str>(&[]),
        args(&["--strict"]),
        args(&["--default", "default=save", &good]),
        args(&["--touch"]),
        args(&["--touch", "touch.out"]),
        args(&["--touch", "touch.out", &good]),
        args(&["--touch", "touch.out", "default=save", &good]),
        args(&["--touch", "touch.out", "--strict", "default=if-safe", &good]),
        args(&["--touch", "touch.out", "--default", &good]),
        args(&["--touch", "no/such/dir/touch.out", "--default", &good]),
        args(&["nonexistent.png"]),
        args(&["default=save", "nonexistent.png"]),
        args(&["default=bogus", &good]),
        args(&["bogus", &good]),
        args(&["IDAT", &good]),
        args(&["toolong=save", &good]),
        args(&["tEXt=", &good]),
        args(&["=save", &good]),
        args(&["garbage.png"]),
        args(&["--default", "garbage.png"]),
        args(&["--strict", "--default", "empty.png"]),
    ] {
        check("usage", &argv, &cwd);
    }
}

#[test]
fn corrupted_variants_match_c() {
    let cwd = scratch("pngunknown_mutants");
    let lp = oracle_libpng();
    let bases: Vec<PathBuf> = [
        "pngtest.png",
        "contrib/pngsuite/basn0g01.png",
        "contrib/pngsuite/basn2c16.png",
        "contrib/pngsuite/basn3p04.png",
        "contrib/pngsuite/ibasn6a16.png",
        "contrib/pngsuite/ftbbn3p08.png",
        "contrib/testpngs/png-3/cicp-display-p3_reencoded.png",
    ]
    .iter()
    .map(|p| lp.join(p))
    .filter(|p| p.is_file())
    .collect();
    let mut total = 0;
    let mut failing = 0;
    for (bi, base) in bases.iter().enumerate() {
        let data = std::fs::read(base).unwrap();
        for (mi, m) in mutants(&data, 0x0bad_0000 + bi as u64, 30)
            .iter()
            .enumerate()
        {
            std::fs::write(cwd.join("mut.png"), m).unwrap();
            for opts in [
                &["--default"][..],
                &["--strict", "default=save"][..],
                &["--strict", "default=if-safe", "IDAT=save"][..],
            ] {
                let c = check(
                    &format!("mutant {mi} of {}", base.display()),
                    &with(opts, "mut.png"),
                    &cwd,
                );
                total += 1;
                if c.code != 0 {
                    failing += 1;
                }
            }
        }
    }
    eprintln!("pngunknown mutants: {total} runs, {failing} nonzero");
    assert!(failing > 10);
}
