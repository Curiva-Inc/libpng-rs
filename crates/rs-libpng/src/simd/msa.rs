//! Port of mips/filter_msa_intrinsics.c and mips/mips_init.c:png_init_filter_functions_mips (MIPS SIMD
//! Architecture, 128-bit).
//!
//! NOT COMPILE-CHECKED WITH THE REAL INTRINSICS: `core::arch::mips` (MSA) is nightly-only. This is a *lane model*:
//! the block structure of the C code is kept (head pixel done separately, then 12-byte blocks of four 3-byte
//! pixels or 16-byte blocks of four 4-byte pixels starting at the second pixel, `up` in 64/32/16-byte strips),
//! a `v16u8` is a `[u8; 16]`, and the intrinsics are the per-lane operations they perform (`sldi_b` with a zero
//! first operand = shift down with zero fill, `ave_u_b` = truncating average, `hsub_u_h` on `ilvr_b` pairs = the
//! signed 16-bit differences b-c and a-c, `clt_u_h` + `bmnz_v` = compare/select). Compiled and tested on every
//! target; selected only on mips (with `target_feature = "msa"`).
use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;

type V16 = [u8; 16];

#[inline]
fn add_b(a: V16, b: V16) -> V16 {
    let mut o = a;
    for i in 0..16 {
        o[i] = a[i].wrapping_add(b[i]);
    }
    o
}

/// `__msa_sldi_b(zero, v, n)`: bytes of `v` shifted down by `n`, zero filled at the top.
#[inline]
fn sldi_b(v: V16, n: usize) -> V16 {
    let mut o = [0u8; 16];
    for i in 0..16 - n {
        o[i] = v[i + n];
    }
    o
}

/// `__msa_ave_u_b`: (a + b) >> 1 per lane.
#[inline]
fn ave_u_b(a: V16, b: V16) -> V16 {
    let mut o = [0u8; 16];
    for i in 0..16 {
        o[i] = ((u16::from(a[i]) + u16::from(b[i])) >> 1) as u8;
    }
    o
}

// C: filter_msa_intrinsics.c:png_read_filter_row_up_msa
pub fn png_read_filter_row_up_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let istop = clamp_len(row_info, row);
    // The C code handles istop in 64-byte strips and then 32/16-byte strips with over-reading `LD_UB`s of the
    // last, partially filled, vector; every strip is the same lane-wise add. The tail is a masked 16-byte strip.
    let mut pos = 0;
    while pos < istop {
        let r: V16 = load(row, pos, istop);
        let p: V16 = load(prev_row, pos, istop);
        store(row, pos, istop, &add_b(r, p));
        pos += 16;
    }
}

/// The shared prologue/loop of `sub3`/`sub4` (`sub4`: pixel = 4 bytes, block = 16; `sub3`: 3 and 12).
fn sub_msa(row: &mut [u8], lim: usize, bpp: usize) {
    // istop -= bpp; src0 = first pixel (lanes 0..bpp)
    let istop = lim.saturating_sub(bpp);
    let mut src0: V16 = [0; 16];
    let first: [u8; 4] = load(row, 0, lim);
    src0[..bpp].copy_from_slice(&first[..bpp]);
    let blk = 4 * bpp; // 16 or 12 bytes per iteration
    let mut count = 0;
    while count < istop {
        let at = bpp + count;
        let mut src1: V16 = load(row, at, lim);
        let mut src2 = sldi_b(src1, bpp);
        let mut src3 = sldi_b(src1, 2 * bpp);
        let mut src4 = sldi_b(src1, 3 * bpp);
        src1 = add_b(src1, src0);
        src2 = add_b(src2, src1);
        src3 = add_b(src3, src2);
        src4 = add_b(src4, src3);
        src0 = src4;
        // ILVEV_W2/VSHF_B2: pack the low pixel of src1..src4 contiguously
        let mut out = [0u8; 16];
        for (k, s) in [src1, src2, src3, src4].iter().enumerate() {
            out[k * bpp..(k + 1) * bpp].copy_from_slice(&s[..bpp]);
        }
        store(row, at, lim, &out[..blk]);
        count += blk;
    }
}

