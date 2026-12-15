//! Fixed-seed mutation fuzzing of rs-libpng against the C oracle (png-oracle): deterministic mutants of the PngSuite /
//! testpngs / pngtest / synthetic seeds, run through both implementations and compared transcript by transcript.
//! Entry points: [`harness::run`], the `png-fuzz` binary and the `tests/fuzz.rs` integration test.
#![forbid(unsafe_code)]
// `*rng.pick(&[..])` keeps the element type explicit at call sites whose inference would otherwise change.
#![allow(clippy::too_many_arguments, clippy::explicit_auto_deref)]

pub mod harness;
pub mod mutate;
pub mod pngfile;
pub mod prng;
pub mod simple;
pub mod synth;
