//! Differential tests: the original C programs of `contrib/examples` (and `example.c`), compiled with gcc against the
//! C oracle libpng, versus their Rust ports, on the same inputs.
mod support_examples;
use support_examples::*;

fn lp() -> std::path::PathBuf {
    oracle_libpng()
}

fn c_exe(name: &str) -> std::path::PathBuf {
    build_c(
        name,
        &[lp().join("contrib/examples").join(format!("{name}.c"))],
        &[],
    )
}

macro_rules! rs_exe {
    ($n:literal) => {
        std::path::PathBuf::from(env!(concat!("CARGO_BIN_EXE_", $n)))
    };
}

fn one(name: &str) -> Vec<u8> {
    corpus()
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no corpus file {name}"))
        .1
}

/// A few files covering every colour type / depth / interlace for the heavier cross-product tests.
fn sample() -> Vec<(String, Vec<u8>)> {
    let names = [
        "basn0g01.png",
        "basn0g16.png",
        "basn2c08.png",
        "basn2c16.png",
        "basn3p04.png",
        "basn3p08.png",
        "basn4a08.png",
        "basn4a16.png",
        "basn6a08.png",
        "basn6a16.png",
        "ibasn0g16.png",
        "ibasn3p08.png",
        "ibasn4a16.png",
        "ibasn6a08.png",
        "iftp1n3p08.png",
        "ftbbn3p08.png",
        "ftbwn0g16.png",
        "palette-4-1.8-tRNS.png",
        "gray-alpha-16-sRGB.png",
        "rgb-16-linear-tRNS.png",
        "ch1n3p04.png",
        "pngtest.png",
    ];
    names.iter().map(|n| (n.to_string(), one(n))).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// pngtopng
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn pngtopng_corpus() {
    let c = c_exe("pngtopng");
    let rs = rs_exe!("pngtopng");
    let d = Diff { c: &c, rs: &rs };
    let mut n = 0;
    for (name, data) in corpus() {
        d.check(&name, &["in.png", "out.png"], &[("in.png", &data)], &[]);
        n += 1;
    }
    assert!(n > 100, "corpus too small: {n}");
}

#[test]
fn pngtopng_damaged_and_arguments() {
    let c = c_exe("pngtopng");
    let rs = rs_exe!("pngtopng");
    let d = Diff { c: &c, rs: &rs };
    for (seed, (name, data)) in (1u32..).zip(sample()) {
        for (tag, dm) in damaged(&data, seed) {
            d.check(
                &format!("{name}/{tag}"),
                &["in.png", "out.png"],
                &[("in.png", &dm)],
                &[],
            );
        }
    }
    let good = one("basn6a16.png");
    // argument forms
    d.check("no args", &[], &[], &[]);
    d.check("one arg", &["in.png"], &[("in.png", &good)], &[]);
    d.check(
        "three args",
        &["in.png", "a.png", "b.png"],
        &[("in.png", &good)],
        &[],
    );
    d.check("missing input", &["nothere.png", "out.png"], &[], &[]);
    d.check("input is a directory", &["dir", "out.png"], &[], &["dir"]);
    d.check(
        "empty input",
        &["in.png", "out.png"],
        &[("in.png", b"")],
        &[],
    );
    d.check(
        "not a png",
        &["in.png", "out.png"],
        &[("in.png", b"hello world, not a png at all")],
        &[],
    );
    d.check(
        "output dir missing",
        &["in.png", "nodir/out.png"],
        &[("in.png", &good)],
        &[],
    );
    d.check(
        "output is a directory",
        &["in.png", "out.png"],
        &[("in.png", &good)],
        &["out.png"],
    );
    d.check(
        "output over input",
        &["in.png", "in.png"],
        &[("in.png", &good)],
        &[],
    );
    d.check(
        "output exists",
        &["in.png", "out.png"],
        &[("in.png", &good), ("out.png", b"old")],
        &[],
    );
    d.check("empty names", &["", ""], &[], &[]);
}

// ---------------------------------------------------------------------------------------------------------------
// pngpixel
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn pngpixel_corpus() {
    let c = c_exe("pngpixel");
    let rs = rs_exe!("pngpixel");
    let d = Diff { c: &c, rs: &rs };
    let mut n = 0;
    for (name, data) in corpus() {
        let (w, h) = dims(&data).unwrap_or((32, 32));
        let (w, h) = (w.min(100_000) as i64, h.min(100_000) as i64);
        let pts: Vec<(String, String)> = vec![
            (0, 0),
            (w - 1, 0),
            (0, h - 1),
            (w - 1, h - 1),
            (w / 2, h / 2),
            (w / 3, h / 5),
            (w, h),
            (-1, 0),
            (1, 1),
            (2, 3),
            (5, 7),
        ]
        .into_iter()
        .map(|(x, y)| (x.to_string(), y.to_string()))
        .collect();
        for (x, y) in pts {
            d.check(
                &format!("{name} {x},{y}"),
                &[&x, &y, "in.png"],
                &[("in.png", &data)],
                &[],
            );
            n += 1;
        }
    }
    assert!(n > 1000, "ran {n}");
}

#[test]
fn pngpixel_damaged_and_arguments() {
    let c = c_exe("pngpixel");
    let rs = rs_exe!("pngpixel");
    let d = Diff { c: &c, rs: &rs };
    for (seed, (name, data)) in (100u32..).zip(sample()) {
        let (w, h) = dims(&data).unwrap();
        let (x, y) = ((w / 2).to_string(), (h / 2).to_string());
        for (tag, dm) in damaged(&data, seed) {
            for (px, py) in [("0", "0"), (x.as_str(), y.as_str()), ("1000000", "1000000")] {
                d.check(
                    &format!("{name}/{tag}"),
                    &[px, py, "in.png"],
                    &[("in.png", &dm)],
                    &[],
                );
            }
        }
    }
    let good = one("ibasn6a16.png");
    d.check("no args", &[], &[], &[]);
    d.check("two args", &["0", "0"], &[], &[]);
    d.check(
        "four args",
        &["0", "0", "in.png", "x"],
        &[("in.png", &good)],
        &[],
    );
    d.check("missing file", &["0", "0", "nothere.png"], &[], &[]);
    d.check("directory", &["0", "0", "dir"], &[], &["dir"]);
    d.check("empty file", &["0", "0", "in.png"], &[("in.png", b"")], &[]);
    d.check(
        "not a png",
        &["0", "0", "in.png"],
        &[("in.png", b"definitely not a png")],
        &[],
    );
    for (x, y) in [
        ("abc", "def"),
        ("  3", " 4"),
        ("+3", "+4"),
        ("3x", "4y"),
        ("99999999999999999999", "0"),
        ("0", "-99999999999999999999"),
        ("4294967296", "0"),
        ("0", "4294967296"),
        ("0x10", "010"),
        ("", ""),
    ] {
        d.check(
            &format!("atol {x:?} {y:?}"),
            &[x, y, "in.png"],
            &[("in.png", &good)],
            &[],
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// iccfrompng
// ---------------------------------------------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// zlib stream with stored blocks only.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x78, 0x01];
    let mut chunks: Vec<&[u8]> = data.chunks(65535).collect();
    if chunks.is_empty() {
        chunks.push(&[]);
    }
    for (i, ch) in chunks.iter().enumerate() {
        v.push(if i + 1 == chunks.len() { 1 } else { 0 });
        v.extend_from_slice(&(ch.len() as u16).to_le_bytes());
        v.extend_from_slice(&(!(ch.len() as u16)).to_le_bytes());
        v.extend_from_slice(ch);
    }
    v.extend_from_slice(&adler32(data).to_be_bytes());
    v
}

fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = (body.len() as u32).to_be_bytes().to_vec();
    let mut cb = kind.to_vec();
    cb.extend_from_slice(body);
    v.extend_from_slice(&cb);
    v.extend_from_slice(&crc32(&cb).to_be_bytes());
    v
}

/// A structurally valid ICC profile (132 bytes + `pad` zero bytes) with the given colour space signature.
fn icc_profile(space: &[u8; 4], pad: usize) -> Vec<u8> {
    let len = 132 + pad;
    let mut p = vec![0u8; len];
    p[0..4].copy_from_slice(&(len as u32).to_be_bytes());
    p[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes());
    p[12..16].copy_from_slice(b"mntr");
    p[16..20].copy_from_slice(space);
    p[20..24].copy_from_slice(b"XYZ ");
    p[36..40].copy_from_slice(b"acsp");
    p[68..72].copy_from_slice(&0x0000_f6d6u32.to_be_bytes());
    p[72..76].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    p[76..80].copy_from_slice(&0x0000_d32du32.to_be_bytes());
    // tag count 0 at 128..132
    p
}

/// Insert an iCCP chunk (`name`, `profile`) right after IHDR, or (`after_idat`) before IEND.
fn with_iccp(png: &[u8], name: &[u8], profile: &[u8], after_idat: bool) -> Vec<u8> {
    let mut body = name.to_vec();
    body.push(0);
    body.push(0);
    body.extend_from_slice(&zlib_stored(profile));
    let ch = chunk(b"iCCP", &body);
    let ins = if after_idat {
        png.len() - 12
    } else {
        8 + 12 + 13
    };
    let mut v = png[..ins].to_vec();
    v.extend_from_slice(&ch);
    v.extend_from_slice(&png[ins..]);
    v
}

#[test]
fn iccfrompng_corpus_and_profiles() {
    let c = c_exe("iccfrompng");
    let rs = rs_exe!("iccfrompng");
    let d = Diff { c: &c, rs: &rs };

    // every corpus file, alone and in -q mode
    for (name, data) in corpus() {
        d.check(&name, &["in.png"], &[("in.png", &data)], &[]);
    }

    let rgb = one("basn2c08.png");
    let gray = one("basn0g08.png");
    let pal = one("basn3p08.png");
    let inter = one("ibasn6a16.png");
    let mut extracted = 0;
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for (tag, base, space) in [
        ("rgb", &rgb, b"RGB "),
        ("gray", &gray, b"GRAY"),
        ("pal", &pal, b"RGB "),
        ("inter", &inter, b"RGB "),
    ] {
        for pad in [0usize, 4, 1000, 70000] {
            cases.push((
                format!("{tag}-ok-{pad}"),
                with_iccp(base, b"test profile", &icc_profile(space, pad), false),
            ));
        }
        cases.push((
            format!("{tag}-wrongspace"),
            with_iccp(
                base,
                b"x",
                &icc_profile(if space == b"GRAY" { b"RGB " } else { b"GRAY" }, 0),
                false,
            ),
        ));
        cases.push((
            format!("{tag}-after-idat"),
            with_iccp(base, b"late", &icc_profile(space, 0), true),
        ));
        cases.push((format!("{tag}-badlen"), {
            let mut p = icc_profile(space, 8);
            p[0..4].copy_from_slice(&200u32.to_be_bytes());
            with_iccp(base, b"badlen", &p, false)
        }));
        cases.push((format!("{tag}-noacsp"), {
            let mut p = icc_profile(space, 0);
            p[36..40].copy_from_slice(b"xxxx");
            with_iccp(base, b"noacsp", &p, false)
        }));
        cases.push((
            format!("{tag}-tiny"),
            with_iccp(base, b"tiny", &[0, 0, 0, 2, 1, 2], false),
        ));
        cases.push((
            format!("{tag}-empty"),
            with_iccp(base, b"empty", &[], false),
        ));
        cases.push((
            format!("{tag}-noname"),
            with_iccp(base, b"", &icc_profile(space, 0), false),
        ));
    }
    for (name, data) in &cases {
        let o = d.check(name, &["in.png"], &[("in.png", data)], &[]);
        if o.files.contains_key("in.icc") {
            extracted += 1;
        }
        d.check(
            &format!("{name} -q"),
            &["-q", "in.png"],
            &[("in.png", data)],
            &[],
        );
        for (tag, dm) in damaged(data, name.len() as u32).into_iter().take(8) {
            d.check(
                &format!("{name}/{tag}"),
                &["in.png"],
                &[("in.png", &dm)],
                &[],
            );
        }
    }
    assert!(extracted >= 8, "only {extracted} profiles were extracted; the test profiles are not exercising the success path");

    let good = with_iccp(&rgb, b"p", &icc_profile(b"RGB ", 20), false);
    // argument forms
    d.check("no args", &[], &[], &[]);
    d.check("only -q", &["-q"], &[], &[]);
    d.check("missing", &["nothere.png"], &[], &[]);
    d.check("missing -q", &["-q", "nothere.png"], &[], &[]);
    d.check("directory", &["dir"], &[], &["dir"]);
    d.check("empty", &["in.png"], &[("in.png", b"")], &[]);
    d.check(
        "two files",
        &["a.png", "b.png", "none.png", "c.png"],
        &[("a.png", &good), ("b.png", &rgb), ("c.png", &good)],
        &[],
    );
    d.check(
        "-q in the middle",
        &["a.png", "-q", "b.png"],
        &[("a.png", &good), ("b.png", &good)],
        &[],
    );
    d.check("no extension", &["noext"], &[("noext", &good)], &[]);
    d.check(
        "dot in directory",
        &["d.x/file"],
        &[("d.x/file", &good)],
        &[],
    );
    d.check(
        "dot in directory 2",
        &["./d/file"],
        &[("d/file", &good)],
        &[],
    );
    d.check("several dots", &["a.b.c.png"], &[("a.b.c.png", &good)], &[]);
    d.check("trailing dot", &["name."], &[("name.", &good)], &[]);
    d.check("leading dot", &[".hidden"], &[(".hidden", &good)], &[]);
    d.check(
        "same output twice",
        &["x.png", "x.gif"],
        &[("x.png", &good), ("x.gif", &good)],
        &[],
    );
    d.check(
        "output is a directory",
        &["in.png"],
        &[("in.png", &good)],
        &["in.icc"],
    );
    d.check(
        "output exists",
        &["in.png"],
        &[("in.png", &good), ("in.icc", b"old contents")],
        &[],
    );
    d.check("output dir missing", &["nodir/in.png"], &[], &[]);
}

// ---------------------------------------------------------------------------------------------------------------
// simpleover
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn simpleover_backgrounds() {
    let c = c_exe("simpleover");
    let rs = rs_exe!("simpleover");
    let d = Diff { c: &c, rs: &rs };
    for (name, data) in corpus() {
        // to a file, and to stdout
        d.check(
            &format!("{name} file"),
            &["bg.png", "out.png"],
            &[("bg.png", &data)],
            &[],
        );
        d.check(
            &format!("{name} stdout"),
            &["bg.png"],
            &[("bg.png", &data)],
            &[],
        );
    }
}

#[test]
fn simpleover_sprites() {
    let c = c_exe("simpleover");
    let rs = rs_exe!("simpleover");
    let d = Diff { c: &c, rs: &rs };
    let sprites: Vec<(String, Vec<u8>)> = [
        "basn6a08.png",
        "basn6a16.png",
        "basn4a08.png",
        "basn4a16.png",
        "ibasn6a16.png",
        "ibasn4a08.png",
        "basn3p08.png",
        "ftbbn3p08.png",
        "gray-alpha-8-linear.png",
        "rgb-16-1.8-tRNS.png",
        "palette-4-1.8-tRNS.png",
        "gray-1-tRNS.png",
        "ftbwn0g16.png",
        "basn2c08.png",
    ]
    .iter()
    .map(|n| (n.to_string(), one(n)))
    .collect();
    let mut cases = 0;
    for (bgname, bg) in sample() {
        let (w, h) = dims(&bg).unwrap();
        let mut files: Vec<(String, Vec<u8>)> = vec![("bg.png".into(), bg.clone())];
        for (i, (_, s)) in sprites.iter().enumerate() {
            files.push((format!("s{i}.png"), s.clone()));
        }
        let fr: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();

        // one sprite from each input (sprite at least as large as the file: the C overruns its buffer otherwise),
        // added at the origin and in the middle
        for (i, (sname, sdata)) in sprites.iter().enumerate() {
            let (sw, sh) = dims(sdata).unwrap();
            let (pw, ph) = (sw.max(40), sh.max(40));
            let sp = format!("--sprite={pw},{ph},sp");
            let sfile = format!("s{i}.png");
            let (mx, my) = (w.saturating_sub(pw) / 2, h.saturating_sub(ph) / 2);
            let at = format!("{mx},{my}");
            let a: Vec<&str> = vec!["bg.png", "out.png", &sp, &sfile, "--add=sp", "0,0", &at];
            d.check(&format!("{bgname}+{} twice", sname), &a, &fr, &[]);
            let a2: Vec<&str> = vec!["bg.png", "out.png", &sp, &sfile, "--add=sp", "0,0"];
            d.check(&format!("{bgname}+{}", sname), &a2, &fr, &[]);
            // sprite the size of the background
            if sw <= w && sh <= h {
                let sp2 = format!("--sprite={w},{h},big");
                let a3: Vec<&str> = vec!["bg.png", &sp2, &sfile, "--add=big", "0,0"];
                d.check(&format!("{bgname}+{} full (stdout)", sname), &a3, &fr, &[]);
            }
            cases += 3;
        }
        // layered sprite: several files over each other, several sprites, several --add
        let sp = "--sprite=64,64,layers".to_string();
        let args: Vec<&str> = vec![
            "bg.png",
            "out.png",
            &sp,
            "s0.png",
            "s1.png",
            "s4.png",
            "s10.png",
            "--sprite=32,32,second",
            "s2.png",
            "s11.png",
            "--add=second",
            "0,0",
            "--add=layers",
            "0,0",
        ];
        d.check(&format!("{bgname} layers"), &args, &fr, &[]);
        // sprite narrower than the image: rows wrap inside the (taller) sprite buffer exactly like the C
        let args: Vec<&str> = vec![
            "bg.png",
            "out.png",
            "--sprite=16,200,narrow",
            "s0.png",
            "s3.png",
            "--add=narrow",
            "0,0",
        ];
        if h >= 200 {
            d.check(&format!("{bgname} narrow"), &args, &fr, &[]);
        }
        // --at is accepted (and ignored by the C)
        let args: Vec<&str> = vec![
            "bg.png",
            "out.png",
            "--sprite=40,40,sp",
            "--at=3,4",
            "s0.png",
            "--add=sp",
            "0,0",
        ];
        d.check(&format!("{bgname} --at"), &args, &fr, &[]);
        cases += 3;
    }
    assert!(cases > 100);
}

#[test]
fn simpleover_arguments_and_errors() {
    let c = c_exe("simpleover");
    let rs = rs_exe!("simpleover");
    let d = Diff { c: &c, rs: &rs };
    let bg = one("pngtest.png"); // 91x69
    let sp = one("basn6a08.png"); // 32x32
    let bad = &sp[..sp.len() - 20];
    let f: Vec<(&str, &[u8])> = vec![
        ("bg.png", &bg),
        ("sp.png", &sp),
        ("bad.png", bad),
        ("notpng.png", b"nope"),
    ];
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["bg.png"],
        vec!["nothere.png"],
        vec!["nothere.png", "out.png"],
        vec!["notpng.png", "out.png"],
        vec!["bad.png", "out.png"],
        vec!["bg.png", "nodir/out.png"],
        vec!["bg.png", ""],
        vec!["bg.png", "-"],
        vec!["bg.png", "--bogus"],
        vec!["bg.png", "out.png", "--bogus"],
        vec!["bg.png", "out.png", "bogus"],
        vec!["bg.png", "--sprite=40,40,a", "sp.png", "--add=a", "0,0"],
        vec!["bg.png", "out.png", "--sprite"],
        vec!["bg.png", "out.png", "--sprite="],
        vec!["bg.png", "out.png", "--sprite=3"],
        vec!["bg.png", "out.png", "--sprite=3,"],
        vec!["bg.png", "out.png", "--sprite=3,4"],
        vec!["bg.png", "out.png", "--sprite=3,4,"],
        vec!["bg.png", "out.png", "--sprite=3,4,   "],
        vec!["bg.png", "out.png", "--sprite=0,4,a"],
        vec!["bg.png", "out.png", "--sprite=4,0,a"],
        vec!["bg.png", "out.png", "--sprite=x,y,a"],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,toolonganame12345",
            "--add=toolonganame123",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,exactly15chars!",
            "--add=exactly15chars!",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,sixteencharsname",
            "--add=sixteencharsnam",
        ],
        vec!["bg.png", "out.png", "--sprite=4,4,a b"],
        vec!["bg.png", "out.png", "--sprite=4,4, a"],
        vec!["bg.png", "out.png", "--sprite=4,4,a,b", "--add=a,b", "0,0"],
        vec!["bg.png", "out.png", "--sprite= 4, 4,a", "--add=a", "0,0"],
        vec!["bg.png", "out.png", "--sprite=4,4"],
        vec!["bg.png", "out.png", "--sprite=4,4", "--add=sprite-1", "1,1"],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4",
            "--sprite=5,5",
            "--add=sprite-2",
            "1,1",
            "--add=sprite-1",
            "2,2",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,a",
            "--sprite=5,5,a",
            "--add=a",
            "0,0",
        ],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "nothere.png"],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "notpng.png"],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "bad.png"],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "sp.png", "--bogus"],
        vec![
            "bg.png",
            "out.png",
            "--sprite=40,40,a",
            "--at=1,2",
            "--at=3,4",
        ],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "--at=1,2,3"],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "--at=1"],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "--at=x,y"],
        vec!["bg.png", "out.png", "--sprite=40,40,a", "--at="],
        vec!["bg.png", "out.png", "--add=nothing"],
        vec!["bg.png", "out.png", "--add="],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "0,0"],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,a",
            "--add=a",
            "0,0",
            "10,10",
            "87,65",
            "88,65",
            "87,66",
        ],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "-1,0"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "0,-1"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "91,0"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "0,69"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "1"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "1,"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "1,2,3"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "x,y"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", " 1, 2"],
        vec!["bg.png", "out.png", "--sprite=4,4,a", "--add=a", "+1,+2"],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,a",
            "--add=a",
            "99999999999,0",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,a",
            "--add=a",
            "4294967295,0",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4,4,a",
            "--add=a",
            "4294967296,0",
        ],
        vec!["bg.png", "out.png", "--sprite=100,100,a", "--add=a", "0,0"],
        vec!["bg.png", "out.png", "--sprite=91,69,a", "--add=a", "0,0"],
        vec!["bg.png", "out.png", "--sprite=92,69,a", "--add=a", "0,0"],
        vec!["bg.png", "out.png", "--sprite=4294967295,4294967295,huge"],
        vec![
            "bg.png",
            "out.png",
            "--sprite=-4294967295,4,neg",
            "--add=neg",
            "0,0",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=4294967297,4,wrap",
            "--add=wrap",
            "0,0",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=+3,+4,plus",
            "--add=plus",
            "0,0",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=1,1,a",
            "--sprite=1,1,b",
            "--sprite=1,1,c",
            "--sprite=1,1,d",
            "--sprite=1,1,e",
            "--sprite=1,1,f",
            "--sprite=1,1,g",
            "--sprite=1,1,h",
            "--sprite=1,1,i",
            "--sprite=1,1,j",
            "--sprite=1,1,k",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=1,1,a",
            "--sprite=1,1,b",
            "--sprite=1,1,c",
            "--sprite=1,1,d",
            "--sprite=1,1,e",
            "--sprite=1,1,f",
            "--sprite=1,1,g",
            "--sprite=1,1,h",
            "--sprite=1,1,i",
            "--sprite=1,1,j",
            "--add=j",
            "1,1",
            "--add=a",
            "5,5",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=40,40,a",
            "sp.png",
            "--sprite=40,40,b",
            "sp.png",
            "--add=b",
            "0,0",
            "--add=a",
            "0,0",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=40,40,a",
            "sp.png",
            "sp.png",
            "sp.png",
        ],
        vec![
            "bg.png",
            "out.png",
            "--sprite=40,40,a",
            "sp.png",
            "--add=a",
            "0,0",
            "--sprite=5,5,b",
            "--add=b",
            "3,3",
        ],
        vec!["bg.png", "--sprite=40,40,a", "sp.png", "--add=a", "0,0"],
        vec!["bg.png", "-x"],
        vec![
            "bg.png",
            "--sprite=40,40,a",
            "sp.png",
            "--add=a",
            "0,0",
            "extra",
        ],
        vec!["bg.png", "out.png", "--add=a", "0,0"],
    ];
    for a in cases {
        d.check(&format!("{a:?}"), &a, &f, &[]);
    }
    // output file is a directory / unwritable target
    d.check("output dir", &["bg.png", "out.png"], &f, &["out.png"]);
}

