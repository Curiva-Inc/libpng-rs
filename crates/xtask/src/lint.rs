//! `lint`: formatting and clippy over the whole workspace.

use crate::steps::*;
use crate::util::*;

pub const HELP: &str = "formatting + clippy: `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`
[--jobs N] [--fail-fast]; summary table, non-zero exit if either fails";

pub fn steps(jobs: usize) -> Vec<Step> {
    vec![
        Step::cargo("cargo fmt --check", &["fmt", "--all", "--", "--check"]),
        Step::cargo_owned(
            "cargo clippy -D warnings",
            [
                "clippy",
                "--workspace",
                "--all-targets",
                "-j",
                &jobs.to_string(),
                "--",
                "-D",
                "warnings",
            ]
            .map(String::from)
            .to_vec(),
        ),
    ]
}

pub fn run_cmd(args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("lint: {HELP}");
        return Ok(());
    }
    let f = parse_flags("lint", args, false, false)?;
    run_steps("lint", steps(f.jobs), f.fail_fast)
}
