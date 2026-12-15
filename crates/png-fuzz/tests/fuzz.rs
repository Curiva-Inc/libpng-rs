//! The fixed-seed differential fuzz run: at least 20,000 distinct mutants through rs-libpng and the C original.
//! `harness = false`: the run prints its own summary (real mutant / session counts), shown without `--nocapture`.
//! Overrides for ad-hoc runs: `FUZZ_SEED`, `FUZZ_COUNT` (never below 20000 in the committed default).
use png_fuzz::harness::{print_failures, run, Config};

const DEFAULT_SEED: u64 = 0x1b6e_5eed;
const REQUIRED_MUTANTS: u64 = 20_000;

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().map_or(default, |v| {
        v.strip_prefix("0x")
            .map_or_else(|| v.parse(), |h| u64::from_str_radix(h, 16))
            .unwrap_or_else(|_| panic!("{name}: not a number"))
    })
}

fn main() {
    let seed = env_u64("FUZZ_SEED", DEFAULT_SEED);
    let count = env_u64("FUZZ_COUNT", REQUIRED_MUTANTS);
    let mut cfg = Config::new(seed, count);
    cfg.progress = true;
    let r = run(&cfg);
    print_failures(&r, 10);
    println!("{}", r.summary());
    if count >= REQUIRED_MUTANTS {
        assert!(
            r.mutants >= REQUIRED_MUTANTS,
            "only {} distinct mutants were tested, {REQUIRED_MUTANTS} required",
            r.mutants
        );
    }
    if !r.failures.is_empty() {
        eprintln!("failing mutants saved in {}", cfg.crash_dir.display());
        std::process::exit(1);
    }
    println!("test fuzz ... ok: {} distinct mutants, {} sessions, no divergence from the C original, no panic", r.mutants, r.sessions());
}