// ---------------------------------------------------------------------------------------------------------------
// example.c
// ---------------------------------------------------------------------------------------------------------------

/// The simplified-API `main` of example.c, compiled unchanged from the original file (everything from the first
/// `#include <stddef.h>` up to the closing comment of main).
fn example_simple_c() -> std::path::PathBuf {
    let src = std::fs::read_to_string(lp().join("example.c")).unwrap();
    let a = src
        .find("#include <stddef.h>")
        .expect("includes of example.c");
    let b = src
        .find("/* That's it ;-)")
        .expect("end of main in example.c");
    let dir = root().join("target/progs-c");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("example_simple.c");
    let text = format!("{}\n", &src[a..b]);
    if std::fs::read_to_string(&path)
        .map(|t| t != text)
        .unwrap_or(true)
    {
        std::fs::write(&path, text).unwrap();
    }
    build_c("example_simple", &[path], &[])
}

#[test]
fn example_simple_main_corpus_and_arguments() {
    let c = example_simple_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    for (name, data) in corpus() {
        d.check(&name, &["in.png", "out.png"], &[("in.png", &data)], &[]);
    }
    for (seed, (name, data)) in (7u32..).zip(sample()) {
        for (tag, dm) in damaged(&data, seed) {
            d.check(
                &format!("{name}/{tag}"),
                &["in.png", "out.png"],
                &[("in.png", &dm)],
                &[],
            );
        }
    }
    let good = one("basn6a16.png");
    d.check("no args", &[], &[], &[]);
    d.check("one arg", &["in.png"], &[("in.png", &good)], &[]);
    d.check(
        "three args",
        &["in.png", "a.png", "b.png"],
        &[("in.png", &good)],
        &[],
    );
    d.check("missing input", &["nothere.png", "out.png"], &[], &[]);
    d.check("directory input", &["dir", "out.png"], &[], &["dir"]);
    d.check(
        "empty input",
        &["in.png", "out.png"],
        &[("in.png", b"")],
        &[],
    );
    d.check(
        "not a png",
        &["in.png", "out.png"],
        &[("in.png", b"hello world, not a png at all")],
        &[],
    );
    d.check(
        "output dir missing",
        &["in.png", "nodir/out.png"],
        &[("in.png", &good)],
        &[],
    );
    d.check(
        "output is a directory",
        &["in.png", "out.png"],
        &[("in.png", &good)],
        &["out.png"],
    );
    d.check(
        "output over input",
        &["in.png", "in.png"],
        &[("in.png", &good)],
        &[],
    );
}

