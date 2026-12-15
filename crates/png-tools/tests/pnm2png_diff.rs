//! Differential test: the original `contrib/pngminus/pnm2png.c` versus the Rust `pnm2png`: PNM files produced from
//! the PngSuite by the C png2pnm (P2/P3/P5/P6 + alpha PGMs), hand-written P1-P6 files (comments, odd maxvals,
//! truncation, junk tokens), every option, error paths.
mod toolsc_common;
use std::fs;
use std::path::{Path, PathBuf};
use toolsc_common::*;

const RUST: &str = env!("CARGO_BIN_EXE_pnm2png");

fn c_pnm2png() -> PathBuf {
    build_c(
        "pnm2png",
        "contrib/pngminus",
        &[src("pnm2png.c")],
        &[],
        &[],
        &[],
        &[],
    )
}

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

fn both(test: &str, files: &[(&str, &[u8])], args: &[&str], stdin: Option<&[u8]>) -> (Run, Run) {
    let c = c_pnm2png();
    let mut res = vec![];
    for (tag, exe) in [("c", c.as_path()), ("rust", Path::new(RUST))] {
        let d = scratch(test, tag);
        for (n, data) in files {
            fs::write(d.join(n), data).unwrap();
        }
        res.push(run(exe, args, stdin, &d));
    }
    let r = res.pop().unwrap();
    (res.pop().unwrap(), r)
}

fn check(label: &str, c: &Run, r: &Run, fails: &mut Vec<String>) {
    if c.code.is_none() {
        // The C program died from a signal: wrapped `png_uint_32` row size arithmetic makes it write beyond its row
        // buffer (undefined behaviour). Nothing to compare; the Rust port must still exit normally, never panic.
        if !matches!(r.code, Some(c) if c != 101) {
            fails.push(format!(
                "[{label}] C crashed (UB) but Rust exit status is {:?}",
                r.code
            ));
        }
        return;
    }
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

/// Converts `png` with the C png2pnm in raw or ascii mode; returns (pnm bytes, alpha pgm bytes if any).
fn make_pnm(png: &Path, raw: bool, alpha: bool) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    // unique per call: several tests run concurrently
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let d = scratch("mkpnm", &n.to_string());
    fs::copy(png, d.join("in.png")).unwrap();
    let mut args = vec![if raw { "-r" } else { "-n" }];
    if alpha {
        args.extend(["-a", "alpha.pgm"]);
    }
    args.extend(["in.png", "out.pnm"]);
    let r = run(&c_png2pnm(), &args, None, &d);
    if r.code != Some(0) {
        return None;
    }
    Some((
        r.files.get("out.pnm")?.clone(),
        r.files.get("alpha.pgm").cloned(),
    ))
}