// C: filter_msa_intrinsics.c:png_read_filter_row_sub4_msa
pub fn png_read_filter_row_sub4_msa(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    sub_msa(row, lim, 4);
}

// C: filter_msa_intrinsics.c:png_read_filter_row_sub3_msa
pub fn png_read_filter_row_sub3_msa(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    sub_msa(row, lim, 3);
}

/// The shared body of `avg3`/`avg4`.
fn avg_msa(row: &mut [u8], prev_row: &[u8], lim: usize, bpp: usize) {
    let istop = lim.saturating_sub(bpp);
    // head pixel: src0 = prev >> 1 (MSA_SRLI_B), src1 = row + src0
    let mut src0: V16 = [0; 16];
    let pfirst: [u8; 4] = load(prev_row, 0, lim);
    src0[..bpp].copy_from_slice(&pfirst[..bpp]);
    for b in src0.iter_mut() {
        *b >>= 1;
    }
    let mut src1: V16 = [0; 16];
    let rfirst: [u8; 4] = load(row, 0, lim);
    src1[..bpp].copy_from_slice(&rfirst[..bpp]);
    src1 = add_b(src1, src0);
    store(row, 0, lim, &src1[..bpp]);

    let blk = 4 * bpp;
    let mut i = 0;
    while i < istop {
        let at = bpp + i;
        let mut src2: V16 = load(prev_row, at, lim);
        let mut src6: V16 = load(row, at, lim);
        let src3 = sldi_b(src2, bpp);
        let src7 = sldi_b(src6, bpp);
        let src4 = sldi_b(src2, 2 * bpp);
        let src8 = sldi_b(src6, 2 * bpp);
        let src5 = sldi_b(src2, 3 * bpp);
        let src9 = sldi_b(src6, 3 * bpp);
        src2 = ave_u_b(src2, src1);
        src6 = add_b(src6, src2);
        let src3 = ave_u_b(src3, src6);
        let src7 = add_b(src7, src3);
        let src4 = ave_u_b(src4, src7);
        let src8 = add_b(src8, src4);
        let src5 = ave_u_b(src5, src8);
        let src9 = add_b(src9, src5);
        src1 = src9;
        let mut out = [0u8; 16];
        for (k, s) in [src6, src7, src8, src9].iter().enumerate() {
            out[k * bpp..(k + 1) * bpp].copy_from_slice(&s[..bpp]);
        }
        store(row, at, lim, &out[..blk]);
        i += blk;
    }
}

// C: filter_msa_intrinsics.c:png_read_filter_row_avg4_msa
pub fn png_read_filter_row_avg4_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    avg_msa(row, prev_row, lim, 4);
}

// C: filter_msa_intrinsics.c:png_read_filter_row_avg3_msa
pub fn png_read_filter_row_avg3_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    avg_msa(row, prev_row, lim, 3);
}

/// CMP_AND_SELECT on 8 halfword lanes (only the first `bpp` of each pixel vector are live):
/// `out0 += (pc < min(pa, pb) ? c : (pb < pa ? b : a))`, with pa = |b-c|, pb = |a-c|, pc = |pa'+pb'|.
fn paeth_select(a: V16, b: V16, c: V16, d: V16) -> V16 {
    let mut o = d;
    for l in 0..8 {
        // ILVR_B2_SH: lane l pairs (c_l, b_l) and (c_l, a_l); HSUB_UB2_SH: odd - even byte = b - c, a - c
        let pa_s = i16::from(b[l]) - i16::from(c[l]);
        let pb_s = i16::from(a[l]) - i16::from(c[l]);
        let pc_s = pa_s + pb_s;
        // ADD_ABS_H3_SH
        let (mut pa, pb, pc) = (
            pa_s.unsigned_abs(),
            pb_s.unsigned_abs(),
            pc_s.unsigned_abs(),
        );
        let mut pick = a[l];
        // _sel_h0 = clt_u_h(inp1, inp0): pb < pa
        if pb < pa {
            pa = pb;
            pick = b[l];
        }
        // _sel_h1 = clt_u_h(inp2, inp0): pc < pa
        if pc < pa {
            pick = c[l];
        }
        o[l] = d[l].wrapping_add(pick);
    }
    o
}

