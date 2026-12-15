//! Differential test: Rust `pngcp` against the original C `contrib/tools/pngcp.c` (stdout, stderr, exit status and
//! the bytes of every output file must be identical).
mod toolsb_common;
use std::fs;
use std::path::{Path, PathBuf};
use toolsb_common::*;

fn p(path: &Path) -> String {
    path.display().to_string()
}

fn suite_pick() -> Vec<PathBuf> {
    // a spread of colour types / depths / interlace / ancillary chunks
    let s = libpng_src().join("contrib/pngsuite");
    let t = libpng_src().join("contrib/testpngs");
    [
        s.join("basn0g01.png"),
        s.join("basn0g16.png"),
        s.join("basn2c08.png"),
        s.join("basn3p04.png"),
        s.join("basn4a16.png"),
        s.join("basn6a08.png"),
        s.join("ibasn2c16.png"),
        s.join("ftbbn3p08.png"),
        s.join("iftp1n3p08.png"),
        t.join("gray-16-sRGB-tRNS.png"),
        libpng_src().join("pngtest.png"),
    ]
    .into_iter()
    .filter(|f| f.exists())
    .collect()
}

fn run_args(args: &[&str]) -> Case<'static> {
    case("pngcp", args)
}

#[test]
fn pngcp_all_suite_files_default() {
    let mut cases = Vec::new();
    for f in pngsuite().into_iter().chain(testpngs()) {
        cases.push(run_args(&[&p(&f), "out.png"]));
    }
    check_all(cases);
}

#[test]
fn pngcp_all_suite_files_report_options() {
    let mut cases = Vec::new();
    for f in pngsuite() {
        cases.push(run_args(&["--sizes", &p(&f), "out.png"]));
        cases.push(run_args(&["--log", "--verbose", &p(&f), "out.png"]));
    }
    check_all(cases);
}

const FLAGS: &[&str] = &[
    "verbose",
    "warnings",
    "errors",
    "quiet",
    "strict",
    "log",
    "continue",
    "sizes",
    "search",
    "nowrite",
    "ignore-palette-index",
    "fix-palette-index",
];

/// (option name, values) for the `--name=value` options of pngcp.c
fn valued() -> Vec<(String, Vec<String>)> {
    let strategy: Vec<&str> = vec![
        "huffman", "RLE", "fixed", "filtered", "default", "all", "bogus", "",
    ];
    let wbits_idat: Vec<&str> = vec![
        "default", "small", "8", "9", "10", "11", "12", "13", "14", "15", "all", "7", "16", "0x9",
        "bogus",
    ];
    let wbits_text: Vec<&str> = vec![
        "default", "minimum", "8", "9", "12", "15", "all", "7", "16", "small", "bogus",
    ];
    let level: Vec<&str> = vec![
        "default", "none", "speed", "best", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
        "all", "10", "-1", "bogus", "low", "high",
    ];
    let mem: Vec<&str> = vec![
        "max", "1", "default", "2", "3", "4", "5", "6", "7", "8", "9", "all", "0", "10", "bogus",
    ];
    let mut v: Vec<(String, Vec<String>)> = Vec::new();
    let s = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    for prefix in ["", "text-", "ICC-profile-"] {
        v.push((
            format!("{prefix}compression"),
            s(&[
                "low-memory",
                "high-speed",
                "high-read-speed",
                "low",
                "medium",
                "old",
                "high",
                "all",
                "bogus",
            ]),
        ));
        v.push((format!("{prefix}strategy"), s(&strategy)));
        v.push((format!("{prefix}level"), s(&level)));
        v.push((format!("{prefix}memLevel"), s(&mem)));
        v.push((
            format!("{prefix}windowBits"),
            s(if prefix.is_empty() {
                &wbits_idat
            } else {
                &wbits_text
            }),
        ));
    }
    v.push((
        "IDAT-size".into(),
        s(&[
            "default",
            "minimal",
            "1",
            "2",
            "7",
            "100",
            "1000",
            "65536",
            "2147483647",
            "0",
            "-1",
            "2147483648",
            "bogus",
        ]),
    ));
    v.push((
        "log-depth".into(),
        s(&[
            "on", "off", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "bogus",
        ]),
    ));
    v.push((
        "filter".into(),
        s(&[
            "all",
            "off",
            "none",
            "sub",
            "up",
            "avg",
            "paeth",
            "sub,up",
            "none,paeth",
            "up,avg,paeth",
            "off,sub",
            "",
            "bogus",
            "sub,bogus",
            "sub,",
            ",sub",
            "all,none",
        ]),
    ));
    v
}

