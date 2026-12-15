//! Differential test of the `pngfix` port against the ORIGINAL C `contrib/tools/pngfix.c` (compiled with gcc against
//! the C oracle libpng/zlib): same inputs, same options, compare stdout, stderr, exit status and every file written.
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn rust_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pngfix"))
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Option sets (the file `in.png` is appended).
fn full_sets() -> Vec<Vec<String>> {
    vec![
        s(&[]),
        s(&["-q"]),
        s(&["-q", "-q"]),
        s(&["-e"]),
        s(&["-w"]),
        s(&["-e", "-w"]),
        s(&["-v"]),
        s(&["-v", "-v"]),
        s(&["--verbose", "--verbose", "--verbose"]),
        s(&["--debug"]),
        s(&["-o"]),
        s(&["--optimize", "-e", "-w"]),
        s(&["--out=out.png"]),
        s(&["--out=out.png", "-o"]),
        s(&["--out=out.png", "--strip=crc"]),
        s(&["--out=out.png", "--strip=unsafe", "-e"]),
        s(&["--out=out.png", "--strip=unused"]),
        s(&["--out=out.png", "--strip=transform"]),
        s(&["--out=out.png", "--strip=color"]),
        s(&["--out=out.png", "--strip=all", "-e"]),
        s(&["--out=out.png", "--strip=none"]),
        s(&["--max", "--out=out.png"]),
        s(&["--max=1000", "--out=out.png"]),
        s(&["--max=17", "--out=out.png", "-e"]),
        s(&["--max=0", "--out=out.png"]),
        s(&["--max=1", "--out=out.png", "--strip=none", "-o"]),
        s(&["--suffix=.fix"]),
        s(&["--prefix=p_"]),
        s(&["--prefix=p_", "--suffix=.s", "-e"]),
        s(&[
            "--out=out.png",
            "-o",
            "-e",
            "-w",
            "-v",
            "--max=100",
            "--strip=all",
        ]),
    ]
}

fn core_sets() -> Vec<Vec<String>> {
    vec![
        s(&[]),
        s(&["-e", "-w"]),
        s(&["-q", "-e"]),
        s(&["-o", "--out=out.png", "-e"]),
        s(&["--out=out.png", "--max=50", "-e"]),
        s(&["--out=out.png", "--strip=all", "-v"]),
        s(&["--debug", "--out=out.png", "-o"]),
    ]
}

struct Job {
    name: String,
    data: Vec<u8>,
    args: Vec<String>,
}

/// Run one C/Rust pair; `None` if identical.
fn run_pair(job: &Job, c: &std::path::Path, r: &std::path::Path) -> Option<String> {
    let base = scratch("pngfix");
    let dc = base.join("c");
    let dr = base.join("r");
    std::fs::create_dir_all(&dc).unwrap();
    std::fs::create_dir_all(&dr).unwrap();
    std::fs::write(dc.join("in.png"), &job.data).unwrap();
    std::fs::write(dr.join("in.png"), &job.data).unwrap();
    let mut args = job.args.clone();
    args.push("in.png".to_string());
    let rc = run_in(&dc, c, "pngfix", &args, None);
    let rr = run_in(&dr, r, "pngfix", &args, None);
    let d = describe_diff(&rc, &rr);
    if d.is_empty() {
        let _ = std::fs::remove_dir_all(&base);
        None
    } else {
        let keep = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("pngfix-fail-{}.png", job.name.replace('/', "_")));
        let _ = std::fs::write(&keep, &job.data);
        let _ = std::fs::remove_dir_all(&base);
        Some(format!(
            "{} args {:?} (input saved to {}):\n{}",
            job.name,
            job.args,
            keep.display(),
            d
        ))
    }
}

fn run_jobs(label: &str, jobs: Vec<Job>) {
    let c = c_tool("pngfix");
    let r = rust_bin();
    let n = jobs.len();
    let next = AtomicUsize::new(0);
    let fails: Mutex<Vec<String>> = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= n {
                    break;
                }
                if let Some(m) = run_pair(&jobs[i], &c, &r) {
                    fails.lock().unwrap().push(m);
                }
            });
        }
    });
    let fails = fails.into_inner().unwrap();
    for f in fails.iter().take(12) {
        eprintln!("MISMATCH {f}");
    }
    assert!(
        fails.is_empty(),
        "{label}: {} of {n} C-vs-Rust comparisons differ",
        fails.len()
    );
    eprintln!("{label}: {n} comparisons identical");
}

