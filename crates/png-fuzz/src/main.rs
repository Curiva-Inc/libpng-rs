//! `cargo run -p png-fuzz --release -- [--seed N] [--count N] [--corpus DIR] [--case N] [--threads N]`
use png_fuzz::harness::{print_failures, run, Config};

fn parse_u64(s: &str) -> u64 {
    let r = if let Some(h) = s.strip_prefix("0x") {
        u64::from_str_radix(h, 16)
    } else {
        s.parse()
    };
    r.unwrap_or_else(|_| panic!("not a number: {s}"))
}

fn main() {
    let mut cfg = Config::new(0x5eed_0001, 20_000);
    cfg.progress = true;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |name: &str| {
            args.next()
                .unwrap_or_else(|| panic!("{name} needs a value"))
        };
        match a.as_str() {
            "--seed" => cfg.seed = parse_u64(&val("--seed")),
            "--count" => cfg.count = parse_u64(&val("--count")),
            "--corpus" => cfg.corpus = Some(val("--corpus").into()),
            "--case" => cfg.only_case = Some(parse_u64(&val("--case"))),
            "--threads" => cfg.threads = parse_u64(&val("--threads")) as usize,
            "--crash-dir" => cfg.crash_dir = val("--crash-dir").into(),
            "--time-limit" => {
                cfg.time_limit = std::time::Duration::from_secs(parse_u64(&val("--time-limit")))
            }
            "-h" | "--help" => {
                println!(
                    "usage: png-fuzz [--seed N] [--count N] [--corpus DIR] [--case N] [--threads N] [--crash-dir DIR] [--time-limit SECS]\n\
                     failing mutants are saved to target/fuzz-crashes/"
                );
                return;
            }
            other => panic!("unknown argument {other} (try --help)"),
        }
    }
    let r = run(&cfg);
    print_failures(&r, 10);
    println!("{}", r.summary());
    if !r.failures.is_empty() {
        eprintln!("failing mutants saved in {}", cfg.crash_dir.display());
        std::process::exit(1);
    }
}