fn template_c() -> std::path::PathBuf {
    build_c(
        "example_template",
        &[root().join("crates/png-progs/tests/c/example_template.c")],
        &[],
    )
}

const XFORMS: &[&str] = &[
    "", "s", "S", "a", "p", "pw", "P", "g", "t", "Pt", "b", "tb", "G", "PG", "q", "i", "gi", "h",
    "hp", "r", "A", "W", "f", "rA", "sPgtG", "SPgtbGp", "ahW", "PrAf", "tbPG", "sq", "pi", "AWf",
];

#[test]
fn example_check_if_png() {
    let c = template_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    for (name, data) in corpus() {
        d.check(&name, &["--check", "in.png"], &[("in.png", &data)], &[]);
    }
    d.check("missing", &["--check", "nothere"], &[], &[]);
    d.check("empty", &["--check", "in.png"], &[("in.png", b"")], &[]);
    d.check(
        "short",
        &["--check", "in.png"],
        &[("in.png", b"\x89PN")],
        &[],
    );
    d.check(
        "4 ok bytes",
        &["--check", "in.png"],
        &[("in.png", b"\x89PNG")],
        &[],
    );
    d.check(
        "bad",
        &["--check", "in.png"],
        &[("in.png", b"\x89PNX....")],
        &[],
    );
    d.check("dir", &["--check", "dir"], &[], &["dir"]);
}