#[test]
fn corpus_all_option_sets() {
    let mut jobs = Vec::new();
    for (name, data) in corpus() {
        for a in full_sets() {
            jobs.push(Job {
                name: name.clone(),
                data: data.clone(),
                args: a,
            });
        }
    }
    run_jobs("corpus x full option sets", jobs);
}

#[test]
fn mutated_corpus() {
    let base: Vec<(String, Vec<u8>)> = corpus()
        .into_iter()
        .filter(|(n, _)| n.contains("pngsuite/") && n.ends_with(".png"))
        .collect();
    let sets = core_sets();
    let mut jobs = Vec::new();
    for seed in 0..600u64 {
        let (n, d) = &base[(seed as usize) % base.len()];
        let m = mutate(d, seed);
        for a in &sets {
            jobs.push(Job {
                name: format!("mut{seed}-{n}"),
                data: m.clone(),
                args: a.clone(),
            });
        }
    }
    run_jobs("mutated pngsuite x core option sets", jobs);
}

#[test]
fn mutated_testpngs_and_crashers() {
    let base: Vec<(String, Vec<u8>)> = corpus()
        .into_iter()
        .filter(|(n, _)| !n.contains("pngsuite/"))
        .collect();
    let sets = core_sets();
    let mut jobs = Vec::new();
    for seed in 1000..1300u64 {
        let (n, d) = &base[(seed as usize) % base.len()];
        let m = mutate(d, seed);
        for a in &sets {
            jobs.push(Job {
                name: format!("mut{seed}-{n}"),
                data: m.clone(),
                args: a.clone(),
            });
        }
    }
    run_jobs("mutated testpngs/crashers x core option sets", jobs);
}

/// Streams whose zlib header claims a smaller window than the data needs ("invalid distance too far back"),
/// header-check errors, over-large windows, IDAT split into many chunks; plus mutations of them.
#[test]
fn too_far_back_and_window_optimisation() {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for &(w, h, period) in &[
        (100u32, 60u32, 20u32),
        (300, 200, 7),
        (300, 200, 30),
        (300, 200, 55),
        (300, 200, 90),
        (60, 400, 150),
    ] {
        for hdr in [
            None,
            Some(8u8),
            Some(9),
            Some(10),
            Some(11),
            Some(12),
            Some(13),
            Some(14),
            Some(15),
        ] {
            for fix in [true, false] {
                for split in [0usize, 3001, 77] {
                    if hdr.is_none() && !fix {
                        continue;
                    }
                    files.push((
                        format!("far-{w}x{h}p{period}-{hdr:?}-{fix}-{split}"),
                        far_back_png(w, h, period, hdr, fix, split),
                    ));
                }
            }
        }
    }
    let sets = vec![
        s(&[]),
        s(&["-e", "-w"]),
        s(&["-o", "-e", "--out=out.png"]),
        s(&["--out=out.png", "-v"]),
        s(&["--max=999", "--out=out.png", "-e"]),
        s(&["--max", "--out=out.png", "-o"]),
        s(&["--max=1", "--out=out.png", "-q"]),
        s(&["--debug", "--out=out.png"]),
    ];
    let mut jobs = Vec::new();
    for (n, d) in &files {
        for a in &sets {
            jobs.push(Job {
                name: n.clone(),
                data: d.clone(),
                args: a.clone(),
            });
        }
    }
    run_jobs("too-far-back streams x option sets", jobs);

    let mut jobs = Vec::new();
    for seed in 0..250u64 {
        let (n, d) = &files[(seed as usize * 7) % files.len()];
        let m = mutate(d, 5000 + seed);
        for a in &sets {
            jobs.push(Job {
                name: format!("mutfar{seed}-{n}"),
                data: m.clone(),
                args: a.clone(),
            });
        }
    }
    run_jobs("mutated too-far-back streams x option sets", jobs);
}

