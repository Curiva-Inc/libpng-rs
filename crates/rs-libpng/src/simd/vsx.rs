//! Port of powerpc/filter_vsx_intrinsics.c and powerpc/powerpc_init.c (PowerPC VSX / AltiVec, 128-bit).
//!
//! NOT COMPILE-CHECKED WITH THE REAL INTRINSICS: `core::arch::powerpc64` is nightly-only. This is a *lane model*
//! that keeps the C structure exactly, including the address-dependent part: a scalar head up to the next 16-byte
//! boundary of `row + bpp` (`vsx_declare_common_vars`), 16-byte vector steps (a 16-lane array; the
//! `vec_perm` shifts + `vec_add`/`vec_avg`/`vec_cmpeq`/`vec_sel` sequences of the C code are the per-lane
//! recurrences `out[k] = in[k] + predictor(out[k-bpp], up[k], up[k-bpp])` they compute), and a scalar tail.
//! The scalar steps for the first `bpp` bytes of each vector step and the "last element" fix-up of the 3-byte
//! functions (`16 % 3 == 1`) are kept. Compiled and tested on every target; selected on powerpc64 with
//! AltiVec+VSX.
use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sub,
    Avg,
    Paeth,
}

/// The predictor of one byte: `a` = left (already decoded), `b` = above, `c` = above-left.
#[inline]
fn predictor(kind: Kind, a: u8, b: u8, c: u8) -> u8 {
    match kind {
        Kind::Sub => a,
        // (int)(*pp + *(rp - bpp)) / 2
        Kind::Avg => ((u16::from(a) + u16::from(b)) / 2) as u8,
        // vsx_paeth_process
        Kind::Paeth => {
            let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
            let p = ib - ic;
            let pc0 = ia - ic;
            let mut pa = p.abs();
            let pb = pc0.abs();
            let pc = (p + pc0).abs();
            let mut r = ia;
            if pb < pa {
                pa = pb;
                r = ib;
            }
            if pc < pa {
                r = ic;
            }
            r as u8
        }
    }
}

/// `vsx_declare_common_vars`: `(unaligned_top, istop)` for `rp = row + offset`.
fn common_vars(addr: usize, rowbytes: usize) -> (usize, usize) {
    let mut unaligned_top = 16 - (addr % 16);
    if unaligned_top == 16 {
        unaligned_top = 0;
    }
    let mut istop = rowbytes;
    if unaligned_top < istop {
        istop -= unaligned_top;
    } else {
        unaligned_top = istop;
        istop = 0;
    }
    (unaligned_top, istop)
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_up_vsx
pub fn png_read_filter_row_up_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let (unaligned_top, mut istop) = common_vars(row.as_ptr() as usize, lim);
    let (mut rp, mut pp) = (0usize, 0usize);
    let step = |row: &mut [u8], rp: usize, pp: usize| {
        let p = prev_row.get(pp).copied().unwrap_or(0);
        if rp < lim {
            row[rp] = row[rp].wrapping_add(p);
        }
    };
    // Altivec operations require 16-byte aligned data but input can be unaligned. So we calculate the
    // unaligned part as usual.
    for _ in 0..unaligned_top {
        step(row, rp, pp);
        rp += 1;
        pp += 1;
    }
    // Using SIMD while we can
    while istop >= 16 {
        let r: [u8; 16] = load(row, rp, lim);
        let p: [u8; 16] = load(prev_row, pp, lim);
        let mut o = [0u8; 16];
        for l in 0..16 {
            o[l] = r[l].wrapping_add(p[l]); // vec_add
        }
        store(row, rp, lim, &o);
        pp += 16;
        rp += 16;
        istop -= 16;
    }
    // If byte count of row is not divisible by 16 we will process remaining part as usual
    for _ in 0..istop {
        step(row, rp, pp);
        rp += 1;
        pp += 1;
    }
}

