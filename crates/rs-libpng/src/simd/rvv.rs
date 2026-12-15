//! Port of riscv/filter_rvv_intrinsics.c and riscv/riscv_init.c (RISC-V vector extension).
//!
//! NOT COMPILE-CHECKED ON RISC-V HARDWARE/INTRINSICS: `core::arch::riscv64` has no stable RVV intrinsics, so this
//! is a *lane model*: every `vuint8m1_t` of `vl = bpp` lanes is a `[u8; 4]` with `vl` live lanes, every
//! `vuint16m2_t` is a `[u16; 4]`, and each RVV operation of the C code is written out as the per-lane operation
//! it performs (`vaaddu` with `vxrm = 2` = truncating average, `vwsubu` = widening wrap-around subtract,
//! `vrsub`+`vminu` = absolute value, `vmerge` under mask = select). The module is compiled and tested on every
//! target; it is only *selected* on riscv (and then only with the unlike-C-default opt-in below).
use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;

/// `PNG_RISCV_RVV_OPT`: the C default is 0 (off); `-DPNG_RISCV_RVV_OPT=2` and `__riscv_v >= 1000000` are needed
/// to compile the code. Not enabled by default, like C.
pub const RISCV_RVV_OPT: u32 = 0;

/// `__riscv_vle8_v_u8m1(p, vl)` bounded to the row (the C reads/writes `vl = bpp` bytes unconditionally).
#[inline]
fn vle8(src: &[u8], at: usize, lim: usize) -> [u8; 4] {
    load::<4>(src, at, lim)
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_up_rvv
pub fn png_read_filter_row_up_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let len0 = clamp_len(row_info, row);
    // for (size_t vl; len > 0; len -= vl, row += vl, prev_row += vl): vl = min(len, VLMAX(e8m8)); the strip size
    // does not influence the result, a 256-byte strip is used (VLEN = 256 -> VLMAX(e8m8) = 256).
    let mut pos = 0;
    while pos < len0 {
        let vl = (len0 - pos).min(256);
        for k in pos..pos + vl {
            row[k] = row[k].wrapping_add(prev_row.get(k).copied().unwrap_or(0));
        }
        pos += vl;
    }
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_sub_rvv
fn png_read_filter_row_sub_rvv(len: usize, bpp: usize, row: &mut [u8]) {
    // a = *row
    let mut a = vle8(row, 0, len);
    let mut pos = bpp;
    while pos < len {
        // x = *row; a = a + x; *row = a
        let x = vle8(row, pos, len);
        for l in 0..bpp {
            a[l] = a[l].wrapping_add(x[l]);
        }
        store(row, pos, len, &a[..bpp]);
        pos += bpp;
    }
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_sub3_rvv
pub fn png_read_filter_row_sub3_rvv(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let len = clamp_len(row_info, row);
    png_read_filter_row_sub_rvv(len, 3, row);
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_sub4_rvv
pub fn png_read_filter_row_sub4_rvv(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let len = clamp_len(row_info, row);
    png_read_filter_row_sub_rvv(len, 4, row);
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_avg_rvv
fn png_read_filter_row_avg_rvv(len: usize, bpp: usize, row: &mut [u8], prev_row: &[u8]) {
    // first pixel
    let mut b = vle8(prev_row, 0, len);
    let x = vle8(row, 0, len);
    // b = b / 2; a = x + b
    let mut a = [0u8; 4];
    for l in 0..bpp {
        b[l] >>= 1;
        a[l] = b[l].wrapping_add(x[l]);
    }
    store(row, 0, len, &a[..bpp]);
    let mut pos = bpp;

    // remaining pixels
    while pos < len {
        let b = vle8(prev_row, pos, len);
        let x = vle8(row, pos, len);
        for l in 0..bpp {
            // a = (a + b) / 2, round to zero with vxrm = 2
            a[l] = ((u16::from(a[l]) + u16::from(b[l])) >> 1) as u8;
            // a += x
            a[l] = a[l].wrapping_add(x[l]);
        }
        store(row, pos, len, &a[..bpp]);
        pos += bpp;
    }
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_avg3_rvv
pub fn png_read_filter_row_avg3_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let len = clamp_len(row_info, row);
    png_read_filter_row_avg_rvv(len, 3, row, prev_row);
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_avg4_rvv
pub fn png_read_filter_row_avg4_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let len = clamp_len(row_info, row);
    png_read_filter_row_avg_rvv(len, 4, row, prev_row);
}

/// `vrsub_vx(p, 0)` + `vminu_vv(p, -p)`: |p| for a wrapped u16.
#[inline]
fn vabs16(p: u16) -> u16 {
    p.min(0u16.wrapping_sub(p))
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_paeth_rvv
fn png_read_filter_row_paeth_rvv(len: usize, bpp: usize, row: &mut [u8], prev: &[u8]) {
    // first pixel: a = *row; c = *prev; a += c; *row = a
    let mut a = vle8(row, 0, len);
    let mut c = vle8(prev, 0, len);
    for l in 0..bpp {
        a[l] = a[l].wrapping_add(c[l]);
    }
    store(row, 0, len, &a[..bpp]);
    let mut pos = bpp;

    // remaining pixels
    while pos < len {
        let b = vle8(prev, pos, len);
        let x = vle8(row, pos, len);
        for l in 0..bpp {
            // p = b - c and pc = a - c (widening unsigned subtract, wraps modulo 2^16)
            let p = u16::from(b[l]).wrapping_sub(u16::from(c[l]));
            let pc0 = u16::from(a[l]).wrapping_sub(u16::from(c[l]));
            // pa = |p|, pb = |pc|, pc = |p + pc|
            let mut pa = vabs16(p);
            let pb = vabs16(pc0);
            let pc = vabs16(p.wrapping_add(pc0));
            // if (pb < pa) { pa = pb; a = b; }
            if pb < pa {
                pa = pb;
                a[l] = b[l];
            }
            // if (pc < pa) a = c;
            if pc < pa {
                a[l] = c[l];
            }
            // a = result + x
            a[l] = a[l].wrapping_add(x[l]);
        }
        store(row, pos, len, &a[..bpp]);
        pos += bpp;
        // c = b for next iteration
        c = b;
    }
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_paeth3_rvv
pub fn png_read_filter_row_paeth3_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let len = clamp_len(row_info, row);
    png_read_filter_row_paeth_rvv(len, 3, row, prev_row);
}

// C: filter_rvv_intrinsics.c:png_read_filter_row_paeth4_rvv
pub fn png_read_filter_row_paeth4_rvv(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let len = clamp_len(row_info, row);
    png_read_filter_row_paeth_rvv(len, 4, row, prev_row);
}

/// C: riscv/riscv_init.c:png_init_filter_functions_rvv
///
/// Only called when the C configuration would compile the RVV code (`PNG_RISCV_RVV_OPT > 0` and
/// `__riscv_v >= 1000000`); here: `RISCV_RVV_OPT > 0` and `target_feature = "v"`.
#[allow(dead_code)]
pub fn init_filter_functions_rvv(table: &mut FilterTable, bpp: u32) {
    if RISCV_RVV_OPT == 0 || !cfg!(target_feature = "v") {
        return;
    }
    set(table, PNG_FILTER_VALUE_UP, png_read_filter_row_up_rvv);

    if bpp == 3 {
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_rvv);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth3_rvv,
        );
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_rvv);
    } else if bpp == 4 {
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_rvv);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth4_rvv,
        );
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_rvv);
    }
}