#[test]
fn png2pnm_roundtrip_corpus() {
    let o = oracle_libpng();
    let mut fails = vec![];
    let mut n = 0;
    let mut dirs: Vec<PathBuf> = vec![];
    for d in [
        "contrib/pngsuite",
        "contrib/pngsuite/interlaced",
        "contrib/testpngs",
        "contrib/testpngs/badpal",
    ] {
        dirs.extend(pngs_in(&o.join(d)));
    }
    dirs.push(o.join("pngtest.png"));
    for p in dirs {
        let name = p.strip_prefix(&o).unwrap().display().to_string();
        for raw in [true, false] {
            for alpha in [false, true] {
                let Some((pnm, al)) = make_pnm(&p, raw, alpha) else {
                    continue;
                };
                let mut files: Vec<(&str, &[u8])> = vec![("in.pnm", &pnm)];
                let mut args: Vec<&str> = vec![];
                if let Some(a) = &al {
                    files.push(("alpha.pgm", a));
                    args.extend(["-a", "alpha.pgm"]);
                }
                for interlace in [false, true] {
                    let mut a2 = args.clone();
                    if interlace {
                        a2.push("-i");
                    }
                    let mut to_file = a2.clone();
                    to_file.extend(["in.pnm", "out.png"]);
                    let (c, r) = both("rt", &files, &to_file, None);
                    n += 1;
                    check(
                        &format!("{name} raw={raw} alpha={alpha} i={interlace} file"),
                        &c,
                        &r,
                        &mut fails,
                    );
                    assert_eq!(
                        c.code,
                        Some(0),
                        "{name}: C failed {}",
                        String::from_utf8_lossy(&c.stderr)
                    );
                    if !interlace {
                        // stdin -> stdout
                        let (c, r) = both("rt-stdin", &files[1..], &a2, Some(&pnm));
                        n += 1;
                        check(
                            &format!("{name} raw={raw} alpha={alpha} stdin"),
                            &c,
                            &r,
                            &mut fails,
                        );
                    }
                }
            }
        }
    }
    println!("pnm2png roundtrip: {n} conversions compared");
    assert!(n > 800);
    report(&fails);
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

fn pnm_text(rng: &mut Rng) -> Vec<u8> {
    let magic = [
        "P1", "P2", "P3", "P4", "P5", "P6", "P7", "P8", "P0", "P9", "Q6", "P66", "P",
    ][rng.below(13) as usize];
    let w = [0u64, 1, 2, 3, 4, 5, 7, 8, 9, 17, 33][rng.below(11) as usize];
    let h = [0u64, 1, 2, 3, 5, 8, 9][rng.below(7) as usize];
    let maxval = [
        0u64,
        1,
        2,
        3,
        4,
        7,
        15,
        16,
        100,
        255,
        256,
        1000,
        65535,
        65536,
        4294967296,
        99999999999,
    ][rng.below(16) as usize];
    let seps = [
        "\n",
        " ",
        "\r\n",
        "\n\n",
        "  ",
        "\t",
        " # comment\n",
        "\n# c1\n# c2\n",
        "\r",
    ];
    let mut v = Vec::new();
    let tok = |v: &mut Vec<u8>, t: String, rng: &mut Rng| {
        // occasionally add leading zeros or a sign
        match rng.below(10) {
            0 => v.extend_from_slice(b"00"),
            1 => v.extend_from_slice(b"+"),
            2 => v.extend_from_slice(b"0"),
            _ => {}
        }
        v.extend_from_slice(t.as_bytes());
    };
    v.extend_from_slice(magic.as_bytes());
    v.extend_from_slice(seps[rng.below(9) as usize].as_bytes());
    tok(&mut v, w.to_string(), rng);
    v.extend_from_slice(seps[rng.below(9) as usize].as_bytes());
    tok(&mut v, h.to_string(), rng);
    v.extend_from_slice(seps[rng.below(9) as usize].as_bytes());
    if !matches!(magic, "P1" | "P4") || rng.below(4) == 0 {
        tok(&mut v, maxval.to_string(), rng);
        v.extend_from_slice(seps[rng.below(9) as usize].as_bytes());
    }
    let n = (w * h * 3 * 2 + 8) as usize;
    let cut = if rng.below(3) == 0 {
        rng.below(n as u64 + 1) as usize
    } else {
        n
    };
    let ascii = matches!(magic, "P1" | "P2" | "P3");
    for i in 0..cut {
        if ascii {
            let val = match rng.below(12) {
                0 => rng.below(70000),
                1 => rng.below(2),
                _ => rng.below(maxval.clamp(1, 70000) + 1),
            };
            v.extend_from_slice(val.to_string().as_bytes());
            v.extend_from_slice(seps[rng.below(6) as usize].as_bytes());
            if i % 5 == 0 && rng.below(30) == 0 {
                v.extend_from_slice(b"junk ");
            }
        } else {
            v.push(rng.below(256) as u8);
        }
    }
    v
}

#[test]
fn synthetic_pnm_inputs() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut fails = vec![];
    let mut ok = 0;
    let mut bad = 0;
    for i in 0..1500 {
        let data = pnm_text(&mut rng);
        let alpha_data = if i % 7 == 0 {
            Some(pnm_text(&mut rng))
        } else {
            None
        };
        let mut files: Vec<(&str, &[u8])> = vec![("in.pnm", &data)];
        let mut args: Vec<&str> = vec![];
        if i % 3 == 0 {
            args.push("-i");
        }
        if let Some(a) = &alpha_data {
            files.push(("alpha.pgm", a));
            args.extend(["-a", "alpha.pgm"]);
        }
        let mut a2 = args.clone();
        a2.extend(["in.pnm", "out.png"]);
        let (c, r) = both("synth", &files, &a2, None);
        if c.code == Some(0) {
            ok += 1;
        } else {
            bad += 1;
        }
        check(
            &format!(
                "synthetic #{i} {:?}",
                String::from_utf8_lossy(&data[..data.len().min(40)])
            ),
            &c,
            &r,
            &mut fails,
        );
        if i % 5 == 0 {
            // to stdout (partial output on failure must match too)
            let mut a3 = args.clone();
            a3.push("in.pnm");
            let (c, r) = both("synth-stdout", &files, &a3, None);
            check(&format!("synthetic stdout #{i}"), &c, &r, &mut fails);
        }
    }
    println!("synthetic: {ok} converted, {bad} rejected");
    assert!(ok > 100 && bad > 100);
    report(&fails);
}

