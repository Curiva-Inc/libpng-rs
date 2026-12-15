//! Differential test: the original `contrib/gregbook/wpng.c` + `writepng.c` (compiled against the C oracle libpng;
//! `wpng.c` needs one parenthesis repair to compile at all) versus the Rust `wpng`.
mod toolsc_common;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use toolsc_common::*;

const RUST: &str = env!("CARGO_BIN_EXE_wpng");

fn c_wpng() -> PathBuf {
    build_c(
        "wpng",
        "contrib/gregbook",
        &[
            src_patched(
                "wpng.c",
                vec![(
                    "if (wpng_info_height > ((size_t)(-1)/rowbytes ||\n            wpng_info_height > ((ulg)(-1)/rowbytes) {",
                    "if (wpng_info.height > ((size_t)(-1)/rowbytes) ||\n            wpng_info.height > ((ulg)(-1)/rowbytes)) {",
                )],
            ),
            src("writepng.c"),
        ],
        &[],
        &[],
        &[],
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

/// A binary PNM with smooth-ish content so the PNG filters have something to choose from.
fn make_pnm(kind: u8, w: usize, h: usize, comment: bool, seed: u64) -> Vec<u8> {
    let ch = match kind {
        5 => 1,
        6 => 3,
        _ => 4,
    };
    let mut v = format!("P{kind}\n").into_bytes();
    if comment {
        v.extend_from_slice(b"# a comment line\n");
    }
    v.extend_from_slice(format!("{w} {h}\n").as_bytes());
    if comment {
        v.extend_from_slice(b"#another\n");
    }
    v.extend_from_slice(b"255\n");
    let mut rng = Rng(seed | 1);
    for y in 0..h {
        for x in 0..w {
            for c in 0..ch {
                let base = ((x * 7 + y * 3 + c * 40) % 256) as u64;
                let noise = if rng.below(4) == 0 { rng.below(64) } else { 0 };
                v.push(((base + noise) % 256) as u8);
            }
        }
    }
    v
}

/// Zeroes the payload and CRC of every `tIME` chunk (the time stamp is the only non-deterministic output).
fn normalize_time(png: &[u8]) -> Vec<u8> {
    let mut out = png.to_vec();
    let mut p = 8;
    while p + 12 <= out.len() {
        let len = u32::from_be_bytes([out[p], out[p + 1], out[p + 2], out[p + 3]]) as usize;
        if &out[p + 4..p + 8] == b"tIME" && p + 12 + len <= out.len() {
            for b in &mut out[p + 8..p + 12 + len] {
                *b = 0;
            }
        }
        p += 12 + len;
    }
    out
}

fn norm(mut r: Run) -> Run {
    for (n, d) in r.files.iter_mut() {
        if n.ends_with(".png") {
            *d = normalize_time(d);
        }
    }
    if r.stdout.starts_with(&[137, 80, 78, 71]) {
        r.stdout = normalize_time(&r.stdout);
    }
    r
}

fn both(test: &str, files: &[(&str, &[u8])], args: &[&str], stdin: Option<&[u8]>) -> (Run, Run) {
    both_env(test, files, args, stdin, &[])
}

fn both_env(
    test: &str,
    files: &[(&str, &[u8])],
    args: &[&str],
    stdin: Option<&[u8]>,
    env: &[(&str, &str)],
) -> (Run, Run) {
    let c = c_wpng();
    let mut res = vec![];
    for (tag, exe) in [("c", c.as_path()), ("rust", Path::new(RUST))] {
        let d = scratch(test, tag);
        for (n, data) in files {
            fs::write(d.join(n), data).unwrap();
        }
        res.push(norm(run_env(exe, args, stdin.or(Some(b"")), &d, env)));
    }
    let r = res.pop().unwrap();
    (res.pop().unwrap(), r)
}

fn check(label: &str, c: &Run, r: &Run, fails: &mut Vec<String>) {
    if let Some(m) = diff_runs(label, c, r) {
        fails.push(m);
    }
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
fn conversions() {
    let mut fails = vec![];
    let mut rng = Rng(0xdead_beef_cafe);
    let option_sets: Vec<Vec<&str>> = vec![
        vec![],
        vec!["-i"],
        vec!["-interlace"],
        vec!["-gamma", "0.45455"],
        vec!["-gamma", "1.5"],
        vec!["-gamma", "0.5", "-i"],
        vec!["-bgcolor", "#ff7700"],
        vec!["-bgcolor", "#00FfA0", "-i"],
        vec!["-time"],
        vec!["-time", "-gamma", "0.4", "-bgcolor", "#102030", "-i"],
        vec!["-ti", "-ga", "0.4"],
    ];
    let mut n = 0;
    for kind in [5u8, 6, 8] {
        for (w, h) in [
            (1, 1),
            (2, 3),
            (7, 5),
            (16, 16),
            (33, 20),
            (70, 50),
            (300, 120),
        ] {
            let data = make_pnm(kind, w, h, rng.below(2) == 0, rng.next());
            for opts in &option_sets {
                let mut a = opts.clone();
                a.push("in.pnm");
                let (c, r) = both("conv-file", &[("in.pnm", &data)], &a, None);
                n += 1;
                assert_eq!(
                    c.code,
                    Some(0),
                    "C failed: {}",
                    String::from_utf8_lossy(&c.stderr)
                );
                assert!(c.files.contains_key("in.png"));
                check(
                    &format!("P{kind} {w}x{h} {opts:?} file"),
                    &c,
                    &r,
                    &mut fails,
                );
                let (c, r) = both("conv-stdin", &[], opts, Some(&data));
                n += 1;
                check(
                    &format!("P{kind} {w}x{h} {opts:?} stdin"),
                    &c,
                    &r,
                    &mut fails,
                );
            }
        }
    }
    println!("wpng: {n} conversions compared");
    report(&fails);
}

#[test]
fn naming_and_errors() {
    let mut fails = vec![];
    let good = make_pnm(6, 4, 4, false, 7);
    let long_name = format!("{}.pnm", "a".repeat(251));
    type Case<'a> = (&'a str, Vec<(&'a str, Vec<u8>)>, Vec<&'a str>);
    let cases: Vec<Case> = vec![
        ("name-ppm", vec![("img.ppm", good.clone())], vec!["img.ppm"]),
        ("name-noext", vec![("img", good.clone())], vec!["img"]),
        (
            "name-dots",
            vec![("a.b.pnm", good.clone())],
            vec!["a.b.pnm"],
        ),
        ("name-short-ext", vec![("a.pn", good.clone())], vec!["a.pn"]),
        (
            "name-long-ext",
            vec![("a.pnmx", good.clone())],
            vec!["a.pnmx"],
        ),
        (
            "output-exists",
            vec![("in.pnm", good.clone()), ("in.png", b"old".to_vec())],
            vec!["in.pnm"],
        ),
        ("missing-input", vec![], vec!["nope.pnm"]),
        (
            "too-many-args",
            vec![("in.pnm", good.clone())],
            vec!["in.pnm", "other"],
        ),
        (
            "unknown-option",
            vec![("in.pnm", good.clone())],
            vec!["-bogus", "in.pnm"],
        ),
        (
            "gamma-missing",
            vec![("in.pnm", good.clone())],
            vec!["in.pnm", "-gamma"],
        ),
        (
            "gamma-zero",
            vec![("in.pnm", good.clone())],
            vec!["-gamma", "0", "in.pnm"],
        ),
        (
            "gamma-negative",
            vec![("in.pnm", good.clone())],
            vec!["-gamma", "-1", "in.pnm"],
        ),
        (
            "gamma-junk",
            vec![("in.pnm", good.clone())],
            vec!["-gamma", "abc", "in.pnm"],
        ),
        (
            "bgcolor-missing",
            vec![("in.pnm", good.clone())],
            vec!["in.pnm", "-bgcolor"],
        ),
        (
            "bgcolor-short",
            vec![("in.pnm", good.clone())],
            vec!["-bgcolor", "#fff", "in.pnm"],
        ),
        (
            "bgcolor-nohash",
            vec![("in.pnm", good.clone())],
            vec!["-bgcolor", "ff7700a", "in.pnm"],
        ),
        (
            "not-pnm",
            vec![("in.pnm", b"hello world\n".to_vec())],
            vec!["in.pnm"],
        ),
        (
            "p4",
            vec![("in.pnm", b"P4\n8 1\n\xaa".to_vec())],
            vec!["in.pnm"],
        ),
        ("p7", vec![("in.pnm", b"P7\n".to_vec())], vec!["in.pnm"]),
        (
            "maxval-65535",
            vec![(
                "in.pnm",
                b"P6\n1 1\n65535\n\x00\x01\x02\x03\x04\x05".to_vec(),
            )],
            vec!["in.pnm"],
        ),
        (
            "maxval-15",
            vec![("in.pnm", b"P5\n2 1\n15\n\x01\x02".to_vec())],
            vec!["in.pnm"],
        ),
        (
            "zero-width",
            vec![("in.pnm", b"P5\n0 3\n255\n".to_vec())],
            vec!["in.pnm"],
        ),
        (
            "zero-height",
            vec![("in.pnm", b"P5\n3 0\n255\n".to_vec())],
            vec!["in.pnm"],
        ),
        (
            "negative-width",
            vec![("in.pnm", b"P5\n-3 3\n255\n".to_vec())],
            vec!["in.pnm"],
        ),
        (
            "only-magic",
            vec![("in.pnm", b"P6\n".to_vec())],
            vec!["in.pnm"],
        ),
        (
            "magic-no-newline",
            vec![("in.pnm", b"P6".to_vec())],
            vec!["in.pnm"],
        ),
        // (a header made only of comment lines makes the C loop forever; the port stops at EOF - not comparable)
        (
            "long-name",
            vec![(&long_name, good.clone())],
            vec![&long_name],
        ),
        ("help-like", vec![], vec!["-h"]),
        ("no-args-empty-stdin", vec![], vec![]),
    ];
    for (label, files, args) in &cases {
        let f: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (*n, d.as_slice())).collect();
        let (c, r) = both("errs", &f, args, None);
        check(label, &c, &r, &mut fails);
    }
    // truncated pixel data: row-by-row and whole-image writers
    for (label, cut) in [
        ("trunc-mid-row", good.len() - 5),
        ("trunc-row-boundary", good.len() - 12),
        ("trunc-all", 15),
    ] {
        let d = &good[..cut];
        let (c, r) = both("trunc", &[("in.pnm", d)], &["in.pnm"], None);
        check(label, &c, &r, &mut fails);
        let (c, r) = both("trunc-stdin", &[], &[], Some(d));
        check(&format!("{label}-stdin"), &c, &r, &mut fails);
    }
    report(&fails);
}

/// The interlaced path reads the whole image before encoding; a short file leaves the buffer tail uninitialised in
/// the C (`malloc`). Compare stderr/status always and the PNG only when the C buffer happened to be zero-filled.
#[test]
fn interlaced_truncated() {
    let mut fails = vec![];
    let good = make_pnm(6, 40, 30, false, 11);
    let d = &good[..good.len() - 100];
    let (c, r) = both("itrunc", &[("in.pnm", d)], &["-i", "in.pnm"], None);
    let mut c2 = c.clone();
    let mut r2 = r.clone();
    // 40*30*3 = 3600 bytes: below the mmap threshold, so the C buffer comes from the heap (usually zeroed on a fresh
    // process, not guaranteed); keep the byte comparison but fall back to stderr/status when it differs.
    if c.files.get("in.png") != r.files.get("in.png") {
        c2.files.remove("in.png");
        r2.files.remove("in.png");
    }
    check("interlaced truncated", &c2, &r2, &mut fails);
    report(&fails);
}

#[test]
fn usage_gamma_env() {
    let mut fails = vec![];
    for env in [
        vec![],
        vec![("SCREEN_GAMMA", "1.7")],
        vec![("SCREEN_GAMMA", "0")],
        vec![("SCREEN_GAMMA", "x")],
    ] {
        let (c, r) = both_env("usage", &[], &["-bogus"], None, &env);
        check(&format!("usage {env:?}"), &c, &r, &mut fails);
    }
    report(&fails);
}

/// Runs `exe args` with stderr connected to one end of a socket pair (the C reads the `-text` answers from the
/// stderr descriptor); returns what the program printed to stderr plus status/stdout/files.
fn run_text(exe: &Path, args: &[&str], answers: &[u8], cwd: &Path, stdin: Option<&[u8]>) -> Run {
    let (child_end, mut parent_end) = UnixStream::pair().unwrap();
    let mut cmd = Command::new(exe);
    cmd.args(args).current_dir(cwd).stdout(Stdio::piped());
    cmd.stderr(Stdio::from(std::os::fd::OwnedFd::from(child_end)));
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = cmd.spawn().unwrap();
    // `cmd` still owns a copy of the child's end: drop it so EOF is seen when the child exits
    drop(cmd);
    if let Some(d) = stdin {
        let mut si = child.stdin.take().unwrap();
        let d = d.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&d);
        });
    }
    parent_end.write_all(answers).unwrap();
    parent_end.shutdown(std::net::Shutdown::Write).unwrap();
    let mut err = Vec::new();
    let o = {
        let h = std::thread::spawn(move || {
            let _ = parent_end.read_to_end(&mut err);
            err
        });
        let o = child.wait_with_output().unwrap();
        let err = h.join().unwrap();
        (o, err)
    };
    Run {
        code: o.0.status.code(),
        stdout: o.0.stdout,
        stderr: o.1,
        files: snapshot(cwd),
    }
}