/// The common skeleton of sub3/sub4/avg3/avg4/paeth3/paeth4 (the six C functions differ only in the predictor,
/// in `offset` (sub: `bpp`; avg/paeth: processing starts at `row` but alignment is computed for `row + bpp`) and
/// in the first-pixel handling).
// the trailing `pp += 1` of the last scalar step mirrors the C pointer bump and is never read.
#[allow(unused_assignments)]
fn filter_vsx(kind: Kind, bpp: usize, row: &mut [u8], prev_row: &[u8], lim: usize) {
    let (unaligned_top, mut istop) = common_vars(row.as_ptr() as usize + bpp, lim);
    let mut rp = bpp; // row + offset
    let mut pp = 0usize;

    // One scalar byte at index `k` (rp / pp advance in lock step in the C code, so pp == rp).
    let scalar = |row: &mut [u8], k: usize| {
        let a = if k >= bpp {
            row.get(k - bpp).copied().unwrap_or(0)
        } else {
            0
        };
        let b = prev_row.get(k).copied().unwrap_or(0);
        let c = if k >= bpp {
            prev_row.get(k - bpp).copied().unwrap_or(0)
        } else {
            0
        };
        if k < lim {
            row[k] = row[k].wrapping_add(predictor(kind, a, b, c));
        }
    };

    if kind != Kind::Sub {
        // rp -= bpp; if (istop >= bpp) istop -= bpp;
        rp -= bpp;
        if istop >= bpp {
            istop -= bpp;
        }
        // Process the first pixel in the row completely (Up / half-Up; see the C comment).
        for _ in 0..bpp {
            scalar(row, rp);
            rp += 1;
            pp += 1;
        }
    }

    // Altivec operations require 16-byte aligned data but input can be unaligned.
    for _ in 0..unaligned_top {
        scalar(row, rp);
        rp += 1;
        pp += 1;
    }

    // Using SIMD while we can
    while istop >= 16 {
        for _ in 0..bpp {
            scalar(row, rp);
            rp += 1;
            pp += 1;
        }
        rp -= bpp;
        pp -= bpp;
        // vec_ld(rp) / vec_ld_unaligned(pp): the 16-lane window; lanes [0, bpp) are final already.
        let mut v: [u8; 16] = load(row, rp, lim);
        let pv: [u8; 16] = load(prev_row, pp, lim);
        let last_lane = if bpp == 4 { 16 } else { 15 }; // 3-byte: 4 groups of 3 lanes, lane 15 is done by hand
        for k in bpp..last_lane {
            v[k] = v[k].wrapping_add(predictor(kind, v[k - bpp], pv[k], pv[k - bpp]));
        }
        store(row, rp, lim, &v);
        if bpp == 4 {
            rp += 16;
            pp += 16;
            istop -= 16;
        } else {
            rp += 15;
            pp += 15;
            istop -= 16;
            // Since 16 % bpp = 16 % 3 = 1, last element of array must be proceeded manually
            scalar(row, rp);
            rp += 1;
            pp += 1;
        }
    }

    // process the remaining part as usual
    for _ in 0..istop % 16 {
        scalar(row, rp);
        rp += 1;
        pp += 1;
    }
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_sub4_vsx
pub fn png_read_filter_row_sub4_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    filter_vsx(Kind::Sub, 4, row, prev_row, lim);
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_sub3_vsx
pub fn png_read_filter_row_sub3_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    filter_vsx(Kind::Sub, 3, row, prev_row, lim);
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_avg4_vsx
pub fn png_read_filter_row_avg4_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    filter_vsx(Kind::Avg, 4, row, prev_row, lim);
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_avg3_vsx
pub fn png_read_filter_row_avg3_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    filter_vsx(Kind::Avg, 3, row, prev_row, lim);
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_paeth4_vsx
pub fn png_read_filter_row_paeth4_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    filter_vsx(Kind::Paeth, 4, row, prev_row, lim);
}

// C: filter_vsx_intrinsics.c:png_read_filter_row_paeth3_vsx
pub fn png_read_filter_row_paeth3_vsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    filter_vsx(Kind::Paeth, 3, row, prev_row, lim);
}

/// C: powerpc/powerpc_init.c:png_init_filter_functions_vsx
///
/// `PNG_POWERPC_VSX_OPT` is 2 iff `__PPC64__ && __ALTIVEC__ && __VSX__`. With `full-config`
/// (`PNG_POWERPC_VSX_API_SUPPORTED`) the option `PNG_POWERPC_VSX` must be `PNG_OPTION_ON` (no CHECK support is
/// compiled in the default/full configs, so UNSET is `default: return`).
#[allow(dead_code, unused_variables)]
pub fn init_filter_functions_vsx(table: &mut FilterTable, bpp: u32, options: u32) {
    if !(cfg!(target_feature = "altivec") && cfg!(target_feature = "vsx")) {
        return;
    }
    #[cfg(feature = "full-config")]
    if super::option_value(options, PNG_POWERPC_VSX) != PNG_OPTION_ON {
        return;
    }

    set(table, PNG_FILTER_VALUE_UP, png_read_filter_row_up_vsx);

    if bpp == 3 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_vsx);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_vsx);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth3_vsx,
        );
    } else if bpp == 4 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_vsx);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_vsx);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth4_vsx,
        );
    }
}