#[test]
fn handwritten_cases() {
    let mut fails = vec![];
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("p1-plain", b"P1\n8 2\n10101010\n01010101\n".to_vec()),
        (
            "p1-spaced",
            b"P1\n# c\n8 2\n1 0 1 0 1 0 1 0\n0 1 0 1 0 1 0 1\n".to_vec(),
        ),
        ("p4", b"P4\n10 3\n\xaa\x80\x55\x40\xff\xc0".to_vec()),
        ("p2-depth8", b"P2\n3 2\n255\n0 128 255\n10 20 30\n".to_vec()),
        ("p2-depth1", b"P2\n3 2\n1\n0 1 0\n1 1 0\n".to_vec()),
        ("p2-depth2", b"P2\n3 2\n3\n0 1 2\n3 3 0\n".to_vec()),
        ("p2-depth4", b"P2\n3 2\n15\n0 15 7\n3 8 9\n".to_vec()),
        (
            "p2-depth16",
            b"P2\n3 2\n65535\n0 1000 65535\n256 4660 9\n".to_vec(),
        ),
        (
            "p3-depth8",
            b"P3\n2 2\n255\n255 0 0  0 255 0\n0 0 255  1 2 3\n".to_vec(),
        ),
        (
            "p3-depth16",
            b"P3\n2 1\n65535\n65535 0 0  0 65535 4660\n".to_vec(),
        ),
        (
            "p5-depth8",
            b"P5\n4 2\n255\n\x00\x40\x80\xff\x01\x02\x03\x04".to_vec(),
        ),
        (
            "p5-depth16",
            b"P5\n2 2\n65535\n\x00\x01\x10\x20\xff\xff\x80\x00".to_vec(),
        ),
        ("p5-depth1", b"P5\n8 2\n1\n\xff\x00".to_vec()),
        ("p5-depth2", b"P5\n8 2\n3\n\xff\x00\x1b\xe4\xaa".to_vec()),
        (
            "p5-depth4",
            b"P5\n8 2\n15\n\xff\x00\x1b\xe4\xaa\xbb".to_vec(),
        ),
        (
            "p6",
            b"P6\n2 2\n255\n\xff\x00\x00\x00\xff\x00\x00\x00\xff\x01\x02\x03".to_vec(),
        ),
        (
            "p6-truncated",
            b"P6\n2 2\n255\n\xff\x00\x00\x00\xff".to_vec(),
        ),
        (
            "p6-16",
            b"P6\n1 1\n65535\n\x12\x34\x56\x78\x9a\xbc".to_vec(),
        ),
        (
            "p6-comment-and-cr",
            b"P6\r# comment\r2 1\r255\r\x01\x02\x03\x04\x05\x06".to_vec(),
        ),
        (
            "p6-tab",
            b"P6\n2\t1\n255\n\x01\x02\x03\x04\x05\x06".to_vec(),
        ),
        ("p6-no-trailing-ws-eof", b"P6\n1 1\n255".to_vec()),
        (
            "p6-leading-zeros",
            b"P6\n0002 001\n000255\n\x01\x02\x03\x04\x05\x06".to_vec(),
        ),
        ("p6-huge-num", b"P6\n99999999999999 1\n255\n".to_vec()),
        ("p6-minus", b"P6\n-1 1\n255\n".to_vec()),
        (
            "p6-plus",
            b"P6\n+2 1\n255\n\x01\x02\x03\x04\x05\x06".to_vec(),
        ),
        ("p6-width-zero", b"P6\n0 5\n255\n".to_vec()),
        ("p6-height-zero", b"P6\n5 0\n255\n".to_vec()),
        ("p6-maxval-zero", b"P6\n1 1\n0\n\x01\x02\x03".to_vec()),
        ("p6-maxval-70000", b"P6\n1 1\n70000\n\x01\x02\x03".to_vec()),
        ("p6-width-too-big", b"P6\n100000 1\n255\n".to_vec()),
        (
            "p7",
            b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 3\nMAXVAL 255\nTUPLTYPE RGB\nENDHDR\n\x01\x02\x03"
                .to_vec(),
        ),
        ("p8", b"P8\n1 1\n255\n\x01\x02\x03\x04".to_vec()),
        ("p0", b"P0\n1 1\n255\n".to_vec()),
        ("magic-three-chars", b"P66\n1 1\n255\n".to_vec()),
        ("not-pnm", b"hello".to_vec()),
        ("empty", vec![]),
        ("just-p", b"P".to_vec()),
        ("p6-only", b"P6".to_vec()),
        ("p6-only-nl", b"P6\n".to_vec()),
        ("ws-leading", b"\nP6\n1 1\n255\n\x01\x02\x03".to_vec()),
        ("p3-junk", b"P3\n2 1\n255\n1 x 3 4 5 6\n".to_vec()),
        ("p3-short", b"P3\n2 2\n255\n1 2 3\n".to_vec()),
    ];
    for (label, data) in &cases {
        for iargs in [vec![], vec!["-i"]] {
            let mut a = iargs.clone();
            a.extend(["in.pnm", "out.png"]);
            let (c, r) = both("hand", &[("in.pnm", data)], &a, None);
            check(&format!("{label} {iargs:?} file"), &c, &r, &mut fails);
            let (c, r) = both("hand-stdin", &[], &iargs, Some(data));
            check(&format!("{label} {iargs:?} stdin"), &c, &r, &mut fails);
        }
    }
    report(&fails);
}

