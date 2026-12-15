//! `status`: the pinned C originals, test data, build state and tool versions at a glance.

use crate::fetch::{
    LIBPNG_COMMIT, LIBPNG_TAG, PNGSUITE_PNG_COUNT, PNGSUITE_SHA256, PNGSUITE_URL, ZLIB_COMMIT,
    ZLIB_TAG,
};
use crate::steps::wants_help;
use crate::util::*;
use std::fs;
use std::process::Command;

pub const HELP: &str = "print the workspace crates, the oracle pins (tag, pinned commit, commit found on disk), the PngSuite pin,
which oracle-c builds exist, and the versions of the tools the other commands call (rustc, cargo, gcc, cmake, ...)";

/// `[workspace] members` of the root Cargo.toml.
fn members() -> Vec<String> {
    let text = fs::read_to_string(root().join("Cargo.toml")).unwrap_or_default();
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("members") {
            inside = true;
        }
        if inside {
            let mut rest = l;
            while let Some(i) = rest.find('"') {
                let after = &rest[i + 1..];
                let Some(j) = after.find('"') else { break };
                out.push(after[..j].to_string());
                rest = &after[j + 1..];
            }
            if l.contains(']') {
                break;
            }
        }
    }
    out
}

fn description(member: &str) -> String {
    let text = fs::read_to_string(root().join(member).join("Cargo.toml")).unwrap_or_default();
    text.lines()
        .find_map(|l| {
            let l = l.trim();
            l.strip_prefix("description")
                .and_then(|r| r.trim_start().strip_prefix('='))
                .map(|v| v.trim().trim_matches('"').to_string())
        })
        .unwrap_or_default()
}

fn pin(label: &str, dir: &std::path::Path, tag: &str, commit: &str) {
    match rev_parse(dir) {
        Ok(h) if h == commit => println!(
            "  {label:<7} {tag}  {commit}  on disk: OK ({})",
            dir.display()
        ),
        Ok(h) => println!(
            "  {label:<7} {tag}  {commit}  on disk: MISMATCH {h} ({})",
            dir.display()
        ),
        Err(_) => println!(
            "  {label:<7} {tag}  {commit}  on disk: MISSING ({}) -> cargo xtask fetch-oracle",
            dir.display()
        ),
    }
}

fn tool_version(prog: &str, arg: &str) -> String {
    let mut c = Command::new(prog);
    c.arg(arg);
    match capture_both(&mut c) {
        Ok((true, t)) => t.lines().next().unwrap_or("").trim().to_string(),
        Ok((false, _)) => "present, version query failed".into(),
        Err(_) => "NOT FOUND".into(),
    }
}

pub fn run_cmd(args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("status: {HELP}");
        return Ok(());
    }
    if !args.is_empty() {
        return Err(format!("status: takes no arguments (got {args:?})"));
    }
    let base = root();
    println!("checkout   {}", base.display());
    println!("workspace crates:");
    for m in members() {
        println!("  {m:<20} {}", description(&m));
    }
    println!("oracle ({}):", rel_to(&base, &oracle_dir()));
    let od = oracle_dir();
    pin("libpng", &od.join("libpng"), LIBPNG_TAG, LIBPNG_COMMIT);
    pin("zlib", &od.join("zlib"), ZLIB_TAG, ZLIB_COMMIT);
    println!("pngsuite pin:");
    println!("  {PNGSUITE_URL}");
    println!("  sha256 {PNGSUITE_SHA256}  ({PNGSUITE_PNG_COUNT} PNGs)");
    let ps = base.join("third_party/pngsuite");
    match fs::read_to_string(ps.join("SOURCE")) {
        Ok(s) => println!(
            "  on disk: {} PNGs, {}",
            glob_ext(&ps, "png").map(|v| v.len()).unwrap_or(0),
            s.trim()
        ),
        Err(_) => println!("  on disk: MISSING -> cargo xtask fetch-pngsuite"),
    }
    println!("oracle-c builds (target/oracle-c):");
    for f in ["default", "full", "default-simd", "full-simd"] {
        let d = base.join("target/oracle-c").join(f);
        println!(
            "  {f:<13} {}",
            if d.join("libpng.a").is_file() || d.join("lib/libpng.a").is_file() {
                "built"
            } else {
                "not built"
            }
        );
    }
    println!("tools:");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for (p, a) in [
        ("rustc", "--version"),
        (cargo.as_str(), "--version"),
        ("gcc", "--version"),
        (cc.as_str(), "--version"),
        ("cmake", "--version"),
        ("ctest", "--version"),
        ("git", "--version"),
        ("curl", "--version"),
        ("tar", "--version"),
        ("ar", "--version"),
        ("nm", "--version"),
    ] {
        let label = std::path::Path::new(p)
            .file_name()
            .map_or_else(|| p.to_string(), |n| n.to_string_lossy().into_owned());
        let v: String = tool_version(p, a).chars().take(72).collect();
        println!("  {label:<8} {v}");
    }
    Ok(())
}
