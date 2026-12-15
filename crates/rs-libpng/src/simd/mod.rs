//! Architecture-specific read-filter and palette-expansion code: `arm/`, `intel/`, `mips/`, `powerpc/`,
//! `loongarch/`, `riscv/` of libpng 1.6.59 plus the dispatch of `pngrutil.c:png_init_filter_functions` /
//! `png_read_filter_row` and the `pngrtran.c` palette hooks. Owner: worker "simd".
//!
//! This is the only module tree of `rs-libpng` that may contain `unsafe` (`#![deny(unsafe_code)]` in `lib.rs`,
//! `#![allow(unsafe_code)]` here); every block carries a `// SAFETY:` comment and every raw pointer is taken
//! from a fixed-size local array, never from a caller slice of unchecked length.
//!
//! # Entry points (for `rrow.rs` / `rtran.rs`)
//!
//! * [`read_filter_row`] (`Png` form) / [`SimdState::read_filter_row`] (field form, usable while the row buffer has
//!   been taken out of the `Png`): `-> bool`, `true` iff a SIMD implementation unfiltered the row; `false` means
//!   "use the scalar `png_read_filter_row_*`" (filter value outside 1..=4, bpp not 3/4 for Sub/Avg/Paeth, SIMD
//!   not selected). Like C `png_read_filter_row` it lazily builds the `read_filter[]` table on the first call.
//! * Palette (aarch64 only; see [`neon_palette_available`]): [`riffle_palette`], [`do_expand_palette_rgba8`],
//!   [`do_expand_palette_rgb8`]. The `sp`/`dp` pointers of the C code are `isize` indices into the row buffer.
//!
//! # Selection rules (same as C)
//!
//! * aarch64 NEON: default configuration (`PNG_ARM_NEON_OPT=2`, no `PNG_ARM_NEON_API_SUPPORTED`): always on.
//!   Feature `full-config` (`PNG_ARM_NEON_API_SUPPORTED`): `png.options` PNG_ARM_NEON must be `PNG_OPTION_ON`
//!   (UNSET falls into `default:` of the C `switch` = off). The palette functions are *not* gated by the option in C.
//! * x86/x86_64 SSE2: on (as instructed by the lead; stock C needs `-DPNG_INTEL_SSE`, results are identical).
//! * mips MSA (`target_feature = "msa"`), powerpc64 VSX (`altivec` + `vsx`), loongarch LSX (`lsx` + HWCAP check):
//!   on when the compile-time features exist; riscv RVV and mips MMI are compiled/tested but, like the C default
//!   (`PNG_RISCV_RVV_OPT 0`, `PNG_MIPS_MMI_OPT 0`), never auto-selected.
//! * `RS_LIBPNG_NO_SIMD=1` in the environment, or [`SimdState::force_scalar`], forces the scalar filters and the
//!   scalar palette expansion (DEVIATION: C has no such switch).
#![allow(unsafe_code)]

use crate::consts::*;
use crate::types::*;

pub mod lsx;
pub mod mmi;
pub mod msa;
pub mod rvv;
pub mod vsx;

#[cfg(target_arch = "aarch64")]
pub mod neon;
#[cfg(target_arch = "aarch64")]
pub mod neon_palette;
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub mod sse2;

#[cfg(test)]
mod tests;

/// `void (*)(png_row_infop, png_bytep, png_const_bytep)`: one entry of `png_struct.read_filter[]`.
pub type FilterFn = fn(&RowInfo, &mut [u8], &[u8]);

/// `PNG_FILTER_VALUE_LAST - 1` entries, index `filter - 1`.
pub type FilterTable = [Option<FilterFn>; 4];

/// Worker-owned extra `png_struct` state: the `read_filter[]` table and its "initialised" flag
/// (`read_filter[0] != NULL` in C; `None` entries mean "scalar function installed by `png_init_filter_functions`").
#[derive(Default)]
pub struct SimdState {
    /// `png_init_filter_functions` has run.
    pub filter_init: bool,
    /// SIMD replacements chosen by `PNG_FILTER_OPTIMIZATIONS`; `None` = keep the scalar implementation.
    pub read_filter: FilterTable,
    /// Force the scalar implementations for this `png_struct` (tests, C-ABI crate).
    pub force_scalar: bool,
}

/// `RS_LIBPNG_NO_SIMD=1` (read once).
pub fn env_forces_scalar() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("RS_LIBPNG_NO_SIMD").is_some_and(|v| v == "1"))
}

/// `(pp->options >> option) & 3`.
#[inline]
pub fn option_value(options: u32, option: u32) -> i32 {
    ((options >> option) & 3) as i32
}

/// `row_info->rowbytes` clamped to the slices actually supplied (C relies on the buffer being large enough).
#[inline]
pub(crate) fn clamp_len(row_info: &RowInfo, row: &[u8]) -> usize {
    row_info.rowbytes.min(row.len())
}

/// Copy `src[at..]` (bounded by `lim` and `src.len()`) into a zero-padded array.
#[inline]
pub(crate) fn load<const N: usize>(src: &[u8], at: usize, lim: usize) -> [u8; N] {
    let mut out = [0u8; N];
    let end = at.saturating_add(N).min(lim).min(src.len());
    if at < end {
        out[..end - at].copy_from_slice(&src[at..end]);
    }
    out
}

/// Write `v` to `dst[at..]`, bounded by `lim` and `dst.len()` (bytes past the row are never touched).
#[inline]
pub(crate) fn store(dst: &mut [u8], at: usize, lim: usize, v: &[u8]) {
    let end = at.saturating_add(v.len()).min(lim).min(dst.len());
    if at < end {
        dst[at..end].copy_from_slice(&v[..end - at]);
    }
}

