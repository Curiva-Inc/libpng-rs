//! Differential test: Rust `makesRGB` against the original C `contrib/tools/makesRGB.c`.
mod toolsb_common;
use toolsb_common::*;

#[test]
fn makesrgb_output_identical() {
    check_all(vec![
        case("makesRGB", &[]),
        case("makesRGB", &["--test"]),
        case("makesRGB", &["--other"]),
        case("makesRGB", &["--test", "extra"]),
    ]);
}

#[test]
fn makesrgb_matches_libpng_tables() {
    // The printed tables are the ones compiled into pngpriv.h / png.c (png_sRGB_table etc.).
    let (c, r) = run_pair(&case("makesRGB", &[]));
    assert_eq!(c.stdout, r.stdout);
    let text = String::from_utf8(r.stdout).unwrap();
    let png_c = std::fs::read_to_string(libpng_src().join("png.c")).unwrap();
    for name in [
        "png_sRGB_table[256]",
        "png_sRGB_base[512]",
        "png_sRGB_delta[512]",
    ] {
        let from_tool = text
            .split(name)
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .replace([' ', '\n'], "");
        let from_png = png_c
            .split(name)
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .replace([' ', '\n'], "");
        assert_eq!(from_tool, from_png, "{name}");
    }
}
