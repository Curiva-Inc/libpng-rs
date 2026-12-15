//! `pngtest` (Rust port) against the original `pngtest.c` compiled with gcc against the C oracle libpng: same
//! arguments, same inputs, stdout / stderr / exit status / written file compared byte for byte.
mod cprogs;

use cprogs::*;
use std::path::{Path, PathBuf};

fn rust_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pngtest"))
}

fn c_exe() -> PathBuf {
    c_prog("pngtest", "pngtest.c", "default")
}

/// Run both on `argv` in `cwd` and fail on any difference. Returns the C run for further assertions.
fn check(label: &str, argv: &[String], cwd: &Path) -> Run {
    let outs = ["out.png", "pngout.png"];
    let c = run(&c_exe(), "pngtest", argv, cwd, &outs);
    let r = run(&rust_exe(), "pngtest", argv, cwd, &outs);
    if let Some(d) = diff(&c, &r) {
        panic!("{label}: pngtest {argv:?}: {d}");
    }
    c
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn corpus_default_and_options() {
    let cwd = scratch("pngtest_corpus");
    let files = corpus();
    assert!(files.len() > 100, "corpus too small: {}", files.len());
    let mut passes = 0;
    let mut fails = 0;
    for f in &files {
        let f = s(f);
        for argv in [
            args(&[&f, "out.png"]),
            args(&["-v", &f, "out.png"]),
            args(&["-m", &f]),
            args(&["-mv", &f]),
            args(&["-vm", &f]),
            args(&["--strict", &f]),
            args(&["--relaxed", &f]),
            args(&["--xfail", &f]),
        ] {
            let c = check("corpus", &argv, &cwd);
            if c.code == 0 {
                passes += 1;
            } else {
                fails += 1;
            }
        }
    }
    eprintln!(
        "pngtest corpus: {} files, {passes} exit-0 runs, {fails} exit-1 runs",
        files.len()
    );
    assert!(
        passes > 0 && fails > 0,
        "the corpus must exercise both outcomes"
    );
}

#[test]
fn multi_file_runs_share_counters() {
    let cwd = scratch("pngtest_multi");
    let files: Vec<String> = corpus().iter().map(|p| s(p)).collect();
    for opt in ["-m", "-mv", "--strict", "--relaxed", "--xfail"] {
        // all files in one process: error_count / warning_count / wrote_question carry over between files
        let mut argv = vec![opt.to_string()];
        argv.extend(files.iter().cloned());
        check("all files", &argv, &cwd);
        // and the crashers on their own, reversed (different carry-over order)
        let mut argv = vec![opt.to_string()];
        argv.extend(
            files
                .iter()
                .filter(|f| f.contains("crashers"))
                .rev()
                .cloned(),
        );
        check("crashers reversed", &argv, &cwd);
    }
}

#[test]
fn default_names_and_usage() {
    let cwd = scratch("pngtest_names");
    std::fs::copy(oracle_libpng().join("pngtest.png"), cwd.join("pngtest.png")).unwrap();
    let f = s(&oracle_libpng().join("pngtest.png"));
    // no arguments: pngtest.png -> pngout.png in the cwd
    let c = check("no args", &[], &cwd);
    assert_eq!(c.code, 0);
    assert!(c.files["pngout.png"].is_some());
    // explicit out name, -v with explicit out name
    check("in only", &args(&["pngtest.png"]), &cwd);
    check("in out", &args(&["pngtest.png", "out.png"]), &cwd);
    check("-v", &args(&["-v", "pngtest.png"]), &cwd);
    check("-v in out", &args(&["-v", "pngtest.png", "out.png"]), &cwd);
    // usage errors (exit 1)
    let c = check("too many", &args(&["a.png", "b.png", "c.png"]), &cwd);
    assert_eq!(c.code, 1);
    let c = check(
        "too many -v",
        &args(&["-v", "a.png", "b.png", "c.png"]),
        &cwd,
    );
    assert_eq!(c.code, 1);
    // -m: out name is the default pngout.png
    check("-m none", &args(&["-m"]), &cwd);
    check("--strict none", &args(&["--strict"]), &cwd);
    check("--xfail none", &args(&["--xfail"]), &cwd);
    check("--relaxed none", &args(&["--relaxed"]), &cwd);
    // missing / unreadable inputs
    check("missing", &args(&["nonexistent.png", "out.png"]), &cwd);
    check(
        "missing -m",
        &args(&["-m", "nonexistent.png", &f, "nonexistent2.png"]),
        &cwd,
    );
    check(
        "missing --xfail",
        &args(&["--xfail", "nonexistent.png"]),
        &cwd,
    );
    check(
        "missing --strict",
        &args(&["--strict", "nonexistent.png"]),
        &cwd,
    );
    // output cannot be created
    check("bad out", &args(&[&f, "no/such/dir/out.png"]), &cwd);
    check(
        "bad out -m",
        &args(&["-m", &f]).into_iter().chain([]).collect::<Vec<_>>(),
        &cwd,
    );
    // a directory as input: fopen succeeds, reading fails
    std::fs::create_dir_all(cwd.join("adir")).unwrap();
    check("dir input", &args(&["adir", "out.png"]), &cwd);
    // empty file, garbage file
    std::fs::write(cwd.join("empty.png"), b"").unwrap();
    std::fs::write(cwd.join("garbage.png"), b"this is not a png file at all").unwrap();
    for opt in ["", "-v", "-m", "--strict", "--relaxed", "--xfail"] {
        for bad in ["empty.png", "garbage.png"] {
            let argv = if opt.is_empty() {
                args(&[bad, "out.png"])
            } else {
                args(&[opt, bad])
            };
            check("bad input", &argv, &cwd);
        }
    }
}

#[test]
fn corrupted_variants_match_c() {
    let cwd = scratch("pngtest_mutants");
    let lp = oracle_libpng();
    let bases: Vec<PathBuf> = [
        "pngtest.png",
        "contrib/pngsuite/basn0g01.png",
        "contrib/pngsuite/basn0g16.png",
        "contrib/pngsuite/basn2c16.png",
        "contrib/pngsuite/basn3p04.png",
        "contrib/pngsuite/basn3p08.png",
        "contrib/pngsuite/basn4a16.png",
        "contrib/pngsuite/basn6a08.png",
        "contrib/pngsuite/ibasn6a16.png",
        "contrib/pngsuite/ibasn3p08.png",
        "contrib/pngsuite/ftbbn3p08.png",
        "contrib/pngsuite/ftp1n3p08.png",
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
        for (mi, m) in mutants(&data, 0x5eed_0000 + bi as u64, 36)
            .iter()
            .enumerate()
        {
            std::fs::write(cwd.join("mut.png"), m).unwrap();
            for argv in [
                args(&["mut.png", "out.png"]),
                args(&["--strict", "mut.png"]),
                args(&["--relaxed", "mut.png"]),
                args(&["--xfail", "mut.png"]),
                args(&["-mv", "mut.png"]),
            ] {
                let label = format!("mutant {mi} of {}", base.display());
                let c = check(&label, &argv, &cwd);
                total += 1;
                if c.code != 0 {
                    failing += 1;
                }
            }
        }
    }
    eprintln!("pngtest mutants: {total} runs, {failing} with a failing exit status");
    assert!(failing > 20, "the mutants must exercise the error paths");
}
