//! Differential test: Rust `cvtcolor` against the original C `contrib/tools/cvtcolor.c`.
mod toolsb_common;
use toolsb_common::*;

const VALS: &[&str] = &[
    "0", "1", "2", "3", "7", "10", "16", "50", "64", "99", "100", "127", "128", "129", "200", "254", "255", "256",
    "1000", "4095", "32767", "32768", "40000", "65534", "65535", "65536", "0x10", "0xff", "0XFF", "010", "0", "00",
    "abc", "-5", "1x", "", " 7", "0x", "+9", "99999999999999999999", "0x1p3", "1.5",
];
const MODES: &[&[&str]] = &[
    &[],
    &["-sRGB"],
    &["-linear"],
    &["-gray"],
    &["-color"],
    &["-sRGB", "-gray"],
    &["-linear", "-gray"],
    &["-sRGB", "-color"],
    &["-linear", "-color"],
    &["-gray", "-color"],
    &["-color", "-gray"],
    &["-linear", "-sRGB", "-color"],
    &["-bogus"],
    &["-"],
    &["-sRGB", "-bogus"],
];

#[test]
fn cvtcolor_random_args() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut cases = Vec::new();
    for mode in MODES {
        for nch in 0..=5usize {
            for _ in 0..12 {
                let mut a: Vec<&str> = mode.to_vec();
                for _ in 0..nch {
                    a.push(VALS[rng.below(VALS.len())]);
                }
                cases.push(case("cvtcolor", &a));
            }
        }
    }
    check_all(cases);
}

#[test]
fn cvtcolor_sweep_in_range() {
    // sweep real conversions over the whole component ranges
    let mut cases = Vec::new();
    for v in (0..=255).step_by(5).chain([1, 2, 3, 254, 255]) {
        let s = v.to_string();
        cases.push(case("cvtcolor", &["-sRGB", &s]));
        cases.push(case("cvtcolor", &["-linear", &s]));
        cases.push(case("cvtcolor", &["-linear", "-color", &s]));
        cases.push(case("cvtcolor", &["-linear", &s, &s, &s]));
        cases.push(case("cvtcolor", &["-linear", "-gray", &s, "255", &s]));
        cases.push(case("cvtcolor", &["-linear", &s, "17", "99", &s]));
    }
    for v in (0..=65535u32).step_by(997).chain([1, 2, 3, 65534, 65535]) {
        let s = v.to_string();
        cases.push(case("cvtcolor", &["-sRGB", &s]));
        cases.push(case("cvtcolor", &[&s]));
        cases.push(case("cvtcolor", &["-gray", &s, &s, &s]));
        cases.push(case("cvtcolor", &["-gray", &s, "3000", "65535", &s]));
        cases.push(case("cvtcolor", &["-sRGB", "-color", &s, &s]));
        cases.push(case("cvtcolor", &["-sRGB", "-color", "-gray", &s, &s, &s, "0"]));
        cases.push(case("cvtcolor", &["-sRGB", &s, "40", &s, &s]));
        cases.push(case("cvtcolor", &["-sRGB", &s, "0"]));
    }
    check_all(cases);
}
