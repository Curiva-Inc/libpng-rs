//! Differential test of the Rust `timepng` against the original `timepng.c`.  Timing output varies, so its structure
//! (`<seconds>.<9 digits>\n`) is compared; everything else (assembly files, `--assemble` output, error messages and
//! exit statuses) must be identical byte for byte.
mod progsc_util;
use progsc_util::*;
use std::path::Path;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Replace a well-formed timing line by `TIME`.  `libpng error: <strerror(errno)>` lines caused by a short read are
/// also normalised: the C code reports `strerror(errno)` although no failing call set errno, so the text is whatever
/// stale value glibc happens to leave behind (ENOENT or EINVAL after an earlier failed `fopen`, depending on the
/// number of earlier failures); it cannot be reproduced portably.  Only used for the cases that have an earlier
/// failed open (`stale`); every other case compares stderr exactly.
fn normalize(out: &Out, stale: bool) -> Out {
    let mut o = out.clone();
    if stale {
        let text = String::from_utf8_lossy(&o.stderr).into_owned();
        let fixed: Vec<String> = text
            .split('\n')
            .map(|l| {
                if l.starts_with("libpng error: ")
                    && ["No such file or directory", "Invalid argument", "Success"]
                        .iter()
                        .any(|e| l.ends_with(e))
                {
                    "libpng error: <stale errno>".to_string()
                } else {
                    l.to_string()
                }
            })
            .collect();
        o.stderr = fixed.join("\n").into_bytes();
    }
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let t = text.trim_end_matches('\n');
    let well_formed = text.ends_with('\n')
        && !t.contains('\n')
        && t.split_once('.').is_some_and(|(a, b)| {
            !a.is_empty()
                && a.bytes().all(|c| c.is_ascii_digit())
                && b.len() == 9
                && b.bytes().all(|c| c.is_ascii_digit())
        });
    if well_formed {
        o.stdout = b"TIME\n".to_vec();
    }
    o
}

fn check(c: &Path, rs: &Path, tag: &str, stdin: &[u8], mk: &dyn Fn(&Path) -> Vec<String>) {
    check_stale(c, rs, tag, stdin, false, mk)
}

fn check_stale(
    c: &Path,
    rs: &Path,
    tag: &str,
    stdin: &[u8],
    stale: bool,
    mk: &dyn Fn(&Path) -> Vec<String>,
) {
    let ((ca, cf), (ra, rf)) = run_pair(c, rs, tag, stdin, mk);
    let (cn, rn) = (normalize(&ca, stale), normalize(&ra, stale));
    assert_eq!(
        cn,
        rn,
        "{tag}: C vs Rust differ\n C stdout {:?}\n RS stdout {:?}",
        String::from_utf8_lossy(&ca.stdout),
        String::from_utf8_lossy(&ra.stdout)
    );
    assert_eq!(cf, rf, "{tag}: output files differ");
}