#[test]
fn alpha_cases() {
    let mut fails = vec![];
    let rgb = b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06".to_vec();
    let gray = b"P5\n2 1\n255\n\x10\x20".to_vec();
    let cases: Vec<(&str, Vec<u8>, Vec<u8>)> = vec![
        (
            "rgb+pgm-raw",
            rgb.clone(),
            b"P5\n2 1\n255\n\xaa\xbb".to_vec(),
        ),
        (
            "rgb+pgm-ascii",
            rgb.clone(),
            b"P2\n2 1\n255\n170 187\n".to_vec(),
        ),
        ("gray+pgm", gray.clone(), b"P5\n2 1\n255\n\x01\x02".to_vec()),
        (
            "alpha-wrong-dims",
            rgb.clone(),
            b"P5\n1 1\n255\n\xaa".to_vec(),
        ),
        (
            "alpha-wrong-depth",
            rgb.clone(),
            b"P5\n2 1\n15\n\xaa\xbb".to_vec(),
        ),
        (
            "alpha-ppm",
            rgb.clone(),
            b"P6\n2 1\n255\n\xaa\xbb\xaa\xbb\xaa\xbb".to_vec(),
        ),
        ("alpha-bad-magic", rgb.clone(), b"hello".to_vec()),
        ("alpha-empty", rgb.clone(), vec![]),
        (
            "alpha-maxval0",
            rgb.clone(),
            b"P5\n2 1\n0\n\xaa\xbb".to_vec(),
        ),
        (
            "rgb16+pgm16",
            b"P6\n1 1\n65535\n\x01\x02\x03\x04\x05\x06".to_vec(),
            b"P5\n1 1\n65535\n\xaa\xbb".to_vec(),
        ),
        (
            "rgb16+pgm16-ascii",
            b"P3\n1 1\n65535\n258 772 1286\n".to_vec(),
            b"P2\n1 1\n65535\n43707\n".to_vec(),
        ),
        (
            "p4+pgm",
            b"P4\n8 1\n\xaa".to_vec(),
            b"P5\n8 1\n1\n\x01\x00\x01\x00\x01\x00\x01\x00".to_vec(),
        ),
    ];
    for (label, pnm, alpha) in &cases {
        for i in [false, true] {
            let mut a = vec!["-a", "alpha.pgm"];
            if i {
                a.push("-i");
            }
            a.extend(["in.pnm", "out.png"]);
            let (c, r) = both("alpha", &[("in.pnm", pnm), ("alpha.pgm", alpha)], &a, None);
            check(&format!("{label} i={i}"), &c, &r, &mut fails);
        }
    }
    report(&fails);
}

