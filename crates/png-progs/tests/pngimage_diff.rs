//! `pngimage` (Rust port) against the original `contrib/libtests/pngimage.c` built with gcc against the C oracle
//! libpng: same options and files, stdout / stderr / exit status compared byte for byte.
mod cprogs;

use cprogs::*;
use std::path::{Path, PathBuf};

fn rust_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pngimage"))
}

fn c_exe() -> PathBuf {
    c_prog("pngimage", "contrib/libtests/pngimage.c", "default")
}

fn check(label: &str, argv: &[String], cwd: &Path) -> Run {
    let c = run(&c_exe(), "pngimage", argv, cwd, &[]);
    let r = run(&rust_exe(), "pngimage", argv, cwd, &[]);
    if let Some(d) = diff(&c, &r) {
        panic!("{label}: pngimage {argv:?}: {d}");
    }
    c
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn with(opts: &[&str], files: &[String]) -> Vec<String> {
    let mut v: Vec<String> = opts.iter().map(|s| s.to_string()).collect();
    v.extend(files.iter().cloned());
    v
}

#[test]
fn corpus_default_options() {
    let cwd = scratch("pngimage_corpus");
    let files: Vec<String> = corpus().iter().map(|p| s(p)).collect();
    assert!(files.len() > 100);
    // the upstream `pngimage-quick` command line, all files in one process
    let c = check("quick", &with(&["--list-combos", "--log"], &files), &cwd);
    assert!(String::from_utf8_lossy(&c.stdout).contains("PASS: pngimage"));
    // each file on its own with a spread of option sets (every file exercises its own error/warning text)
    for f in &files {
        let one = [f.clone()];
        for opts in [
            &["--log"][..],
            &["--verbose", "--list-combos"][..],
            &["--strict", "--log", "--errors"][..],
            &["--skip-bugs", "--log-skipped", "--find-bad-combos", "--log"][..],
            &["--continue", "--verbose", "--log"][..],
        ] {
            check("per file", &with(opts, &one), &cwd);
        }
    }
}

#[test]
fn exhaustive_matches_c() {
    let cwd = scratch("pngimage_exhaustive");
    let lp = oracle_libpng();
    // The upstream `pngimage-full` (all combinations) runs every PngSuite file; the 16-bit alpha / gray+alpha
    // images need minutes in C alone, so the exhaustive runs here use the files whose combination count is small.
    let mut files: Vec<String> = Vec::new();
    for n in [
        "basn0g01",
        "basn0g02",
        "basn0g04",
        "basn0g08",
        "basn3p01",
        "basn3p02",
        "basn3p04",
        "basn3p08",
        "basn2c08",
        "basn4a08",
        "basn6a08",
        "basn2c16",
        "ibasn0g08",
        "ibasn3p08",
        "ftbbn3p08",
        "ftbwn0g16",
        "ftp0n0g08",
    ] {
        let f = lp.join("contrib/pngsuite").join(format!("{n}.png"));
        if f.is_file() {
            files.push(s(&f));
        }
    }
    files.push(s(&lp.join("pngtest.png")));
    check(
        "full",
        &with(&["--exhaustive", "--list-combos", "--log"], &files),
        &cwd,
    );
    check(
        "full verbose skip-bugs",
        &with(
            &[
                "--exhaustive",
                "--verbose",
                "--skip-bugs",
                "--find-bad-combos",
                "--log",
                "--continue",
            ],
            &files,
        ),
        &cwd,
    );
    check(
        "full log-skipped",
        &with(
            &[
                "--exhaustive",
                "--skip-bugs",
                "--log-skipped",
                "--strict",
                "--log",
            ],
            &files,
        ),
        &cwd,
    );
}

#[test]
fn options_and_errors() {
    let cwd = scratch("pngimage_errors");
    let good = s(&oracle_libpng().join("pngtest.png"));
    // option handling
    for opts in [
        vec!["--bogus", &good],
        vec!["--log", "--nolog", &good],
        vec!["--quiet", "--log", &good],
        vec![
            "--warnings",
            "--fast",
            "--relaxed",
            "--stop",
            "--test-all",
            "--nolog-skipped",
            "--nofind-bad-combos",
            "--nolist-combos",
            "--log",
            &good,
        ],
        vec!["--log", "--strict", "--log", &good],
        vec![],
        vec!["--log"],
    ] {
        check("options", &args(&opts), &cwd);
    }
    // user errors: a missing file, a directory, an empty file, garbage: exit 99 for the user errors
    std::fs::create_dir_all(cwd.join("adir")).unwrap();
    std::fs::write(cwd.join("empty.png"), b"").unwrap();
    std::fs::write(cwd.join("garbage.png"), b"definitely not a png file").unwrap();
    for bad in ["nonexistent.png", "adir", "empty.png", "garbage.png"] {
        for opts in [
            &["--log"][..],
            &["--verbose"][..],
            &["--quiet", "--log"][..],
        ] {
            check(
                "bad input",
                &with(opts, &[bad.to_string(), good.clone()]),
                &cwd,
            );
        }
    }
}

#[test]
fn corrupted_variants_match_c() {
    let cwd = scratch("pngimage_mutants");
    let lp = oracle_libpng();
    let bases: Vec<PathBuf> = [
        "pngtest.png",
        "contrib/pngsuite/basn0g01.png",
        "contrib/pngsuite/basn0g16.png",
        "contrib/pngsuite/basn2c16.png",
        "contrib/pngsuite/basn3p04.png",
        "contrib/pngsuite/basn4a16.png",
        "contrib/pngsuite/basn6a08.png",
        "contrib/pngsuite/ibasn6a16.png",
        "contrib/pngsuite/ibasn3p08.png",
        "contrib/pngsuite/ftbbn3p08.png",
        "contrib/pngsuite/ftbwn0g16.png",
        "contrib/testpngs/png-3/cicp-display-p3_reencoded.png",
    ]
    .iter()
    .map(|p| lp.join(p))
    .filter(|p| p.is_file())
    .collect();
    assert!(bases.len() >= 10);
    let mut total = 0;
    let mut failing = 0;
    for (bi, base) in bases.iter().enumerate() {
        let data = std::fs::read(base).unwrap();
        for (mi, m) in mutants(&data, 0x1ae6_0000 + bi as u64, 30)
            .iter()
            .enumerate()
        {
            std::fs::write(cwd.join("mut.png"), m).unwrap();
            for argv in [
                args(&["--log", "mut.png"]),
                args(&["--verbose", "--list-combos", "--log", "mut.png"]),
                args(&["--continue", "--verbose", "--strict", "--log", "mut.png"]),
            ] {
                let c = check(&format!("mutant {mi} of {}", base.display()), &argv, &cwd);
                total += 1;
                if c.code != 0 {
                    failing += 1;
                }
            }
        }
    }
    eprintln!("pngimage mutants: {total} runs, {failing} with a nonzero exit status");
    assert!(failing > 20, "the mutants must exercise the error paths");
}
