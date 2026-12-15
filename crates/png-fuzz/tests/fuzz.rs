//! The fixed-seed differential fuzz run: at least 20,000 distinct mutants through rs-libpng and the C original.
//! `harness = false`: the run prints its own summary (real mutant / session counts), shown without `--nocapture`.
//! Overrides for ad-hoc runs: `FUZZ_SEED`, `FUZZ_COUNT` (the 20,000-mutant minimum is enforced unless `--count` is
//! given explicitly). This executable is also re-run by the harness with `--case N` to replay a failing mutant alone.
fn main() {
    std::process::exit(png_fuzz::harness::cli(0x1b6e_5eed, 20_000, true));
}