#[test]
fn pngcp_flags_alone() {
    let files = suite_pick();
    let mut cases = Vec::new();
    for f in &files {
        let fp = p(f);
        for fl in FLAGS {
            cases.push(run_args(&[&format!("--{fl}"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--no-{fl}"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--{fl}=on"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--{fl}=off"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--no-{fl}=on"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--{fl}=maybe"), &fp, "out.png"]));
            cases.push(run_args(&[
                "--log",
                "--sizes",
                &format!("--{fl}"),
                &fp,
                "out.png",
            ]));
        }
    }
    check_all(cases);
}

#[test]
fn pngcp_valued_options_single() {
    let files = suite_pick();
    let opts = valued();
    let mut cases = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let fp = p(f);
        for (name, vals) in &opts {
            for v in vals {
                // rotate which files get which (all values on a rotating subset keeps the run time sane)
                if (i + v.len() + name.len()) % 5 != 0 && i > 1 {
                    continue;
                }
                cases.push(run_args(&[
                    "--sizes",
                    &format!("--{name}={v}"),
                    &fp,
                    "out.png",
                ]));
                cases.push(run_args(&[
                    "--no-search",
                    "--log",
                    &format!("--{name}={v}"),
                    &fp,
                    "out.png",
                ]));
            }
            cases.push(run_args(&[&format!("--{name}"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--no-{name}"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--no-{name}=1"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--{name}="), &fp, "out.png"]));
        }
    }
    check_all(cases);
}

fn crc_png_chunk_offsets(d: &[u8]) -> Vec<(usize, usize)> {
    // (offset of length field, total chunk size) for each chunk
    let mut v = Vec::new();
    let mut o = 8;
    while o + 12 <= d.len() {
        let len = u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize;
        v.push((o, len + 12));
        o += len + 12;
    }
    v
}

/// Deterministic corruptions of a PNG file's bytes.
fn mutations(orig: &[u8], rng: &mut Rng, n: usize) -> Vec<Vec<u8>> {
    let chunks = crc_png_chunk_offsets(orig);
    let mut out = Vec::new();
    for k in 0..n {
        let mut d = orig.to_vec();
        match k % 8 {
            0 => {
                let cut = rng.below(d.len());
                d.truncate(cut);
            }
            1 => {
                for _ in 0..1 + rng.below(3) {
                    let i = rng.below(d.len());
                    d[i] ^= 1 << rng.below(8);
                }
            }
            2 => {
                // damage a chunk CRC
                let (o, sz) = chunks[rng.below(chunks.len())];
                d[o + sz - 1 - rng.below(4)] ^= 0x55;
            }
            3 => {
                // delete a chunk
                let (o, sz) = chunks[rng.below(chunks.len())];
                d.drain(o..o + sz);
            }
            4 => {
                // duplicate a chunk
                let (o, sz) = chunks[rng.below(chunks.len())];
                let c: Vec<u8> = d[o..o + sz].to_vec();
                for (j, b) in c.into_iter().enumerate() {
                    d.insert(o + sz + j, b);
                }
            }
            5 => {
                // corrupt a chunk length
                let (o, _) = chunks[rng.below(chunks.len())];
                d[o + rng.below(4)] ^= 1 << rng.below(8);
            }
            6 => {
                // random byte inside IDAT-ish (the middle of the file)
                let i = d.len() / 3 + rng.below(d.len() / 3 + 1);
                d[i] = rng.next() as u8;
            }
            _ => {
                // garbage appended / header chunk tweak
                if rng.below(2) == 0 {
                    d.extend_from_slice(b"trailing garbage");
                } else if d.len() > 30 {
                    let i = 16 + rng.below(13);
                    d[i] = rng.next() as u8;
                }
            }
        }
        out.push(d);
    }
    out
}

/// Remove the mutated inputs written by [`write_input`] by this test process.
fn cleanup_inputs(tag: &str) {
    let probe = scratch("pngcp-probe");
    let base = probe.parent().unwrap().to_path_buf();
    let _ = fs::remove_dir_all(&probe);
    let prefix = format!("{tag}-{}-", std::process::id());
    if let Ok(rd) = fs::read_dir(&base) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
}

fn write_input(tag: &str, name: &str, data: &[u8]) -> PathBuf {
    let dir = scratch(tag);
    let f = dir.join(name);
    fs::write(&f, data).unwrap();
    f
}

#[test]
fn pngcp_corrupt_files() {
    let mut rng = Rng(0xdead_beef_1234_5678);
    let mode_sets: &[&[&str]] = &[
        &[],
        &["--strict"],
        &["--continue"],
        &["--quiet"],
        &["--verbose"],
        &["--warnings", "--sizes"],
        &["--errors", "--log"],
        &["--strict", "--continue", "--log"],
        &["--fix-palette-index"],
        &["--ignore-palette-index", "--verbose"],
        &["--nowrite", "--sizes"],
    ];
    let mut cases = Vec::new();
    let mut n = 0;
    for f in suite_pick() {
        let orig = fs::read(&f).unwrap();
        for m in mutations(&orig, &mut rng, 24) {
            let inp = write_input("pngcp-ina", "in.png", &m);
            let modes = mode_sets[n % mode_sets.len()];
            n += 1;
            let mut a: Vec<String> = modes.iter().map(|s| s.to_string()).collect();
            a.push(p(&inp));
            a.push("out.png".into());
            cases.push(Case {
                tool: "pngcp",
                args: a,
                stdin: None,
                setup: None,
            });
            // second option set on the same input, with compression options exercised
            let mut a: Vec<String> = vec![
                "--sizes".into(),
                "--level=9".into(),
                "--filter=sub".into(),
                "--text-level=1".into(),
            ];
            a.push(p(&inp));
            a.push("out2.png".into());
            cases.push(Case {
                tool: "pngcp",
                args: a,
                stdin: None,
                setup: None,
            });
        }
    }
    check_all(cases);
    cleanup_inputs("pngcp-ina");
}

#[test]
fn pngcp_corrupt_pngsuite_all_modes() {
    // every PngSuite file, truncated at several points and CRC-damaged, under every message level
    let mut cases = Vec::new();
    let mut rng = Rng(77);
    for f in pngsuite().into_iter().step_by(3) {
        let orig = fs::read(&f).unwrap();
        for cut in [
            orig.len() / 4,
            orig.len() / 2,
            orig.len() - 12,
            orig.len() - 1,
        ] {
            let inp = write_input("pngcp-inb", "t.png", &orig[..cut]);
            for lvl in ["--verbose", "--warnings", "--errors", "--quiet"] {
                cases.push(run_args(&[lvl, &p(&inp), "out.png"]));
            }
        }
        let ch = crc_png_chunk_offsets(&orig);
        let (o, sz) = ch[rng.below(ch.len())];
        let mut d = orig.clone();
        d[o + sz - 2] ^= 0xff;
        let inp = write_input("pngcp-inb", "c.png", &d);
        for lvl in ["--verbose", "--strict", "--quiet", "--continue"] {
            cases.push(run_args(&[lvl, "--log", &p(&inp), "out.png"]));
        }
    }
    check_all(cases);
    cleanup_inputs("pngcp-inb");
}

#[test]
fn pngcp_bad_palette_files() {
    let dir = libpng_src().join("contrib/testpngs/badpal");
    let mut cases = Vec::new();
    if dir.is_dir() {
        for f in pngs_in(&dir) {
            for opt in [
                "--nowrite",
                "--fix-palette-index",
                "--ignore-palette-index",
                "--strict",
                "--quiet",
                "--verbose",
            ] {
                cases.push(run_args(&["--log", "--sizes", opt, &p(&f), "out.png"]));
            }
        }
    }
    assert!(!cases.is_empty());
    check_all(cases);
}

#[test]
fn pngcp_io_and_argument_errors() {
    let f = p(&libpng_src().join("contrib/pngsuite/basn2c08.png"));
    let g = p(&libpng_src().join("contrib/pngsuite/basn0g16.png"));
    let data = fs::read(libpng_src().join("contrib/pngsuite/basn6a08.png")).unwrap();
    let mkdir = |d: &Path| {
        fs::create_dir_all(d.join("outdir")).unwrap();
        fs::create_dir_all(d.join("ro")).unwrap();
        fs::write(d.join("existing.png"), b"old content").unwrap();
        fs::write(d.join("ro/x.png"), b"x").unwrap();
    };
    let mut cases: Vec<Case> = Vec::new();
    let mut add = |args: &[&str], stdin: Option<&[u8]>, setup: bool| {
        cases.push(Case {
            tool: "pngcp",
            args: args.iter().map(|s| s.to_string()).collect(),
            stdin: stdin.map(|s| s.to_vec()),
            setup: if setup { Some(&mkdir) } else { None },
        });
    };
    add(&[], Some(&data), true);
    add(&[], None, true);
    add(&[], Some(b"not a png"), true);
    add(&[], Some(b""), true);
    add(&["--sizes", "--log"], Some(&data), true);
    add(&["--verbose", "--level=1"], Some(&data), true);
    add(&["--nowrite"], Some(&data), true);
    add(&[&f], None, true);
    add(&["--sizes", &f], None, true);
    add(&[&f, "out.png"], None, true);
    add(&[&f, "existing.png"], None, true);
    add(&[&f, "outdir"], None, true);
    add(&[&f, "outdir/"], None, true);
    add(&[&f, &g, "outdir"], None, true);
    add(&[&f, &g, "outdir/"], None, true);
    add(&["--log", &f, &g, "outdir"], None, true);
    add(&[&f, &g, "out.png"], None, true);
    add(&[&f, &g, &f, "outdir"], None, true);
    add(&[&f, &g, &f, "existing.png"], None, true);
    add(&["--nowrite", &f, &g], None, true);
    add(&["--nowrite", &f, &g, "/nonexistent"], None, true);
    add(
        &["--nowrite", "--sizes", &f, "nonexistent.png", &g],
        None,
        true,
    );
    add(&["nonexistent.png", "out.png"], None, true);
    add(&["--continue", "nonexistent.png", "out.png"], None, true);
    add(&[&f, "nonexistent_dir/out.png"], None, true);
    add(&[&f, "ro/x.png/y.png"], None, true);
    add(&[&f, "outdir/outdir/x.png"], None, true);
    add(&["outdir", "out.png"], None, true);
    add(&["outdir", "outdir"], None, true);
    add(&[&f, "."], None, true);
    add(&[&f, ".."], None, true);
    add(&[&f, "-"], None, true);
    add(&["-", "out.png"], None, true);
    add(&["-", "-"], Some(&data), true);
    add(&["--", &f, "out.png"], None, true);
    add(&["-x", &f, "out.png"], None, true);
    add(&["--bogus", &f, "out.png"], None, true);
    add(&["--", &f], None, true);
    add(&["--=", &f, "out.png"], None, true);
    add(&["--=3", &f, "out.png"], None, true);
    add(&["--no-", &f, "out.png"], None, true);
    add(&["--no-no-log", &f, "out.png"], None, true);
    add(&["--level", "9", &f, "out.png"], None, true);
    add(
        &["--log=on", "--log=off", "--sizes", &f, "out.png"],
        None,
        true,
    );
    add(&["--verbose", "--quiet", &f, "out.png"], None, true);
    add(
        &["--quiet", "--warnings", "--errors", &f, "out.png"],
        None,
        true,
    );
    add(&["--filter=sub", "--filter=up", &f, "out.png"], None, true);
    add(&["--no-filter=sub", &f, "out.png"], None, true);
    add(&["--no-filter", &f, "out.png"], None, true);
    add(&["--no-filter=", &f, "out.png"], None, true);
    add(&["--no-filter=up,paeth", &f, "out.png"], None, true);
    add(&["--no-level=9", &f, "out.png"], None, true);
    add(&["--no-level", &f, "out.png"], None, true);
    add(&["--no-verbose=on", &f, "out.png"], None, true);
    add(&["--no-verbose=off", &f, "out.png"], None, true);
    add(&["--verbose=off", &f, "out.png"], None, true);
    add(&["--quiet=off", &f, "out.png"], None, true);
    check_all(cases);
}

#[test]
fn pngcp_search_mode() {
    let files = suite_pick();
    let mut cases = Vec::new();
    let sets: &[&[&str]] = &[
        &["--search"],
        &["--search", "--sizes"],
        &["--search", "--log", "--verbose"],
        &["--search", "--strategy=all"],
        &["--search", "--level=all", "--sizes"],
        &[
            "--search",
            "--windowBits=all",
            "--memLevel=all",
            "--strategy=default",
        ],
        &[
            "--search",
            "--strategy=all",
            "--level=1",
            "--windowBits=default",
            "--memLevel=default",
        ],
        &["--search", "--filter=all"],
        &[
            "--search",
            "--filter=sub,up",
            "--level=all",
            "--strategy=huffman,RLE",
        ],
        &["--search", "--log-depth=2", "--level=all", "--strategy=all"],
        &["--search", "--log-depth=0", "--strategy=all"],
        &[
            "--search",
            "--log-depth=8",
            "--strategy=all",
            "--memLevel=all",
        ],
        &["--search", "--nowrite", "--level=all"],
        &[
            "--search",
            "--level=best",
            "--strategy=all",
            "--IDAT-size=1000",
        ],
        &["--search", "--compression=all"],
        &["--search", "--text-level=all"],
        &["--search", "--quiet", "--level=all"],
    ];
    for (i, f) in files.iter().enumerate() {
        for (j, set) in sets.iter().enumerate() {
            if (i + j) % 3 != 0 && i > 0 {
                continue;
            }
            let mut a: Vec<String> = set.iter().map(|s| s.to_string()).collect();
            a.push(p(f));
            a.push("out.png".into());
            cases.push(Case {
                tool: "pngcp",
                args: a,
                stdin: None,
                setup: None,
            });
        }
    }
    // several input files + directory output, search results per file
    let f1 = p(&files[0]);
    let f2 = p(&files[2]);
    let mk = |d: &Path| fs::create_dir_all(d.join("o")).unwrap();
    cases.push(Case {
        tool: "pngcp",
        args: ["--search", "--strategy=all", "--level=all", &f1, &f2, "o"]
            .map(String::from)
            .to_vec(),
        stdin: None,
        setup: Some(&mk),
    });
    check_all(cases);
}

#[test]
fn pngcp_random_option_combinations() {
    let files = suite_pick();
    let opts = valued();
    let mut rng = Rng(0xfeed_f00d_cafe_0001);
    let mut cases = Vec::new();
    for n in 0..400 {
        let f = &files[rng.below(files.len())];
        let mut a: Vec<String> = Vec::new();
        for _ in 0..1 + rng.below(6) {
            if rng.below(4) == 0 {
                let fl = FLAGS[rng.below(FLAGS.len())];
                // searching is exercised separately; keep it rare here
                if fl == "search" && rng.below(3) != 0 {
                    continue;
                }
                a.push(format!(
                    "--{}{}",
                    if rng.below(4) == 0 { "no-" } else { "" },
                    fl
                ));
            } else {
                let (name, vals) = &opts[rng.below(opts.len())];
                let v = &vals[rng.below(vals.len())];
                if v == "all" && n % 2 == 0 {
                    continue;
                }
                a.push(format!("--{name}={v}"));
            }
        }
        a.push(p(f));
        a.push("out.png".into());
        cases.push(Case {
            tool: "pngcp",
            args: a,
            stdin: None,
            setup: None,
        });
    }
    check_all(cases);
}
