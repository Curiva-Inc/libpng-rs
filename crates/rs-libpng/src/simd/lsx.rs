//! Port of loongarch/filter_lsx_intrinsics.c and loongarch/loongarch_lsx_init.c (LoongArch LSX, 128-bit).
//!
//! NOT COMPILE-CHECKED WITH THE REAL INTRINSICS: `core::arch::loongarch64` (LSX) is nightly-only. This is a
//! *lane model*: the control flow (64/32/16/8-byte `up` strips, 3/4-byte pixel loops, scalar tails) is the C
//! one; an LSX register is a `[u8; 16]`/`[u8; 4]` lane array and each intrinsic is written as the per-lane
//! operation it performs (`vadd_b` = wrapping add, `vavg_bu` = truncating unsigned average, `vsrli_b` = >> 1,
//! `vhsubw_hu_bu` + `vadda_h` = |b - c| as 16-bit, `vslt_h`/`vbitsel_v` = compare/select). Compiled and tested on
//! every target, selected only on `loongarch64`.
use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;

/// `__lsx_vldrepl_w(p, 0)`: the four lanes that matter are the next four bytes.
#[inline]
fn vldrepl_w(src: &[u8], at: usize, lim: usize) -> [u8; 4] {
    load::<4>(src, at, lim)
}

#[inline]
fn vadd_b(a: [u8; 4], b: [u8; 4]) -> [u8; 4] {
    [
        a[0].wrapping_add(b[0]),
        a[1].wrapping_add(b[1]),
        a[2].wrapping_add(b[2]),
        a[3].wrapping_add(b[3]),
    ]
}

/// `__lsx_vavg_bu`: (a + b) >> 1 per lane (truncating; the rounding variant is `vavgr`).
#[inline]
fn vavg_bu(a: [u8; 4], b: [u8; 4]) -> [u8; 4] {
    let f = |x: u8, y: u8| ((u16::from(x) + u16::from(y)) >> 1) as u8;
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2]), f(a[3], b[3])]
}

/// `__lsx_vsrli_b(v, 1)`
#[inline]
fn vsrli_b1(a: [u8; 4]) -> [u8; 4] {
    [a[0] >> 1, a[1] >> 1, a[2] >> 1, a[3] >> 1]
}

