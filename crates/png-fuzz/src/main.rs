//! `cargo run -p png-fuzz --release -- [--seed N] [--count N] [--corpus DIR] [--case N] [--threads N]` (see `--help`)
fn main() {
    std::process::exit(png_fuzz::harness::cli(0x5eed_0001, 20_000, false));
}