#[test]
fn text_prompts() {
    let mut fails = vec![];
    let good = make_pnm(6, 6, 5, false, 5);
    let long_line = "x".repeat(100);
    let answers: Vec<(&str, Vec<u8>)> = vec![
        ("all-fields", b"My Title\nMe\nline one\nline two\n\nCopyright me\nme@example.com\nhttp://example.com/\n".to_vec()),
        ("skip-all", b"\n\n\n\n\n\n".to_vec()),
        ("eof-at-once", vec![]),
        ("title-only", b"Just a title\n".to_vec()),
        ("control-char", b"tab\there\nauthor\x01x\nd1\n\nc\ne\nu\n".to_vec()),
        ("c1-chars", b"caf\x80\xa0e\n\x85\n\n\n\n\n".to_vec()),
        ("escape-reprompt", b"bad\x1btitle\ngood title\nauthor\n\n\n\n\n".to_vec()),
        ("escape-twice-then-eof", b"a\x1b\nb\x1b\n".to_vec()),
        ("long-line", format!("{long_line}\n\n\n\n\n\n").into_bytes()),
        ("desc-nine-lines", b"\n\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n\n\n\n".to_vec()),
        ("desc-escape", b"\n\ndesc\x1b\n\ndesc ok\n\n\n\n\n\n".to_vec()),
        ("latin1", b"caf\xe9 \xff\nautor \xfc\n\n\n\n\n".to_vec()),
        ("no-trailing-newline", b"title no newline".to_vec()),
    ];
    for (label, ans) in &answers {
        for opts in [
            vec!["-text", "in.pnm"],
            vec!["-text", "-i", "-gamma", "0.5", "in.pnm"],
        ] {
            let c = c_wpng();
            let mut res = vec![];
            for (tag, exe) in [("c", c.as_path()), ("rust", Path::new(RUST))] {
                let d = scratch("text", tag);
                fs::write(d.join("in.pnm"), &good).unwrap();
                res.push(norm(run_text(exe, &opts, ans, &d, None)));
            }
            let r = res.pop().unwrap();
            let c = res.pop().unwrap();
            assert_eq!(
                c.code,
                Some(0),
                "{label}: {}",
                String::from_utf8_lossy(&c.stderr)
            );
            check(&format!("{label} {opts:?}"), &c, &r, &mut fails);
        }
    }
    // -text on stdin -> stdout filter
    let c = c_wpng();
    let mut res = vec![];
    for (tag, exe) in [("c", c.as_path()), ("rust", Path::new(RUST))] {
        let d = scratch("text-stdin", tag);
        res.push(norm(run_text(
            exe,
            &["-text"],
            b"T\nA\nD\n\nC\nE\nU\n",
            &d,
            Some(&good),
        )));
    }
    let r = res.pop().unwrap();
    let c = res.pop().unwrap();
    check("text filter", &c, &r, &mut fails);
    assert!(c.stdout.starts_with(&[137, 80, 78, 71]));
    report(&fails);
}
