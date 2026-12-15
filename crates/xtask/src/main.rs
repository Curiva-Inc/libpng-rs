//! `cargo xtask <command>`: all scripting of the repository (fetching the pinned C originals and test data, building
//! the C oracle, running libpng's own upstream C test suite against the C original and the Rust port). Test and
//! development tooling only; nothing here is part of the port. No dependencies beyond std.

mod capi_symbols;
mod fetch;
mod oracle_c;
mod sha256;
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
];

fn usage() {
    eprintln!("usage: cargo xtask <command> [args]\n\ncommands:");
    for (n, _, d) in COMMANDS {
        eprintln!("  {n:<16} {d}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        usage();
        return ExitCode::from(2);
    };
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        usage();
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
            usage();
            eprintln!("error: unknown command: {cmd}");
            ExitCode::from(2)
        }
    }
}
