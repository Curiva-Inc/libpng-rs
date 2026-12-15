//! `difftest`, `tools-test`, `progs-test`, `fuzz`: the differential suites one at a time.

use crate::steps::*;
use crate::util::*;
use std::process::Command;

pub const HELP_DIFFTEST: &str = "png-difftest (rs-libpng vs the C original): cargo test -p png-difftest --release, once with the default
config and once with --features full-config; summary table, non-zero exit on failure
[--jobs N] [--fail-fast] [-- <args for the test binaries, e.g. a name filter>]";

pub const HELP_TOOLS: &str = "png-tools differential tests (contrib/tools + gregbook ports vs the C programs): cargo test -p png-tools --release
[--jobs N] [-- <test binary args>]";

pub const HELP_PROGS: &str = "png-progs differential tests (libtests + examples + pngminim ports vs the C programs): cargo test -p png-progs --release
[--jobs N] [-- <test binary args>]";

pub const HELP_FUZZ: &str = "mutation fuzzer: cargo run -p png-fuzz --release -- <args> (all arguments are passed through to png-fuzz,
e.g. `--seed N --count N --time-limit SECS`; `fuzz --help` shows its own usage). Exit status is the fuzzer's";

fn test_step(
    name: &str,
    package: &str,
    features: Option<&str>,
    jobs: usize,
    rest: &[String],
) -> Step {
    let mut a: Vec<String> = ["test", "-p", package, "--release", "-j"]
        .map(String::from)
        .to_vec();
    a.push(jobs.to_string());
    if let Some(f) = features {
        a.push("--features".into());
        a.push(f.into());
    }
    if !rest.is_empty() {
        a.push("--".into());
        a.extend(rest.iter().cloned());
    }
    Step::cargo_owned(name, a)
}

pub fn difftest(args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("difftest: {HELP_DIFFTEST}");
        return Ok(());
    }
    let f = parse_flags("difftest", args, false, true)?;
    let steps = vec![
        test_step(
            "png-difftest (default config)",
            "png-difftest",
            None,
            f.jobs,
            &f.rest,
        ),
        test_step(
            "png-difftest --features full-config",
            "png-difftest",
            Some("full-config"),
            f.jobs,
            &f.rest,
        ),
    ];
    run_steps("difftest", steps, f.fail_fast)
}

fn single(cmd: &str, help: &str, package: &str, args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("{cmd}: {help}");
        return Ok(());
    }
    let f = parse_flags(cmd, args, false, true)?;
    let name = format!("{package} differential tests");
    run_steps(
        cmd,
        vec![test_step(&name, package, None, f.jobs, &f.rest)],
        f.fail_fast,
    )
}

pub fn tools_test(args: &[String]) -> Result<()> {
    single("tools-test", HELP_TOOLS, "png-tools", args)
}

pub fn progs_test(args: &[String]) -> Result<()> {
    single("progs-test", HELP_PROGS, "png-progs", args)
}

pub fn fuzz(args: &[String]) -> Result<()> {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.current_dir(root())
        .env("PATH", path_with_cargo())
        .args(["run", "-p", "png-fuzz", "--release", "--"])
        .args(args);
    run(&mut c)
}