impl SimdState {
    /// C: pngrutil.c:png_init_filter_functions (the `PNG_FILTER_OPTIMIZATIONS(pp, bpp)` call; the scalar
    /// functions it installs first are the caller's `None` entries).
    pub fn init_filter_functions(&mut self, pixel_depth: u8, options: u32) {
        let bpp = (u32::from(pixel_depth) + 7) >> 3;
        self.read_filter = [None; 4];
        self.filter_init = true;
        if self.force_scalar || env_forces_scalar() {
            return;
        }
        install(&mut self.read_filter, bpp, options);
    }

    /// C: pngrutil.c:png_read_filter_row, SIMD part (see module docs). `pixel_depth` and `options` are the
    /// `png_struct` fields of the same name.
    pub fn read_filter_row(
        &mut self,
        pixel_depth: u8,
        options: u32,
        row_info: &RowInfo,
        row: &mut [u8],
        prev_row: &[u8],
        filter: u8,
    ) -> bool {
        if filter > PNG_FILTER_VALUE_NONE && filter < PNG_FILTER_VALUE_LAST {
            if !self.filter_init {
                self.init_filter_functions(pixel_depth, options);
            }
            if let Some(f) = self.read_filter[usize::from(filter) - 1] {
                f(row_info, row, prev_row);
                return true;
            }
        }
        false
    }
}

/// C: pngrutil.c:png_read_filter_row, SIMD part, `png_struct` form. Do not call while `row`/`prev_row` borrow
/// from `png`; use [`SimdState::read_filter_row`] with `png.pixel_depth` / `png.options` then.
pub fn read_filter_row(
    png: &mut Png,
    row_info: &RowInfo,
    row: &mut [u8],
    prev_row: &[u8],
    filter: u8,
) -> bool {
    let (pd, opt) = (png.pixel_depth, png.options);
    png.simd
        .read_filter_row(pd, opt, row_info, row, prev_row, filter)
}

/// Install `table[filter - 1]` (helper of the per-architecture init functions).
#[allow(dead_code)]
pub(crate) fn set(table: &mut FilterTable, filter: u8, f: FilterFn) {
    table[usize::from(filter) - 1] = Some(f);
}

/// `PNG_FILTER_OPTIMIZATIONS(pp, bpp)` for the architecture this crate is compiled for.
#[allow(unused_variables)]
fn install(table: &mut FilterTable, bpp: u32, options: u32) {
    #[cfg(target_arch = "aarch64")]
    neon::init_filter_functions_neon(table, bpp, options);
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    sse2::init_filter_functions_sse2(table, bpp);
    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    msa::init_filter_functions_mips(table, bpp, options);
    #[cfg(target_arch = "powerpc64")]
    vsx::init_filter_functions_vsx(table, bpp, options);
    #[cfg(target_arch = "loongarch64")]
    lsx::init_filter_functions_lsx(table, bpp);
    #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
    rvv::init_filter_functions_rvv(table, bpp);
}

// ---------------------------------------------------------------------------------------------------------------
// Palette expansion hooks (pngrtran.c, PNG_ARM_NEON_INTRINSICS_AVAILABLE). aarch64 only; elsewhere the
// functions below report "not available" / process nothing, exactly like the C stubs-not-compiled case.
// ---------------------------------------------------------------------------------------------------------------

/// `PNG_ARM_NEON_INTRINSICS_AVAILABLE` (compile-time in C): the NEON palette hooks exist on this build.
pub fn neon_palette_available() -> bool {
    cfg!(target_arch = "aarch64") && !env_forces_scalar()
}

/// C: arm/palette_neon_intrinsics.c:png_riffle_palette_neon. The caller (pngrtran.c) does the
/// `riffled_palette == NULL` / `num_trans > 0 && bit_depth == 8` guard and the `png_malloc(256 * 4)`;
/// here `png.riffled_palette` is (re)sized to 1024 bytes and filled.
pub fn riffle_palette(png: &mut Png) {
    #[cfg(target_arch = "aarch64")]
    {
        neon_palette::png_riffle_palette_neon(png);
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = png;
    }
}

/// C: arm/palette_neon_intrinsics.c:png_do_expand_palette_rgba8_neon. `ssp`/`ddp` are indices into `row`
/// (`sp = row + row_width - 1`, `dp = row + row_width * 4 - 1` on entry); may end at -1 like the C pointers.
/// Returns the number of pixels done (the C `int`).
pub fn do_expand_palette_rgba8(
    png: &Png,
    row_info: &RowInfo,
    row: &mut [u8],
    ssp: &mut isize,
    ddp: &mut isize,
) -> u32 {
    #[cfg(target_arch = "aarch64")]
    {
        neon_palette::png_do_expand_palette_rgba8_neon(png, row_info, row, ssp, ddp)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (png, row_info, row, ssp, ddp);
        0
    }
}

/// C: arm/palette_neon_intrinsics.c:png_do_expand_palette_rgb8_neon (see [`do_expand_palette_rgba8`]).
pub fn do_expand_palette_rgb8(
    png: &Png,
    row_info: &RowInfo,
    row: &mut [u8],
    ssp: &mut isize,
    ddp: &mut isize,
) -> u32 {
    #[cfg(target_arch = "aarch64")]
    {
        neon_palette::png_do_expand_palette_rgb8_neon(png, row_info, row, ssp, ddp)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (png, row_info, row, ssp, ddp);
        0
    }
}
