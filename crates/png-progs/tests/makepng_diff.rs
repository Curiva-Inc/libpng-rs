//! Differential test of the Rust `makepng` against the original `makepng.c` (compiled with the one-line syntax fix
//! described in the port's header: the pinned source lacks the `if (colors[0] == 0)` of `else switch`): the generated
//! PNG bytes (stdout and file modes), stderr and exit status must be identical for every option set below.
mod progsc_util;
use progsc_util::*;

fn c_prog() -> std::path::PathBuf {
    build_c_patched(
        "makepng",
        &[(
            "   else switch (channels_of_type(color_type))",
            "   else if (colors[0] == 0) switch (channels_of_type(color_type))",
        )],
    )
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn compare(c: &std::path::Path, rs: &std::path::Path, tag: &str, args: &[String]) {
    // stdout mode
    let ((ca, cf), (ra, rf)) = run_pair(c, rs, tag, b"", &|_| args.to_vec());
    assert_eq!(
        ca, ra,
        "{tag} {args:?}: stdout-mode C vs Rust differ (code {:?}/{:?})",
        ca.code, ra.code
    );
    assert_eq!(cf, rf, "{tag} {args:?}: files differ");
    // file mode: output name appended as the last argument
    let mut fa = args.to_vec();
    fa.push("out.png".into());
    let ((ca, cf), (ra, rf)) = run_pair(c, rs, tag, b"", &|_| fa.clone());
    assert_eq!(ca, ra, "{tag} {fa:?}: file-mode C vs Rust differ");
    assert_eq!(cf, rf, "{tag} {fa:?}: output files differ");
}

#[test]
fn makepng_all_formats_and_options() {
    let c = c_prog();
    let rs = rust_bin!("makepng");
    let types = [
        "gray",
        "palette",
        "rgb",
        "gray-alpha",
        "rgb-alpha",
        "0",
        "2",
        "3",
        "4",
        "6",
        "1",
        "5",
        "7",
    ];
    let depths = ["1", "2", "4", "8", "16", "3", "32"];
    let opts: [&[&str]; 8] = [
        &[],
        &["--sRGB"],
        &["--linear"],
        &["--1.8"],
        &["--tRNS"],
        &["--nofilters", "--sRGB", "--tRNS"],
        &["--small"],
        &["--small", "--1.8", "--tRNS"],
    ];
    let mut n = 0;
    for t in types {
        for d in depths {
            for o in opts {
                let mut a = s(o);
                a.push(t.into());
                a.push(d.into());
                compare(&c, &rs, "fmt", &a);
                n += 1;
            }
        }
    }
    eprintln!("makepng: {n} format/option sets identical");
}

#[test]
fn makepng_color_and_inserts() {
    let c = c_prog();
    let rs = rust_bin!("makepng");
    let sets: Vec<Vec<&str>> = vec![
        vec!["--color=0", "gray", "8"],
        vec!["--color=128", "gray", "8"],
        vec!["--color=255,128", "gray-alpha", "8"],
        vec!["--color=1,2,3", "rgb", "8"],
        vec!["--color=1:2:3:4", "rgba", "8"],
        vec!["--color=1,2,3,4", "rgb-alpha", "16"],
        vec!["--color=65535", "gray", "16"],
        vec!["--color=7", "palette", "8"],
        vec!["--color=7,3", "palette", "4", "--tRNS"],
        vec!["--color=1,2,3", "palette", "8", "--tRNS"],
        vec!["--color=1,2,3,4", "palette", "8", "--tRNS"],
        vec!["--color=1,2", "rgb", "8"],
        vec!["--color=300", "gray", "8"],
        vec!["--color=1", "--small", "gray", "8"],
        vec!["--color=x", "gray", "8"],
        vec!["--color=1,2,3,4,5", "rgb", "8"],
        vec!["--color=70000", "gray", "16"],
        vec!["--insert", "tEXt", "Title:hello world", "gray", "8"],
        vec!["--insert", "zTXt", "Title:hello world", "rgb", "8"],
        vec![
            "--insert",
            "iTXt",
            "Title:en:Titel:hello world",
            "gray",
            "8",
        ],
        vec!["--insert", "iTXt", "Title:en::hello world", "gray", "8"],
        // NOTE: `--insert tEXt K:N*str` with a multi-byte `str` is not compared: the C program passes the
        // non-NUL-terminated fake buffer to png_set_text, which strlen()s it (reads uninitialised heap past the
        // buffer), so the C output is not deterministic.  The Rust port stops at the buffer end.
        vec!["--insert", "tEXt", "Title:3*", "gray", "8"],
        vec!["--insert", "tEXt", "Title:1*", "gray", "8"],
        vec!["--insert", "tEXt", "Title", "gray", "8"],
        vec!["--insert", "tEXt", "A:B:C", "gray", "8"],
        vec!["--insert", "tEXt", "::B", "gray", "8"],
        vec!["--insert", "tEXt", "", "gray", "8"],
        vec!["--insert", "hIST", "1:2:3:4", "palette", "2"],
        vec!["--insert", "hIST", "1:2:99999", "palette", "2"],
        vec!["--insert", "hIST", "1:x", "palette", "2"],
        vec!["--insert", "hIST", "", "palette", "2"],
        vec!["--insert", "sBIT", "8:8:8", "rgb", "8"],
        vec!["--insert", "sBIT", "8", "gray", "8"],
        vec!["--insert", "sBIT", "8:8", "gray-alpha", "8"],
        vec!["--insert", "sBIT", "5:6:5:3", "rgb-alpha", "8"],
        vec!["--insert", "sBIT", "9", "gray", "8"],
        vec!["--insert", "sBIT", "1:2", "gray", "8"],
        vec!["--insert", "sBIT", "4:4:4", "palette", "4"],
        vec!["--insert", "iCCP", "name:1024*abcd", "rgb", "8"],
        vec!["--insert", "iCCP", "name:2*abcd", "rgb", "8"],
        vec!["--insert", "iCCP", "name:3*", "rgb", "8"],
        vec!["--insert", "iCCP", "name:foo", "rgb", "8"],
        vec![
            "--insert",
            "iCCP",
            "name:<definitely-not-a-file",
            "rgb",
            "8",
        ],
        vec!["--insert", "iCCP", "name:<Cargo.toml", "rgb", "8"],
        vec!["--insert", "tEXt", "k:<Cargo.toml", "gray", "8"],
        vec!["--insert", "tEXt", "k:<definitely-not-a-file", "gray", "8"],
        vec!["--insert", "iTXt", "a:b:c", "gray", "8"],
        vec!["--insert", "bKGD", "a", "gray", "8"],
        vec!["--insert", "abc", "a", "gray", "8"],
        vec!["--insert", "tEXt1", "a", "gray", "8"],
        vec![
            "--insert", "tEXt", "a", "--insert", "zTXt", "b:c", "--sRGB", "gray", "8",
        ],
        vec!["--bogus", "gray", "8"],
        vec!["gray", "8", "extra", "file.png"],
        vec!["gray"],
        vec!["8"],
        vec!["9", "8"],
        vec!["gray", "0"],
        vec!["gray", "-1"],
        vec!["grayx", "8"],
        vec!["rgbx", "8", "out2.png"],
        vec!["gray", "8", "-bad"],
        vec!["rgb", "8", "--small", "--color=1,2,3"],
        vec!["palette", "16"],
        vec!["rgb", "4"],
        vec!["gray-alpha", "4"],
        vec!["rgba", "8", "--nofilters"],
        vec!["rgba", "16", "--linear", "--tRNS"],
    ];
    for a in sets {
        let a = s(&a);
        compare(&c, &rs, "ins", &a);
    }
}