#[test]
fn options_and_errors() {
    let mut fails = vec![];
    let pnm = b"P6\n1 1\n255\n\x01\x02\x03".to_vec();
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("help-h", vec!["-h"]),
        ("help-q", vec!["-?"]),
        ("unknown", vec!["-z"]),
        ("dash-only", vec!["-"]),
        ("missing", vec!["nonexistent.pnm"]),
        ("empty-name", vec![""]),
        ("too-many", vec!["in.pnm", "a.png", "b.png"]),
        ("uncreatable", vec!["in.pnm", "no/such/dir/out.png"]),
        (
            "alpha-missing",
            vec!["-a", "nonexistent.pgm", "in.pnm", "out.png"],
        ),
        ("interlace-long", vec!["-interlace", "in.pnm", "out.png"]),
        ("opts-after", vec!["in.pnm", "out.png", "-i"]),
    ];
    for (label, args) in cases {
        let (c, r) = both("opts", &[("in.pnm", &pnm)], &args, None);
        check(label, &c, &r, &mut fails);
    }
    report(&fails);
}

/// `contrib/pngminus/test_pnm2png.sh`: every pnm produced by `test_png2pnm.sh` converted back.
#[test]
fn test_pnm2png_sh() {
    let o = oracle_libpng();
    let mut fails = vec![];
    let kinds = [
        "0g01", "0g02", "0g04", "0g08", "0g16", "2c08", "2c16", "3p01", "3p02", "3p04", "3p08",
    ];
    for k in kinds {
        let png = o.join(format!("contrib/pngsuite/basn{k}.png"));
        let ext = if k.starts_with('0') { "pgm" } else { "ppm" };
        for raw in [false, true] {
            let (pnm, _) = make_pnm(&png, raw, false).unwrap();
            let (c, r) = both(
                "sh",
                &[("in.pnm", &pnm)],
                &["in.pnm", &format!("x.{ext}.png")],
                None,
            );
            check(&format!("{k} raw={raw}"), &c, &r, &mut fails);
            assert_eq!(c.code, Some(0));
        }
    }
    for k in ["4a08", "4a16", "6a08", "6a16"] {
        let png = o.join(format!("contrib/pngsuite/basn{k}.png"));
        for raw in [false, true] {
            let (pnm, al) = make_pnm(&png, raw, k.starts_with('6')).unwrap();
            let al = al.unwrap_or_else(|| {
                // the script pairs the gray+alpha pnm with the alpha pgm of the 6a image of the same depth
                let six = o.join(format!("contrib/pngsuite/basn6{}.png", &k[1..]));
                make_pnm(&six, raw, true).unwrap().1.unwrap()
            });
            let (c, r) = both(
                "sh",
                &[("in.pnm", &pnm), ("alpha.pgm", &al)],
                &["-alpha", "alpha.pgm", "in.pnm", "x.png"],
                None,
            );
            check(&format!("{k} raw={raw}"), &c, &r, &mut fails);
        }
    }
    report(&fails);
}

/// `/dev/full` as the output: the failing `fwrite` surfaces as "Write Error" only for output beyond one stdio buffer.
#[test]
fn write_failure() {
    let mut fails = vec![];
    for (label, w, h) in [("small", 3, 3), ("large", 300, 300)] {
        let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
        let mut rng = Rng(12345);
        for _ in 0..(w * h * 3) {
            data.push(rng.below(256) as u8);
        }
        let (c, r) = both("full", &[("in.pnm", &data)], &["in.pnm", "/dev/full"], None);
        check(label, &c, &r, &mut fails);
    }
    report(&fails);
}