/// read_png over methods x transform flags.
fn read_matrix(
    method: &str,
    sig_modes: &[&str],
    files: &[(String, Vec<u8>)],
    xforms: &[&str],
) -> usize {
    let c = template_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    let mut n = 0;
    for (name, data) in files {
        for xf in xforms {
            for sig in sig_modes {
                let o = d.check(
                    &format!("{name} {method} xf={xf} sig={sig}"),
                    &["--read", method, xf, sig, "in.png", "out.dump"],
                    &[("in.png", data)],
                    &[],
                );
                let _ = o;
                n += 1;
            }
        }
    }
    n
}

#[test]
fn example_read_png_entire() {
    let n = read_matrix("entire", &["0", "4"], &sample(), XFORMS);
    assert!(n > 1000);
}

#[test]
fn example_read_png_single() {
    read_matrix("single", &["0"], &sample(), XFORMS);
}

#[test]
fn example_read_png_rect_sparkle() {
    read_matrix("rect", &["0"], &sample(), XFORMS);
    read_matrix("sparkle", &["0"], &sample(), XFORMS);
}

#[test]
fn example_read_png_hilevel() {
    read_matrix("hilevel", &["0", "4"], &sample(), XFORMS);
}

#[test]
fn example_read_png_corpus_and_damaged() {
    let c = template_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    for (name, data) in corpus() {
        for (method, xf) in [
            ("entire", ""),
            ("single", "PtG"),
            ("hilevel", ""),
            ("rect", "sp"),
        ] {
            d.check(
                &format!("{name} {method}"),
                &["--read", method, xf, "0", "in.png", "out.dump"],
                &[("in.png", &data)],
                &[],
            );
        }
        d.check(
            &format!("{name} readfile"),
            &["--readfile", "entire", "", "in.png", "out.dump"],
            &[("in.png", &data)],
            &[],
        );
    }
    for (seed, (name, data)) in (50u32..).zip(sample()) {
        for (tag, dm) in damaged(&data, seed) {
            for (method, xf) in [
                ("entire", "PtG"),
                ("single", ""),
                ("hilevel", "a"),
                ("sparkle", "S"),
            ] {
                d.check(
                    &format!("{name}/{tag} {method}"),
                    &["--read", method, xf, "0", "in.png", "out.dump"],
                    &[("in.png", &dm)],
                    &[],
                );
            }
        }
    }
    d.check(
        "readfile missing",
        &["--readfile", "entire", "", "nothere.png", "out.dump"],
        &[],
        &[],
    );
    d.check(
        "bad sig",
        &["--read", "entire", "", "4", "in.png", "out.dump"],
        &[("in.png", b"\x89PNG\r\n\x1a\n")],
        &[],
    );
    d.check(
        "sig 8",
        &["--read", "entire", "", "8", "in.png", "out.dump"],
        &[("in.png", &one("basn2c08.png"))],
        &[],
    );
}