#[test]
fn timepng_assemble_and_time() {
    let c = build_c("timepng");
    let rs = rust_bin!("timepng");
    let t = oracle_src().join("contrib/testpngs");
    let suite = oracle_src().join("contrib/pngsuite");
    let ds = |v: &[std::path::PathBuf]| -> Vec<String> {
        v.iter().map(|p| p.display().to_string()).collect()
    };

    let testpngs = png_files(std::slice::from_ref(&t));
    let suite_files = png_files(&[suite.clone(), t.join("badpal")]);
    let mut mixed = ds(&suite_files);
    mixed.insert(3, "/nonexistent/file.png".into());
    mixed.push(oracle_src().join("pngtest.png").display().to_string());

    // --assemble: the assembly file and the summary line are deterministic
    for (tag, files) in [
        ("asm-testpngs", ds(&testpngs)),
        ("asm-suite", ds(&suite_files)),
        ("asm-mixed", mixed.clone()),
        ("asm-none-valid", s(&["/nonexistent/a.png", "/dev/null"])),
    ] {
        check_stale(
            &c,
            &rs,
            tag,
            b"",
            tag != "asm-testpngs" && tag != "asm-suite",
            &|_| {
                let mut a = s(&["--assemble", "out.asm"]);
                a.extend(files.iter().cloned());
                a
            },
        );
    }
    // assembly with transform options ignored
    check(&c, &rs, "asm-opts", b"", &|_| {
        let mut a = s(&["--assemble", "out.asm", "--EXPAND", "--by-image"]);
        a.extend(ds(&testpngs[..10]));
        a
    });
    // assembly from a stdin list
    let list: String = testpngs
        .iter()
        .take(12)
        .map(|p| format!("{}\n", p.display()))
        .collect();
    check(&c, &rs, "asm-stdin", list.as_bytes(), &|_| {
        s(&["--assemble", "out.asm"])
    });

    // the assembly file the dissemble runs read (built by the C program)
    let data = target_dir().join("progs-c-data");
    std::fs::create_dir_all(&data).unwrap();
    let asm = data.join("timepng.asm");
    let o = run(
        &c,
        &{
            let mut a = s(&["--assemble", &asm.display().to_string()]);
            a.extend(ds(&suite_files[..20]));
            a
        },
        b"",
        &data,
    );
    assert_eq!(o.code, Some(0), "{:?}", String::from_utf8_lossy(&o.stderr));
    let count: i32 = String::from_utf8_lossy(&o.stdout)
        .split_whitespace()
        .last()
        .unwrap()
        .parse()
        .unwrap();
    let asm_s = asm.display().to_string();

    // --dissemble in every mode (by row, by image, each transform)
    let transforms = [
        "STRIP_16",
        "STRIP_ALPHA",
        "PACKING",
        "PACKSWAP",
        "EXPAND",
        "INVERT_MONO",
        "SHIFT",
        "BGR",
        "SWAP_ALPHA",
        "SWAP_ENDIAN",
        "INVERT_ALPHA",
        "STRIP_FILLER",
        "STRIP_FILLER_BEFORE",
        "STRIP_FILLER_AFTER",
        "GRAY_TO_RGB",
        "EXPAND_16",
        "SCALE_16",
    ];
    check(&c, &rs, "dis-row", b"", &|_| {
        s(&["--dissemble", &asm_s, &count.to_string()])
    });
    check(&c, &rs, "dis-byimage", b"", &|_| {
        s(&["--dissemble", &asm_s, &count.to_string(), "--by-image"])
    });
    for tr in transforms {
        check(&c, &rs, &format!("dis-{tr}"), b"", &|_| {
            s(&[
                "--dissemble",
                &asm_s,
                &count.to_string(),
                &format!("--{tr}"),
            ])
        });
    }
    check(&c, &rs, "dis-multi", b"", &|_| {
        s(&[
            "--dissemble",
            &asm_s,
            "5",
            "--EXPAND",
            "--STRIP_16",
            "--BGR",
        ])
    });
    check(&c, &rs, "dis-too-many", b"", &|_| {
        s(&["--dissemble", &asm_s, &(count + 5).to_string()])
    });
    check(&c, &rs, "dis-bad-transform", b"", &|_| {
        s(&["--dissemble", &asm_s, "3", "--BOGUS"])
    });
    check(&c, &rs, "dis-extra-file", b"", &|_| {
        s(&["--dissemble", &asm_s, "3", "extra.png"])
    });
    check(&c, &rs, "dis-bad-count", b"", &|_| {
        s(&["--dissemble", &asm_s, "0"])
    });
    check(&c, &rs, "dis-neg-count", b"", &|_| {
        s(&["--dissemble", &asm_s, "-3"])
    });
    check(&c, &rs, "dis-missing", b"", &|_| {
        s(&["--dissemble", "/nonexistent/asm", "3"])
    });

    // default mode: temporary file, timing of the files given
    check(&c, &rs, "tmp-files", b"", &|_| ds(&testpngs[..8]));
    check(&c, &rs, "tmp-byimage", b"", &|_| {
        let mut a = s(&["--by-image", "--EXPAND"]);
        a.extend(ds(&testpngs[..8]));
        a
    });
    check_stale(&c, &rs, "tmp-mixed", b"", true, &|_| mixed.clone());
    check(&c, &rs, "tmp-stdin", list.as_bytes(), &|_| Vec::new());
    check_stale(
        &c,
        &rs,
        "tmp-stdin-bad",
        format!("{}\n/nonexistent/x.png\n", testpngs[0].display()).as_bytes(),
        true,
        &|_| Vec::new(),
    );
    check(&c, &rs, "tmp-stdin-empty", b"", &|_| Vec::new());
    check(&c, &rs, "tmp-no-valid", b"", &|_| {
        s(&["/nonexistent/a.png"])
    });
    check(&c, &rs, "tmp-bad-transform", b"", &|_| {
        s(&["--BOGUS", "x.png"])
    });
    check(
        &c,
        &rs,
        "tmp-long-line",
        &[vec![b'a'; 4096], b"\n".to_vec()].concat(),
        &|_| Vec::new(),
    );
    check(&c, &rs, "assemble-unwritable", b"", &|_| {
        s(&["--assemble", "/nonexistent/dir/out.asm", "x.png"])
    });
}