/// A direct check that the construction above really produces the interesting outputs (TFB / OPT / CHK / SKP lines).
#[test]
fn too_far_back_corpus_exercises_all_summary_kinds() {
    let r = rust_bin();
    let dir = scratch("pngfix-kinds");
    let mut seen = std::collections::BTreeSet::new();
    let mut inputs = Vec::new();
    for period in [3u32, 55] {
        for hdr in [None, Some(9u8), Some(11), Some(14), Some(15)] {
            for fix in [true, false] {
                inputs.push(far_back_png(300, 200, period, hdr, fix, 0));
            }
        }
    }
    // a damaged stream (SKP)
    let mut dmg = far_back_png(300, 200, 3, None, true, 0);
    let n = dmg.len() / 2;
    dmg[n] ^= 0xff;
    inputs.push(dmg);
    for inp in inputs {
        std::fs::write(dir.join("in.png"), inp).unwrap();
        let o = run_in(&dir, &r, "pngfix", &s(&["-o", "in.png"]), None);
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(k) = l.split(' ').nth(1) {
                seen.insert(k.to_string());
            }
        }
    }
    for k in ["OK", "TFB", "OPT", "CHK", "SKP"] {
        assert!(
            seen.contains(k),
            "summary kind {k} never produced: {seen:?}"
        );
    }
}

/// Command-line handling, unusual invocations and failure paths.
#[test]
fn command_line_and_failure_paths() {
    let c = c_tool("pngfix");
    let r = rust_bin();
    let suite = corpus();
    let good = suite
        .iter()
        .find(|(n, _)| n.ends_with("basn2c08.png"))
        .unwrap()
        .1
        .clone();
    let ihdr_only = {
        let mut v = SIG.to_vec();
        v.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]));
        v
    };
    let long = "x".repeat(5000);
    let mid = "y".repeat(4090);
    #[allow(clippy::type_complexity)]
    let cases: Vec<(&str, Vec<String>, Option<Vec<u8>>)> = vec![
        ("no args", s(&[]), None),
        ("bad option", s(&["-x", "in.png"]), None),
        ("lone dash", s(&["-"]), None),
        ("bad long", s(&["--bogus"]), None),
        ("options only", s(&["-q", "-e"]), None),
        ("missing file", s(&["nonexistent.png"]), None),
        (
            "missing file -q -q",
            s(&["-q", "-q", "nonexistent.png"]),
            None,
        ),
        ("missing then good", s(&["nonexistent.png", "in.png"]), None),
        ("directory input", s(&["."]), None),
        ("directory input -e", s(&["-e", "."]), None),
        (
            "out in missing dir",
            s(&["--out=nodir/x.png", "in.png"]),
            None,
        ),
        ("out to /dev/full", s(&["--out=/dev/full", "in.png"]), None),
        (
            "out to /dev/full max",
            s(&["--out=/dev/full", "--max", "in.png"]),
            None,
        ),
        (
            "out to /dev/null",
            s(&["--out=/dev/null", "-e", "in.png"]),
            None,
        ),
        ("out equals input", s(&["--out=in.png", "in.png"]), None),
        (
            "two files, suffix",
            s(&["--suffix=.o", "in.png", "in.png"]),
            None,
        ),
        (
            "two files, one out",
            s(&["--out=a.png", "in.png", "in.png"]),
            None,
        ),
        (
            "two files, prefix, bad second",
            s(&["--prefix=q_", "in.png", "nope.png"]),
            None,
        ),
        ("max=abc", s(&["--max=abc", "--out=o.png", "in.png"]), None),
        ("max=-5", s(&["--max=-5", "--out=o.png", "in.png"]), None),
        (
            "max=4294967297",
            s(&["--max=4294967297", "--out=o.png", "in.png"]),
            None,
        ),
        ("max= 12", s(&["--max= 12", "--out=o.png", "in.png"]), None),
        ("empty out name", s(&["--out=", "in.png"]), None),
        ("name too long", s(&[long.as_str()]), None),
        (
            "name too long, prefix",
            s(&["--prefix=pre_", long.as_str()]),
            None,
        ),
        (
            "name too long, suffix",
            s(&["--suffix=.sfx", long.as_str()]),
            None,
        ),
        (
            "name just too long with prefix",
            s(&["--prefix=ABCDEFGHIJ", mid.as_str()]),
            None,
        ),
        (
            "name just too long with suffix",
            s(&["--suffix=ABCDEFGHIJ", mid.as_str()]),
            None,
        ),
        (
            "prefix too long then good file",
            s(&[
                "--prefix=ABCDEFGHIJ",
                "--suffix=zzzzzzzzzzzzzzz",
                mid.as_str(),
                "in.png",
            ]),
            None,
        ),
        (
            "suffix too long then out reuse",
            s(&["--prefix=P_", "--suffix=ABCDEFGHIJ", mid.as_str(), "in.png"]),
            None,
        ),
        (
            "verbose x8 wraps",
            s(&["-v", "-v", "-v", "-v", "-v", "-v", "-v", "-v", "in.png"]),
            None,
        ),
        ("quiet x3", s(&["-q", "-q", "-q", "in.png"]), None),
        (
            "strip then none",
            s(&["--strip=all", "--strip=none", "--out=o.png", "in.png"]),
            None,
        ),
        (
            "max then strip none",
            s(&["--max=100", "--strip=none", "--out=o.png", "in.png"]),
            None,
        ),
        ("stdin pipe", s(&["/dev/stdin"]), Some(good.clone())),
        (
            "stdin pipe -e",
            s(&["-e", "-o", "/dev/stdin"]),
            Some(good.clone()),
        ),
        ("ihdr only", s(&["-e", "ihdr.png"]), None),
        ("empty file", s(&["-e", "empty.png"]), None),
        ("short file", s(&["-e", "short.png"]), None),
        ("not a png", s(&["-e", "text.png"]), None),
    ];
    for (label, args, stdin) in cases {
        let base = scratch("pngfix-cli");
        let mut res = Vec::new();
        for (sub, exe) in [("c", &c), ("r", &r)] {
            let d = base.join(sub);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("in.png"), &good).unwrap();
            std::fs::write(d.join("ihdr.png"), &ihdr_only).unwrap();
            std::fs::write(d.join("empty.png"), b"").unwrap();
            std::fs::write(d.join("short.png"), &good[..5]).unwrap();
            std::fs::write(
                d.join("text.png"),
                b"this is not a png file at all, not even close",
            )
            .unwrap();
            res.push(run_in(&d, exe, "pngfix", &args, stdin.as_deref()));
        }
        let d = describe_diff(&res[0], &res[1]);
        assert!(d.is_empty(), "case {label:?} args {args:?}:\n{d}");
    }
}