/// LSX_ILVL_B_2 + LSX_HSUB_HU_BU_2 + `vadd_h` + LSX_ABS_B_3 + LSX_CMP_PICK_SMALLER on four lanes:
/// `out0 += pick(a, b, c)` where pa = |b - c|, pb = |a - c|, pc = |pa' + pb'| (signed 16-bit).
#[inline]
fn paeth_pick(a: [u8; 4], b: [u8; 4], c: [u8; 4], d: [u8; 4]) -> [u8; 4] {
    let mut out = d;
    for l in 0..4 {
        let pa_s = i16::from(b[l]) - i16::from(c[l]); // vhsubw_hu_bu(ilvl_b(b, c)) : b - c
        let pb_s = i16::from(a[l]) - i16::from(c[l]); // a - c
        let pc_s = pa_s.wrapping_add(pb_s); // vadd_h
        let (pa, pb, pc) = (
            pa_s.unsigned_abs(),
            pb_s.unsigned_abs(),
            pc_s.unsigned_abs(),
        ); // vadda_h
           // _cmph = vslt_h(in1, in0): pb < pa; _in0 = vmin_bu(in0, in1); _in3 = vbitsel_v(in3, in4, mask)
        let mut pick = if pb < pa { b[l] } else { a[l] };
        let min = pa.min(pb);
        // _cmph = vslt_h(in2, _in0): pc < min; _in3 = vbitsel_v(_in3, in5, mask)
        if pc < min {
            pick = c[l];
        }
        out[l] = d[l].wrapping_add(pick); // out0 = vadd_b(out0, _in3)
    }
    out
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_up_lsx
pub fn png_read_filter_row_up_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let mut n = clamp_len(row_info, row);
    let mut rp = 0usize;
    let mut pp = 0usize;
    // The strips of 64, 32, 16 and 8 bytes of the C code all perform the same per-byte `vadd_b`; they are kept
    // as the same cascade of strip sizes.
    for strip in [64usize, 32, 16, 8] {
        while n >= strip {
            for k in 0..strip {
                row[rp + k] = row[rp + k].wrapping_add(prev_row.get(pp + k).copied().unwrap_or(0));
            }
            rp += strip;
            pp += strip;
            n -= strip;
        }
    }
    // while (n--) { *rp = *rp + *pp++; rp++; }
    while n > 0 {
        row[rp] = row[rp].wrapping_add(prev_row.get(pp).copied().unwrap_or(0));
        rp += 1;
        pp += 1;
        n -= 1;
    }
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_sub3_lsx
pub fn png_read_filter_row_sub3_lsx(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let mut n = lim;
    let mut nxt = 0usize;

    let mut vec_0 = vldrepl_w(row, nxt, lim);
    nxt += 3;
    n = n.saturating_sub(3);

    while n >= 3 {
        let vec_1 = vadd_b(vldrepl_w(row, nxt, lim), vec_0);
        // vstelm_h (2 bytes) + vstelm_b lane 2
        store(row, nxt, lim, &vec_1[..3]);
        vec_0 = vec_1;
        nxt += 3;
        n -= 3;
    }

    // row = nxt - 3; while (n--) { *nxt = *nxt + *row++; nxt++; }
    let mut r = nxt.saturating_sub(3);
    while n > 0 {
        row[nxt] = row[nxt].wrapping_add(row[r]);
        r += 1;
        nxt += 1;
        n -= 1;
    }
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_sub4_lsx
pub fn png_read_filter_row_sub4_lsx(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let mut n = lim;
    let mut pos = 0usize;

    let mut vec_0 = vldrepl_w(row, pos, lim);
    pos += 4;
    n = n.saturating_sub(4);

    while n >= 4 {
        let vec_1 = vadd_b(vldrepl_w(row, pos, lim), vec_0);
        store(row, pos, lim, &vec_1);
        vec_0 = vec_1;
        pos += 4;
        n -= 4;
    }
    // C has no scalar tail here (rowbytes is a multiple of 4 for 4-byte pixels); a ragged tail is finished
    // with the same recurrence so that every length matches the scalar filter.
    let mut r = pos.saturating_sub(4);
    while n > 0 {
        row[pos] = row[pos].wrapping_add(row[r]);
        r += 1;
        pos += 1;
        n -= 1;
    }
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_avg3_lsx
pub fn png_read_filter_row_avg3_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let mut n = lim;
    let mut nxt = 0usize;
    let mut prev_nxt = 0usize;

    let vec_0 = vldrepl_w(row, nxt, lim);
    let mut vec_1 = vldrepl_w(prev_row, prev_nxt, lim);
    prev_nxt += 3;
    vec_1 = vsrli_b1(vec_1);
    vec_1 = vadd_b(vec_1, vec_0);
    store(row, nxt, lim, &vec_1[..3]);
    nxt += 3;
    n = n.saturating_sub(3);

    while n >= 3 {
        let vec_2 = vec_1;
        let vec_0 = vldrepl_w(row, nxt, lim);
        vec_1 = vldrepl_w(prev_row, prev_nxt, lim);
        prev_nxt += 3;

        vec_1 = vavg_bu(vec_1, vec_2);
        vec_1 = vadd_b(vec_1, vec_0);

        store(row, nxt, lim, &vec_1[..3]);
        nxt += 3;
        n -= 3;
    }

    // row = nxt - 3; while (n--) {...} single-lane tail
    let mut r = nxt.saturating_sub(3);
    while n > 0 {
        let a = row[r];
        r += 1;
        let x = row[nxt];
        let b = prev_row.get(prev_nxt).copied().unwrap_or(0);
        prev_nxt += 1;
        row[nxt] = x.wrapping_add(vavg_bu([b, 0, 0, 0], [a, 0, 0, 0])[0]);
        nxt += 1;
        n -= 1;
    }
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_avg4_lsx
pub fn png_read_filter_row_avg4_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let mut n = lim;
    let mut pos = 0usize;
    let mut prev_pos = 0usize;

    let vec_0 = vldrepl_w(row, pos, lim);
    let mut vec_1 = vldrepl_w(prev_row, prev_pos, lim);
    prev_pos += 4;
    vec_1 = vsrli_b1(vec_1);
    vec_1 = vadd_b(vec_1, vec_0);
    store(row, pos, lim, &vec_1);
    pos += 4;
    n = n.saturating_sub(4);

    while n >= 4 {
        let vec_2 = vec_1;
        let vec_0 = vldrepl_w(row, pos, lim);
        vec_1 = vldrepl_w(prev_row, prev_pos, lim);
        prev_pos += 4;

        vec_1 = vavg_bu(vec_1, vec_2);
        vec_1 = vadd_b(vec_1, vec_0);

        store(row, pos, lim, &vec_1);
        pos += 4;
        n -= 4;
    }
    let mut r = pos.saturating_sub(4);
    while n > 0 {
        let b = prev_row.get(prev_pos).copied().unwrap_or(0);
        prev_pos += 1;
        row[pos] = row[pos].wrapping_add(vavg_bu([b, 0, 0, 0], [row[r], 0, 0, 0])[0]);
        r += 1;
        pos += 1;
        n -= 1;
    }
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_paeth3_lsx
pub fn png_read_filter_row_paeth3_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let mut n = lim;
    let mut nxt = 0usize;
    let mut prev_nxt = 0usize;

    let vec_a = vldrepl_w(row, nxt, lim);
    let mut vec_b = vldrepl_w(prev_row, prev_nxt, lim);
    prev_nxt += 3;
    let mut vec_d = vadd_b(vec_a, vec_b);
    store(row, nxt, lim, &vec_d[..3]);
    nxt += 3;
    n = n.saturating_sub(3);

    while n >= 3 {
        let vec_a = vec_d;
        let vec_c = vec_b;
        vec_b = vldrepl_w(prev_row, prev_nxt, lim);
        prev_nxt += 3;
        vec_d = vldrepl_w(row, nxt, lim);

        vec_d = paeth_pick(vec_a, vec_b, vec_c, vec_d);

        store(row, nxt, lim, &vec_d[..3]);
        nxt += 3;
        n -= 3;
    }

    // prev_row = prev_nxt - 3; row = nxt - 3; while (n--) { single-lane Paeth }
    let mut pr = prev_nxt.saturating_sub(3);
    let mut r = nxt.saturating_sub(3);
    while n > 0 {
        let a = [row[r], 0, 0, 0];
        r += 1;
        let b = [prev_row.get(prev_nxt).copied().unwrap_or(0), 0, 0, 0];
        prev_nxt += 1;
        let c = [prev_row.get(pr).copied().unwrap_or(0), 0, 0, 0];
        pr += 1;
        let d = [row[nxt], 0, 0, 0];
        row[nxt] = paeth_pick(a, b, c, d)[0];
        nxt += 1;
        n -= 1;
    }
}

// C: filter_lsx_intrinsics.c:png_read_filter_row_paeth4_lsx
pub fn png_read_filter_row_paeth4_lsx(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let lim = clamp_len(row_info, row);
    let mut n = lim;
    let mut pos = 0usize;
    let mut prev_pos = 0usize;

    let vec_a = vldrepl_w(row, pos, lim);
    let mut vec_b = vldrepl_w(prev_row, prev_pos, lim);
    prev_pos += 4;
    let mut vec_d = vadd_b(vec_a, vec_b);
    store(row, pos, lim, &vec_d);
    pos += 4;
    n = n.saturating_sub(4);

    while n >= 4 {
        let vec_a = vec_d;
        let vec_c = vec_b;
        vec_b = vldrepl_w(prev_row, prev_pos, lim);
        prev_pos += 4;
        vec_d = vldrepl_w(row, pos, lim);

        vec_d = paeth_pick(vec_a, vec_b, vec_c, vec_d);

        store(row, pos, lim, &vec_d);
        pos += 4;
        n -= 4;
    }
    // ragged tail (not present in C for 4-byte pixels): same recurrence, one lane
    let mut pr = prev_pos.saturating_sub(4);
    let mut r = pos.saturating_sub(4);
    while n > 0 {
        let a = [row[r], 0, 0, 0];
        r += 1;
        let b = [prev_row.get(prev_pos).copied().unwrap_or(0), 0, 0, 0];
        prev_pos += 1;
        let c = [prev_row.get(pr).copied().unwrap_or(0), 0, 0, 0];
        pr += 1;
        let d = [row[pos], 0, 0, 0];
        row[pos] = paeth_pick(a, b, c, d)[0];
        pos += 1;
        n -= 1;
    }
}

/// `png_has_lsx`: `getauxval(AT_HWCAP) & LA_HWCAP_LSX` (read from `/proc/self/auxv`).
#[cfg(all(target_arch = "loongarch64", target_os = "linux"))]
fn png_has_lsx() -> bool {
    const AT_HWCAP: u64 = 16;
    const LA_HWCAP_LSX: u64 = 1 << 4;
    let Ok(data) = std::fs::read("/proc/self/auxv") else {
        return false;
    };
    data.chunks_exact(16).any(|e| {
        let key = u64::from_ne_bytes(e[..8].try_into().unwrap());
        let val = u64::from_ne_bytes(e[8..].try_into().unwrap());
        key == AT_HWCAP && (val & LA_HWCAP_LSX) != 0
    })
}

#[cfg(not(all(target_arch = "loongarch64", target_os = "linux")))]
fn png_has_lsx() -> bool {
    false
}

/// C: loongarch/loongarch_lsx_init.c:png_init_filter_functions_lsx
///
/// `PNG_LOONGARCH_LSX_OPT` is 1 iff `__loongarch_sx` (`target_feature = "lsx"`); the HWCAP check is run time.
#[allow(dead_code)]
pub fn init_filter_functions_lsx(table: &mut FilterTable, bpp: u32) {
    if !cfg!(target_feature = "lsx") {
        return;
    }
    if png_has_lsx() {
        set(table, PNG_FILTER_VALUE_UP, png_read_filter_row_up_lsx);
        if bpp == 3 {
            set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_lsx);
            set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_lsx);
            set(
                table,
                PNG_FILTER_VALUE_PAETH,
                png_read_filter_row_paeth3_lsx,
            );
        } else if bpp == 4 {
            set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_lsx);
            set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_lsx);
            set(
                table,
                PNG_FILTER_VALUE_PAETH,
                png_read_filter_row_paeth4_lsx,
            );
        }
    }
}
