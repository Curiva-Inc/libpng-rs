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
    "verbose", "warnings", "errors", "quiet", "strict", "log", "continue", "sizes", "search", "nowrite",
    "ignore-palette-index", "fix-palette-index",
];

/// (option name, values) for the `--name=value` options of pngcp.c
fn valued() -> Vec<(String, Vec<String>)> {
    let strategy: Vec<&str> = vec!["huffman", "RLE", "fixed", "filtered", "default", "all", "bogus", ""];
    let wbits_idat: Vec<&str> =
        vec!["default", "small", "8", "9", "10", "11", "12", "13", "14", "15", "all", "7", "16", "0x9", "bogus"];
    let wbits_text: Vec<&str> =
        vec!["default", "minimum", "8", "9", "12", "15", "all", "7", "16", "small", "bogus"];
    let level: Vec<&str> =
        vec!["default", "none", "speed", "best", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "all", "10", "-1", "bogus", "low", "high"];
    let mem: Vec<&str> =
        vec!["max", "1", "default", "2", "3", "4", "5", "6", "7", "8", "9", "all", "0", "10", "bogus"];
    let mut v: Vec<(String, Vec<String>)> = Vec::new();
    let s = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    for prefix in ["", "text-", "ICC-profile-"] {
        v.push((format!("{prefix}compression"), s(&["low-memory", "high-speed", "high-read-speed", "low", "medium", "old", "high", "all", "bogus"])));
        v.push((format!("{prefix}strategy"), s(&strategy)));
        v.push((format!("{prefix}level"), s(&level)));
        v.push((format!("{prefix}memLevel"), s(&mem)));
        v.push((format!("{prefix}windowBits"), s(if prefix.is_empty() { &wbits_idat } else { &wbits_text })));
    }
    v.push(("IDAT-size".into(), s(&["default", "minimal", "1", "2", "7", "100", "1000", "65536", "2147483647", "0", "-1", "2147483648", "bogus"])));
    v.push(("log-depth".into(), s(&["on", "off", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "bogus"])));
    v.push(("filter".into(), s(&["all", "off", "none", "sub", "up", "avg", "paeth", "sub,up", "none,paeth", "up,avg,paeth", "off,sub", "", "bogus", "sub,bogus", "sub,", ",sub", "all,none"])));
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
            cases.push(run_args(&["--log", "--sizes", &format!("--{fl}"), &fp, "out.png"]));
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
                if (i + v.len() + name.len()) % 3 != 0 && i > 1 {
                    continue;
                }
                cases.push(run_args(&["--sizes", &format!("--{name}={v}"), &fp, "out.png"]));
                cases.push(run_args(&["--no-search", "--log", &format!("--{name}={v}"), &fp, "out.png"]));
            }
            cases.push(run_args(&[&format!("--{name}"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--no-{name}"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--no-{name}=1"), &fp, "out.png"]));
            cases.push(run_args(&[&format!("--{name}="), &fp, "out.png"]));
        }
    }
    check_all(cases);
}
