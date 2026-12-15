//! Architecture-specific filter and palette code (arm/neon, intel/sse2; mips, powerpc, loongarch, riscv are cross-compile-only or listed as not run). Owner: worker "simd".

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct SimdState {}
