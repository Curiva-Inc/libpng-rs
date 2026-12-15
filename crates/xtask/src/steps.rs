//! A tiny step runner shared by the aggregate commands (`test-all`, `difftest`, `lint`, `ci`, ...): runs a list of
//! commands in order (each under the usual child limits, output streamed), then prints a summary table. A step that
//! fails or times out makes the command exit non-zero.

use crate::util::*;
use std::process::Command;
use std::time::{Duration, Instant};

/// One command of an aggregate run.
pub struct Step {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    /// Overrides the default child timeout.
    pub timeout: Option<Duration>,
    /// Set to leave the step out of the run; shown as `skipped (reason)` in the table.
    pub skip: Option<String>,
}

impl Step {
    /// `cargo <args>` in the repository root.
    pub fn cargo(name: &str, args: &[&str]) -> Step {
        Step {
            name: name.to_string(),
            program: std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()),
            args: args.iter().map(|s| s.to_string()).collect(),
            timeout: None,
            skip: None,
        }
    }

    /// `cargo <args>` with owned arguments.
    pub fn cargo_owned(name: &str, args: Vec<String>) -> Step {
        let mut s = Step::cargo(name, &[]);
        s.args = args;
        s
    }

    /// Another xtask command, run as a child of this executable (isolated, with its own limits).
    pub fn xtask(name: &str, args: &[&str]) -> Step {
        Step {
            name: name.to_string(),
            program: std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "xtask".into()),
            args: args.iter().map(|s| s.to_string()).collect(),
            timeout: None,
            skip: None,
        }
    }

    pub fn skipped(mut self, why: &str) -> Step {
        self.skip = Some(why.to_string());
        self
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args)
            .current_dir(root())
            .env("PATH", path_with_cargo());
        c
    }
}

enum Res {
    Pass,
    Fail(String),
    Skipped(String),
}

fn fmt_dur(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}h{:02}m{:02}s", s / 3600, s % 3600 / 60, s % 60)
    } else if s >= 60 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{:.1}s", d.as_secs_f64())
    }
}

/// Runs the steps in order and prints the summary table. `Err("")` (non-zero exit, nothing more to print) if any step
/// failed. With `fail_fast` the remaining steps are not started after the first failure (they show as `not run`).
pub fn run_steps(title: &str, steps: Vec<Step>, fail_fast: bool) -> Result<()> {
    let total = steps.len();
    let mut rows: Vec<(String, Res, Duration)> = Vec::new();
    let mut stop = false;
    for (i, st) in steps.iter().enumerate() {
        if let Some(why) = &st.skip {
            rows.push((st.name.clone(), Res::Skipped(why.clone()), Duration::ZERO));
            continue;
        }
        if stop {
            rows.push((
                st.name.clone(),
                Res::Skipped("not run after a failure (--fail-fast)".into()),
                Duration::ZERO,
            ));
            continue;
        }
        println!("\n=== [{}/{}] {} ===", i + 1, total, st.name);
        println!("$ {} {}", st.program, st.args.join(" "));
        let start = Instant::now();
        let mut cmd = st.command();
        let lim = Limits::new(st.timeout.unwrap_or_else(default_timeout));
        cmd.stdin(std::process::Stdio::null());
        let res = match spawn_limited(&mut cmd, Sink::Tee, Sink::Tee, lim) {
            Ok(r) if r.success => Res::Pass,
            Ok(r) => Res::Fail(r.status),
            Err(e) => Res::Fail(e),
        };
        if matches!(res, Res::Fail(_)) && fail_fast {
            stop = true;
        }
        rows.push((st.name.clone(), res, start.elapsed()));
    }
    let width = rows.iter().map(|r| r.0.len()).max().unwrap_or(4).max(4);
    println!("\n--- {title}: summary ---");
    println!("{:<width$}  {:<8}  {:>9}  detail", "step", "result", "time");
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    for (name, res, d) in &rows {
        let (tag, detail) = match res {
            Res::Pass => {
                pass += 1;
                ("ok", String::new())
            }
            Res::Fail(m) => {
                fail += 1;
                ("FAIL", m.clone())
            }
            Res::Skipped(m) => {
                skip += 1;
                ("skipped", m.clone())
            }
        };
        println!("{name:<width$}  {tag:<8}  {:>9}  {detail}", fmt_dur(*d));
    }
    println!("{pass} passed, {fail} failed, {skip} skipped (of {total})");
    if fail > 0 {
        println!("RESULT: FAIL");
        Err(String::new())
    } else {
        println!("RESULT: OK");
        Ok(())
    }
}

/// Parses the flags shared by the aggregate commands out of `args`: `--quick`, `--fail-fast`, `--jobs N`/`-j N`
/// (default `$XTASK_JOBS` or 4), and everything after `--` (returned as the passthrough list).
pub struct Flags {
    pub quick: bool,
    pub fail_fast: bool,
    pub jobs: usize,
    pub rest: Vec<String>,
}

pub fn parse_flags(
    cmd: &str,
    args: &[String],
    allow_quick: bool,
    allow_rest: bool,
) -> Result<Flags> {
    let mut f = Flags {
        quick: false,
        fail_fast: false,
        jobs: default_jobs(),
        rest: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--quick" if allow_quick => f.quick = true,
            "--fail-fast" => f.fail_fast = true,
            "--jobs" | "-j" => {
                f.jobs = it
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{cmd}: --jobs needs a positive number"))?;
            }
            "--" if allow_rest => {
                f.rest = it.by_ref().cloned().collect();
            }
            other => return Err(format!("{cmd}: unknown argument {other} (try --help)")),
        }
    }
    Ok(f)
}

/// True when the arguments ask for help.
pub fn wants_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "-h" || a == "--help")
}
