//! Corpus driver for the oss-fuzz harness ports (`png_tools::fuzzers`): runs the chosen harness (default: all four)
//! over every file / directory argument, prints `== <path>` to stderr before each input and exits non-zero if any
//! input made a harness panic. Usage: `fuzz_corpus [--target read|readapi|colormap|transformations|all] PATH...`
#![forbid(unsafe_code)]

use png_tools::fuzzers::{fuzz_all, HARNESSES};
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

fn collect(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut v: Vec<PathBuf> = match std::fs::read_dir(p) {
            Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
            Err(_) => vec![],
        };
        v.sort();
        for c in v {
            collect(&c, out);
        }
    } else if p.is_file() {
        out.push(p.to_path_buf());
    }
}

type Runner = Box<dyn Fn(&[u8])>;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut target = "all".to_string();
    if args.first().map(|a| a == "--target").unwrap_or(false) {
        if args.len() < 2 {
            eprintln!("fuzz_corpus: --target needs a value");
            std::process::exit(2);
        }
        target = args[1].clone();
        args.drain(..2);
    }
    let run: Runner = if target == "all" {
        Box::new(fuzz_all)
    } else {
        match HARNESSES.iter().find(|(n, _)| *n == target) {
            Some((_, f)) => {
                let f = *f;
                Box::new(move |d: &[u8]| f(d))
            }
            None => {
                eprintln!("fuzz_corpus: unknown target {target}");
                std::process::exit(2);
            }
        }
    };
    let mut files = vec![];
    for a in &args {
        collect(Path::new(a), &mut files);
    }
    let mut panics = 0;
    for f in &files {
        let data = match std::fs::read(f) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("fuzz_corpus: {}: {e}", f.display());
                continue;
            }
        };
        eprintln!("== {}", f.display());
        if catch_unwind(AssertUnwindSafe(|| run(&data))).is_err() {
            eprintln!("fuzz_corpus: PANIC on {}", f.display());
            panics += 1;
        }
    }
    let _ = std::io::stderr().flush();
    if panics > 0 {
        eprintln!("fuzz_corpus: {panics} input(s) panicked");
        std::process::exit(1);
    }
}
