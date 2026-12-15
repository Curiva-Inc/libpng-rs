//! Differential test of the oss-fuzz harness ports: the original `contrib/oss-fuzz/*.cc` harnesses (C++, compiled
//! against the C oracle libpng, `nalloc.h` replaced by a no-op stub, driven by `fuzz_driver.cc`) versus
//! `png_tools::fuzzers` through the `fuzz_corpus` binary, over PngSuite, testpngs and a deterministic set of
//! mutated files. The libpng warning/error text printed per input must be identical and the Rust side must not panic.
mod toolsc_common;
use std::fs;
use std::path::{Path, PathBuf};
use toolsc_common::*;

const RUST: &str = env!("CARGO_BIN_EXE_fuzz_corpus");

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn c_harness(target: &str) -> PathBuf {
    let file: &'static str = match target {
        "read" => "libpng_read_fuzzer.cc",
        "readapi" => "libpng_readapi_fuzzer.cc",
        "colormap" => "libpng_colormap_fuzzer.cc",
        _ => "libpng_transformations_fuzzer.cc",
    };
    let s = if target == "read" {
        src_patched(
            file,
            vec![("#include \"nalloc.h\"", "#include \"nalloc_stub.h\"")],
        )
    } else {
        src(file)
    };
    build_c(
        &format!("fz_{target}"),
        "contrib/oss-fuzz",
        &[s],
        &[tests_dir()],
        &[tests_dir().join("fuzz_driver.cc")],
        &["-std=c++11"],
        &[],
    )
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn corpus_files() -> Vec<PathBuf> {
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
    v
}

/// Deterministic mutants (byte flips anywhere, header-field flips, truncations, chunk-length smashing) of the corpus.
fn mutants(dir: &Path, count: usize) -> Vec<PathBuf> {
    let base = corpus_files();
    let mut rng = Rng(0x5eed_f00d_1234_5678);
    let mut out = vec![];
    for i in 0..count {
        let src = &base[rng.below(base.len() as u64) as usize];
        let mut d = fs::read(src).unwrap();
        if d.len() < 20 {
            continue;
        }
        match rng.below(6) {
            0 => {
                let at = rng.below(d.len() as u64) as usize;
                d[at] ^= 1 << rng.below(8);
            }
            1 => {
                // IHDR fields (bytes 16..29)
                let at = 16 + rng.below(13) as usize;
                d[at] = rng.below(256) as u8;
            }
            2 => {
                let cut = 8 + rng.below(d.len() as u64 - 8) as usize;
                d.truncate(cut);
            }
            3 => {
                // smash a chunk length near the start
                let at = 8 + rng.below(40) as usize;
                if at + 4 <= d.len() {
                    d[at] = 0xff;
                }
            }
            4 => {
                for _ in 0..4 {
                    let at = 8 + rng.below(d.len() as u64 - 8) as usize;
                    d[at] = rng.below(256) as u8;
                }
            }
            _ => {
                // drop a slice in the middle
                let a = 8 + rng.below(d.len() as u64 - 8) as usize;
                let b = (a + 1 + rng.below(30) as usize).min(d.len());
                d.drain(a..b);
            }
        }
        let p = dir.join(format!("m{i:04}.png"));
        fs::write(&p, d).unwrap();
        out.push(p);
    }
    out
}

fn compare(target: &str, files: &[PathBuf]) {
    let c = c_harness(target);
    let d = scratch("fuzz", target);
    let args: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
    let mut rust_args: Vec<&str> = vec!["--target", target];
    rust_args.extend(args.iter().map(|s| s.as_str()));
    let c_args: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    // chunk the argument lists to stay below ARG_MAX comfortably
    let mut fails = vec![];
    for (ci, chunk) in c_args.chunks(200).enumerate() {
        let rc = run(&c, chunk, None, &d);
        let mut ra: Vec<&str> = vec!["--target", target];
        ra.extend(chunk.iter());
        let rr = run(Path::new(RUST), &ra, None, &d);
        if rr.code != Some(0) {
            fails.push(format!(
                "[{target} chunk {ci}] Rust exit {:?}\n{}",
                rr.code,
                String::from_utf8_lossy(&rr.stderr[rr.stderr.len().saturating_sub(800)..])
            ));
        }
        if rc.code != Some(0) {
            fails.push(format!("[{target} chunk {ci}] C exit {:?}", rc.code));
        }
        // compare the per-input transcripts so a difference names the file
        let split = |s: &[u8]| -> Vec<String> {
            let t = String::from_utf8_lossy(s).into_owned();
            let mut v: Vec<String> = vec![];
            for line in t.lines() {
                if line.starts_with("== ") {
                    v.push(String::new());
                }
                if let Some(l) = v.last_mut() {
                    l.push_str(line);
                    l.push('\n');
                }
            }
            v
        };
        let (a, b) = (split(&rc.stderr), split(&rr.stderr));
        if a.len() != b.len() {
            fails.push(format!(
                "[{target} chunk {ci}] transcript count C {} vs Rust {}",
                a.len(),
                b.len()
            ));
            continue;
        }
        for (x, y) in a.iter().zip(b.iter()) {
            if x != y {
                fails.push(format!(
                    "[{target}] stderr differs for {}\n  C: {:?}\n  R: {:?}",
                    x.lines().next().unwrap_or(""),
                    x,
                    y
                ));
            }
        }
    }
    let nonempty = files.len();
    println!("fuzz {target}: {nonempty} inputs compared");
    assert!(
        fails.is_empty(),
        "{} differences:\n{}",
        fails.len(),
        fails.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
}

fn all_inputs(tag: &str) -> Vec<PathBuf> {
    let d = scratch("fuzz-mutants", tag);
    let mut v = corpus_files();
    v.extend(mutants(&d, 700));
    v
}

#[test]
fn read_fuzzer() {
    compare("read", &all_inputs("read"));
}

#[test]
fn readapi_fuzzer() {
    compare("readapi", &all_inputs("readapi"));
}

#[test]
fn colormap_fuzzer() {
    compare("colormap", &all_inputs("colormap"));
}

#[test]
fn transformations_fuzzer() {
    compare("transformations", &all_inputs("transformations"));
}

/// `fuzz_all` through the driver binary on the plain corpus: exits 0, and a non-PNG / tiny input is accepted.
#[test]
fn driver_all_targets_and_small_inputs() {
    let d = scratch("fuzz-driver", "x");
    fs::write(d.join("tiny"), b"abc").unwrap();
    fs::write(d.join("text"), b"not a png at all, just some text").unwrap();
    fs::write(d.join("empty"), b"").unwrap();
    let r = run(Path::new(RUST), &["tiny", "text", "empty", "."], None, &d);
    assert_eq!(r.code, Some(0), "{}", String::from_utf8_lossy(&r.stderr));
}