/// The shared body of `paeth3`/`paeth4`.
fn paeth_msa(row: &mut [u8], prev_row: &[u8], lim: usize, bpp: usize) {
    // head: src1 = prev pixel + row pixel (Up filter for the first pixel)
    let mut src0: V16 = [0; 16];
    let rfirst: [u8; 4] = load(row, 0, lim);
    src0[..bpp].copy_from_slice(&rfirst[..bpp]);
    let mut src1: V16 = [0; 16];
    let pfirst: [u8; 4] = load(prev_row, 0, lim);
    src1[..bpp].copy_from_slice(&pfirst[..bpp]);
    src1 = add_b(src1, src0);
    store(row, 0, lim, &src1[..bpp]);

    let rp_end = lim.saturating_sub(bpp);
    let blk = 4 * bpp;
    let mut count = 0;
    while count < rp_end {
        let at = bpp + count;
        // src2: prev_nxt (b), src6: prev_row + count (c), src10: nxt (d)
        let src2: V16 = load(prev_row, at, lim);
        let src6: V16 = load(prev_row, count, lim);
        let src10: V16 = load(row, at, lim);
        let src3 = sldi_b(src2, bpp);
        let src7 = sldi_b(src6, bpp);
        let src11 = sldi_b(src10, bpp);
        let src4 = sldi_b(src2, 2 * bpp);
        let src8 = sldi_b(src6, 2 * bpp);
        let src12 = sldi_b(src10, 2 * bpp);
        let src5 = sldi_b(src2, 3 * bpp);
        let src9 = sldi_b(src6, 3 * bpp);
        let src13 = sldi_b(src10, 3 * bpp);
        let src10 = paeth_select(src1, src2, src6, src10);
        let src11 = paeth_select(src10, src3, src7, src11);
        let src12 = paeth_select(src11, src4, src8, src12);
        let src13 = paeth_select(src12, src5, src9, src13);
        src1 = src13;
        let mut out = [0u8; 16];
        for (k, s) in [src10, src11, src12, src13].iter().enumerate() {
            out[k * bpp..(k + 1) * bpp].copy_from_slice(&s[..bpp]);
        }
        store(row, at, lim, &out[..blk]);
        count += blk;
    }
}

// C: filter_msa_intrinsics.c:png_read_filter_row_paeth4_msa
pub fn png_read_filter_row_paeth4_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    paeth_msa(row, prev_row, lim, 4);
}

// C: filter_msa_intrinsics.c:png_read_filter_row_paeth3_msa
pub fn png_read_filter_row_paeth3_msa(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    paeth_msa(row, prev_row, lim, 3);
}

/// C: mips/mips_init.c:png_init_filter_functions_mips
///
/// MMI first (only if compiled: `PNG_MIPS_MMI_IMPLEMENTATION > 0`, never in this build, see `mmi.rs`), then MSA
/// (`PNG_MIPS_MSA_IMPLEMENTATION == 1`: `__mips_msa` and `__mips_isa_rev >= 5`, here `target_feature = "msa"`).
/// With `full-config` (`PNG_MIPS_MSA_API_SUPPORTED`) the `png.options` MIPS_MSA field must be `PNG_OPTION_ON`.
#[allow(dead_code, unused_variables)]
pub fn init_filter_functions_mips(table: &mut FilterTable, bpp: u32, options: u32) {
    super::mmi::init_filter_functions_mmi(table, bpp, options);

    if !cfg!(target_feature = "msa") {
        return;
    }
    #[cfg(feature = "full-config")]
    if super::option_value(options, PNG_MIPS_MSA) != PNG_OPTION_ON {
        return;
    }

    set(table, PNG_FILTER_VALUE_UP, png_read_filter_row_up_msa);

    if bpp == 3 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_msa);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_msa);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth3_msa,
        );
    } else if bpp == 4 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_msa);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_msa);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth4_msa,
        );
    }
}
