//! `cargo xtask <command>`: all scripting of the repository (fetching the pinned C originals and test data, building
//! the C oracle, running libpng's own upstream C test suite against the C original and the Rust port). Test and
//! development tooling only; nothing here is part of the port. No dependencies beyond std.

mod capi_symbols;
mod clean_tmp;
mod difftest;
mod fetch;
mod lint;
mod oracle_c;
mod sha256;
mod status;
mod steps;
mod test_all;
mod upstream;
mod util;
mod zlib_upstream;

use std::process::ExitCode;
use util::Result;

type Cmd = fn(&[String]) -> Result<()>;

const COMMANDS: &[(&str, Cmd, &str)] = &[
    (
        "fetch-oracle",
        fetch::oracle,
        "pinned libpng v1.6.59 + zlib v1.3.1 -> oracle/{libpng,zlib} (shared via the main checkout)",
    ),
    (
        "fetch-pngsuite",
        fetch::pngsuite,
        "full PngSuite (sha256-verified; falls back to oracle contrib/pngsuite) -> third_party/pngsuite",
    ),
    (
        "build-oracle-c",
        oracle_c::run_cmd,
        "original C libpng+zlib -> target/oracle-c/{default,full}[-simd] [--simd] [--jobs N] [default|full]",
    ),
    (
        "upstream-tests",
        upstream::run_cmd,
        "libpng's own C tests vs the C original and the port (--help for flags)",
    ),
    (
        "capi-symbols",
        capi_symbols::run_cmd,
        "png-capi symbol audit: PNG_EXPORTs of png.h (both header variants) vs `nm -D` of the cdylib [--lib P] [--release]",
    ),
    (
        "zlib-upstream-tests",
        zlib_upstream::run_cmd,
        "zlib's own C tests/examples vs the C original and zlib-capi (--help for flags)",
    ),
    (
        "ctest-list",
        upstream::list_cmd,
        "print the reproduced CMake ctest list [--suite S] [--check-cmake]",
    ),
    (
        "test-all",
        test_all::run_cmd,
        test_all::HELP_TEST_ALL,
    ),
    ("difftest", difftest::difftest, difftest::HELP_DIFFTEST),
    ("tools-test", difftest::tools_test, difftest::HELP_TOOLS),
    ("progs-test", difftest::progs_test, difftest::HELP_PROGS),
    ("fuzz", difftest::fuzz, difftest::HELP_FUZZ),
    ("lint", lint::run_cmd, lint::HELP),
    ("clean-tmp", clean_tmp::run_cmd, clean_tmp::HELP),
    ("status", status::run_cmd, status::HELP),
    ("ci", test_all::ci_cmd, test_all::HELP_CI),
];

const LIMITS_HELP: &str = "every child process xtask starts has a timeout and an output cap (stdout and stderr each); a child that exceeds
either is killed together with its process tree and the step is reported as failed.
  XTASK_TIMEOUT_SECS    per-child timeout, default 7200 (git/curl/tar/ar/nm/gcc/cmake: at most 600)
  XTASK_OUTPUT_CAP_MB   per-stream output cap, default 256
  XTASK_JOBS            default parallelism, default 4
  XTASK_ROOT            repository root override;  LIBPNG_RS_ORACLE  oracle directory override";

/// Prints the command table; a description may span several lines (continuation lines are indented).
fn usage(to_stdout: bool) {
    let mut out = String::from("usage: cargo xtask <command> [args]\n\ncommands:\n");
    for (n, _, d) in COMMANDS {
        let mut lines = d.lines();
        out.push_str(&format!("  {n:<20} {}\n", lines.next().unwrap_or("")));
        for l in lines {
            out.push_str(&format!("  {:<20} {l}\n", ""));
        }
    }
    out.push_str(&format!(
        "\nlimits and environment:\n  {}\n",
        LIMITS_HELP.replace('\n', "\n  ")
    ));
    if to_stdout {
        print!("{out}");
    } else {
        eprint!("{out}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        usage(false);
        return ExitCode::from(2);
    };
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        usage(true);
        return ExitCode::SUCCESS;
    }
    match COMMANDS.iter().find(|(n, _, _)| n == cmd) {
        Some((_, f, _)) => match f(rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) if msg.is_empty() => ExitCode::from(1),
            Err(msg) => {
                eprintln!("error: {msg}");
                ExitCode::from(1)
            }
        },
        None => {
            usage(false);
            eprintln!("error: unknown command: {cmd}");
            ExitCode::from(2)
        }
    }
}
