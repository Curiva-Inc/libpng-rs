//! `test-all` and `ci`: the whole test matrix in one command, with a summary table.

use crate::lint;
use crate::steps::*;
use crate::util::*;

pub const HELP_TEST_ALL: &str = "everything, in order: cargo build --workspace; cargo test --workspace --release; upstream-tests;
zlib-upstream-tests; capi-symbols; fuzz test (cargo test -p png-fuzz --release). Keeps going after a failure,
prints a summary table, exits non-zero if any step failed.
[--quick] skip the slow steps (the integration/difftest binaries -> only `--lib --bins` tests run, both upstream
suites and the fuzz test) and keep build, unit tests and capi-symbols
[--fail-fast] stop at the first failure  [--jobs N] cargo parallelism (default $XTASK_JOBS or 4)";

pub const HELP_CI: &str =
    "what CI runs: `lint` (fmt --check + clippy -D warnings) then `test-all`, one summary table
[--quick] [--fail-fast] [--jobs N] as for test-all";

pub fn steps(jobs: usize, quick: bool) -> Vec<Step> {
    let j = jobs.to_string();
    let slow = "--quick";
    let mut v = vec![Step::cargo(
        "cargo build --workspace",
        &["build", "--workspace", "-j", &j],
    )];
    v.push(if quick {
        Step::cargo(
            "cargo test --workspace --release --lib --bins",
            &[
                "test",
                "--workspace",
                "--release",
                "--lib",
                "--bins",
                "-j",
                &j,
            ],
        )
    } else {
        Step::cargo(
            "cargo test --workspace --release",
            &["test", "--workspace", "--release", "-j", &j],
        )
    });
    let mut upstream = Step::xtask("upstream-tests", &["upstream-tests"]);
    let mut zlib = Step::xtask("zlib-upstream-tests", &["zlib-upstream-tests"]);
    let mut fuzz = Step::cargo(
        "fuzz test (cargo test -p png-fuzz --release)",
        &["test", "-p", "png-fuzz", "--release", "-j", &j],
    );
    if quick {
        upstream = upstream.skipped(slow);
        zlib = zlib.skipped(slow);
        fuzz = fuzz.skipped(slow);
    }
    v.push(upstream);
    v.push(zlib);
    v.push(Step::xtask("capi-symbols", &["capi-symbols"]));
    v.push(fuzz);
    v
}

pub fn run_cmd(args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("test-all: {HELP_TEST_ALL}");
        return Ok(());
    }
    let f = parse_flags("test-all", args, true, false)?;
    run_steps("test-all", steps(f.jobs, f.quick), f.fail_fast)
}

pub fn ci_cmd(args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("ci: {HELP_CI}");
        return Ok(());
    }
    let f = parse_flags("ci", args, true, false)?;
    let mut all = lint::steps(f.jobs);
    all.extend(steps(f.jobs, f.quick));
    run_steps("ci", all, f.fail_fast)
}