#[test]
fn example_progressive_reader() {
    let c = template_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    for (name, data) in sample() {
        for chunk in ["1", "7", "64", "1000", "1000000"] {
            for xf in ["", "PtG", "a", "sp", "b", "Af", "q"] {
                d.check(
                    &format!("{name} chunk={chunk} xf={xf}"),
                    &["--prog", chunk, xf, "in.png", "out.dump"],
                    &[("in.png", &data)],
                    &[],
                );
            }
        }
    }
    for (seed, (name, data)) in (90u32..).zip(sample()) {
        for (tag, dm) in damaged(&data, seed) {
            for chunk in ["5", "4096"] {
                d.check(
                    &format!("{name}/{tag} chunk={chunk}"),
                    &["--prog", chunk, "", "in.png", "out.dump"],
                    &[("in.png", &dm)],
                    &[],
                );
            }
        }
    }
    for (name, data) in corpus() {
        d.check(
            &name,
            &["--prog", "300", "", "in.png", "out.dump"],
            &[("in.png", &data)],
            &[],
        );
    }
    d.check(
        "empty",
        &["--prog", "10", "", "in.png", "out.dump"],
        &[("in.png", b"")],
        &[],
    );
}

fn write_matrix(method: &str) -> usize {
    let c = template_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    // (color type, bit depth): valid combinations plus a few invalid ones
    let combos: &[(&str, &str)] = &[
        ("0", "1"),
        ("0", "2"),
        ("0", "4"),
        ("0", "8"),
        ("0", "16"),
        ("2", "8"),
        ("2", "16"),
        ("3", "1"),
        ("3", "2"),
        ("3", "4"),
        ("3", "8"),
        ("4", "8"),
        ("4", "16"),
        ("6", "8"),
        ("6", "16"),
        ("3", "16"),
        ("2", "4"),
        ("0", "3"),
        ("5", "8"),
    ];
    let sizes: &[(&str, &str)] = &[("1", "1"), ("7", "5"), ("33", "17"), ("0", "4"), ("4", "0")];
    let xfs: &[&str] = &["", "i", "hp", "Af", "rW", "w", "pw", "ihp", "f", "A"];
    let mut n = 0;
    for (color, depth) in combos {
        for (w, h) in sizes {
            for inter in ["0", "1"] {
                for xf in xfs {
                    d.check(
                        &format!("{method} c={color} d={depth} {w}x{h} il={inter} xf={xf}"),
                        &["--write", w, h, color, depth, inter, method, xf, "out.png"],
                        &[],
                        &[],
                    );
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn example_write_png_hilevel() {
    assert!(write_matrix("hilevel") > 1000);
}

#[test]
fn example_write_png_entire() {
    write_matrix("entire");
}

#[test]
fn example_write_png_rows1() {
    write_matrix("rows1");
}

#[test]
fn example_write_png_rows3() {
    write_matrix("rows3");
}

#[test]
fn example_write_png_errors() {
    let c = template_c();
    let rs = rs_exe!("example");
    let d = Diff { c: &c, rs: &rs };
    d.check(
        "output dir missing",
        &[
            "--write",
            "4",
            "4",
            "2",
            "8",
            "0",
            "entire",
            "",
            "nodir/out.png",
        ],
        &[],
        &[],
    );
    d.check(
        "output is dir",
        &["--write", "4", "4", "2", "8", "0", "entire", "", "out.png"],
        &[],
        &["out.png"],
    );
    d.check(
        "huge-ish",
        &[
            "--write", "3000", "40", "6", "16", "1", "rows3", "rW", "out.png",
        ],
        &[],
        &[],
    );
}

/// The written files are real PNGs: the C reader accepts what the Rust writer produced (and vice versa) - the byte
/// comparison above already proves identity; this reads one back through the C pngtopng for good measure.
#[test]
fn example_write_png_round_trip() {
    let c = template_c();
    let rs = rs_exe!("example");
    let w = run_in_scratch(
        &rs,
        &["--write", "17", "9", "6", "8", "1", "entire", "", "out.png"],
        &[],
        &[],
        None,
    );
    assert_eq!(w.status, Some(0));
    let png = w
        .files
        .get("out.png")
        .cloned()
        .flatten()
        .expect("out.png written");
    let d = Diff { c: &c, rs: &rs };
    d.check(
        "read back",
        &["--read", "entire", "", "0", "in.png", "out.dump"],
        &[("in.png", &png)],
        &[],
    );
}
