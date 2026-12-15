//! Differential tests: `rs-libpng` against the original C libpng (`png-oracle`). `exec` runs the scripted cases of
//! `png-oracle` against the Rust port; `corpus` finds the test images. See `docs/difftest.md`.
#![allow(
    clippy::chunks_exact_to_as_chunks,
    clippy::too_many_arguments,
    clippy::should_implement_trait
)]

pub mod cases;
pub mod corpus;
pub mod exec;
pub mod write_gen;