/// The program name in the usage text is argv[0].
#[test]
fn usage_uses_argv0() {
    let c = c_tool("pngfix");
    let r = rust_bin();
    let d = scratch("pngfix-argv0");
    for name in ["pngfix", "./some/other/prog name", ""] {
        let a = run_in(&d, &c, name, &[], None);
        let b = run_in(&d, &r, name, &[], None);
        assert_eq!(a, b, "argv0 {name:?}");
        assert_eq!(a.code, Some(255));
    }
}

/// Every file name goes through byte-exact (non UTF-8, spaces, control characters in messages).
#[test]
fn odd_file_names() {
    use std::os::unix::ffi::OsStrExt;
    let c = c_tool("pngfix");
    let r = rust_bin();
    let suite = corpus();
    let good = suite
        .iter()
        .find(|(n, _)| n.ends_with("basn0g02.png"))
        .unwrap()
        .1
        .clone();
    let mut bad = good.clone();
    let n = bad.len();
    bad[n - 20] ^= 0x33;
    for (label, name) in [
        ("space", b"a b.png".to_vec()),
        ("latin1", vec![b'f', 0xe9, 0xff, b'.', b'p', b'n', b'g']),
        ("newline", b"a\nb.png".to_vec()),
        ("percent", b"%s%d%n.png".to_vec()),
    ] {
        for data in [&good, &bad] {
            for extra in [vec!["-e".to_string(), "-w".to_string()], vec![]] {
                let base = scratch("pngfix-names");
                let mut res = Vec::new();
                for (sub, exe) in [("c", &c), ("r", &r)] {
                    let d = base.join(sub);
                    std::fs::create_dir_all(&d).unwrap();
                    std::fs::write(d.join(std::ffi::OsStr::from_bytes(&name)), data).unwrap();
                    let mut args: Vec<std::ffi::OsString> = extra.iter().map(Into::into).collect();
                    args.push("--out=o.png".into());
                    args.push(std::ffi::OsStr::from_bytes(&name).into());
                    let args: Vec<String> = args
                        .iter()
                        .map(|a| unsafe { String::from_utf8_unchecked(a.as_bytes().to_vec()) })
                        .collect();
                    res.push(run_in(&d, exe, "pngfix", &args, None));
                }
                let d = describe_diff(&res[0], &res[1]);
                assert!(d.is_empty(), "name {label}:\n{d}");
            }
        }
    }
}
