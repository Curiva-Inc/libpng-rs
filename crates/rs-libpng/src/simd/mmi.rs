//! Port of mips/filter_mmi_inline_assembly.c (Loongson MMI, 64-bit registers, inline assembly).
//!
//! NOT COMPILE-CHECKED AS ASSEMBLY: Rust has no stable MIPS inline assembly for the Loongson extension, so
//! this is a *lane model* of the assembly: the same loop structure (8-byte strips for `up`, 12-byte blocks of
//! four 3-byte pixels, one 4-byte pixel per iteration for the 4-byte functions; each loop is a do-while whose
//! over-run past `rowbytes` is clamped here) and the same per-lane operations (`paddb` wrapping add, `pavgb`
//! minus `(a ^ b) & 1` = truncating average, `pasubub`/`psubh`/`pcmpgth`/`pminsh`/`pandn` Paeth selection on
//! halfword lanes). Compiled and tested on every target. Like C (`PNG_MIPS_MMI_OPT` is 0 unless `PNG_MIPS_MMI`
//! is defined and `__mips_loongson_mmi` is set) it is not selected by default.
use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;

/// `PNG_MIPS_MMI_OPT`: 0 by default (needs `-DPNG_MIPS_MMI` and a Loongson MMI target).
pub const MIPS_MMI_OPT: u32 = 0;

// C: filter_mmi_inline_assembly.c:png_read_filter_row_up_mmi
pub fn png_read_filter_row_up_mmi(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let istop = clamp_len(row_info, row);
    let mut pos = 0;
    while pos < istop {
        let r: [u8; 8] = load(row, pos, istop);
        let p: [u8; 8] = load(prev_row, pos, istop);
        let mut o = [0u8; 8];
        for l in 0..8 {
            o[l] = r[l].wrapping_add(p[l]); // paddb
        }
        store(row, pos, istop, &o);
        pos += 8;
    }
}

/// Sub for `bpp` 3 or 4 in the 12-byte (3) / 4-byte (4) loop structure: `dest` carries the previous pixel.
fn sub_mmi(row: &mut [u8], istop: usize, bpp: usize) {
    let blk = if bpp == 3 { 12 } else { 4 };
    let mut dest = [0u8; 4];
    let mut pos = 0;
    while pos < istop {
        for k in 0..blk / bpp {
            let at = pos + k * bpp;
            let rp: [u8; 4] = load(row, at, istop);
            let mut o = [0u8; 4];
            for l in 0..bpp {
                o[l] = dest[l].wrapping_add(rp[l]); // paddb
            }
            dest = o;
            store(row, at, istop, &o[..bpp]);
        }
        pos += blk;
    }
}

// C: filter_mmi_inline_assembly.c:png_read_filter_row_sub3_mmi
pub fn png_read_filter_row_sub3_mmi(row_info: &RowInfo, row: &mut [u8], _prev: &[u8]) {
    let istop = clamp_len(row_info, row);
    sub_mmi(row, istop, 3);
}

// C: filter_mmi_inline_assembly.c:png_read_filter_row_sub4_mmi
pub fn png_read_filter_row_sub4_mmi(row_info: &RowInfo, row: &mut [u8], _prev: &[u8]) {
    // The assembly adds pixel j to pixel j + 1 starting at row + 0 (`lwc1 pp, 0(row); lwc1 rp, 4(row)`) and
    // runs ceil(rowbytes / 4) iterations: the last one lies entirely past the row and is dropped here.
    let istop = clamp_len(row_info, row);
    let mut pos = 4;
    while pos < istop {
        let a: [u8; 4] = load(row, pos - 4, istop);
        let r: [u8; 4] = load(row, pos, istop);
        let mut o = [0u8; 4];
        for l in 0..4 {
            o[l] = r[l].wrapping_add(a[l]);
        }
        store(row, pos, istop, &o);
        pos += 4;
    }
}

/// `pavgb` then `psubb ... & 1`: the truncating average.
#[inline]
fn avg_trunc(a: u8, b: u8) -> u8 {
    let avg = ((u16::from(a) + u16::from(b) + 1) >> 1) as u8;
    avg.wrapping_sub((a ^ b) & 1)
}

fn avg_mmi(row: &mut [u8], prev: &[u8], istop: usize, bpp: usize) {
    let blk = if bpp == 3 { 12 } else { 4 };
    let mut dest = [0u8; 4];
    let mut pos = 0;
    while pos < istop {
        for k in 0..blk / bpp {
            let at = pos + k * bpp;
            let rp: [u8; 4] = load(row, at, istop);
            let pp: [u8; 4] = load(prev, at, istop);
            let mut o = [0u8; 4];
            for l in 0..bpp {
                o[l] = rp[l].wrapping_add(avg_trunc(pp[l], dest[l]));
            }
            dest = o;
            store(row, at, istop, &o[..bpp]);
        }
        pos += blk;
    }
}

// C: filter_mmi_inline_assembly.c:png_read_filter_row_avg3_mmi
pub fn png_read_filter_row_avg3_mmi(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let istop = clamp_len(row_info, row);
    avg_mmi(row, prev, istop, 3);
}

// C: filter_mmi_inline_assembly.c:png_read_filter_row_avg4_mmi
pub fn png_read_filter_row_avg4_mmi(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let istop = clamp_len(row_info, row);
    avg_mmi(row, prev, istop, 4);
}

/// One Paeth pixel step of the assembly on halfword lanes. `a` and `c` are the carried left / upper-left
/// pixels (halfwords), `pp`/`rp` the raw prev/row bytes of the pixel.
fn paeth_pixel(
    a: &mut [i16; 4],
    c: &mut [i16; 4],
    pp: [u8; 4],
    rp: [u8; 4],
    bpp: usize,
) -> [u8; 4] {
    let mut out = [0u8; 4];
    let mut b = [0i16; 4];
    for l in 0..bpp {
        b[l] = i16::from(pp[l]);
        // pasubub pa, pp, packushb(c); pasubub pb, packushb(a), packushb(c): byte absolute differences
        let pa = (b[l] - c[l]).abs();
        let pb = (a[l] - c[l]).abs();
        // pc = |(b - c) + (a - c)| (psubh, paddh, pcmpgth/xor/psubh)
        let pc = ((b[l] - c[l]) + (a[l] - c[l])).abs();
        // pcmpgth ftmp0 = pa > pb: a = pb < pa ? b : a
        let mut pick = a[l];
        let mut pmin = pa;
        if pa > pb {
            pick = b[l];
            pmin = pb; // pminsh
        }
        // pcmpgth ftmp0 = pmin > pc: a = pc < pmin ? c : a
        if pmin > pc {
            pick = c[l];
        }
        // paddb a, a, d; packushb d, a, a
        let d = (pick as u8).wrapping_add(rp[l]);
        out[l] = d;
        a[l] = i16::from(d); // the next pixel's "a" is this result (punpcklbh via packushb d)
    }
    // c = punpcklbh(pp) : the next pixel's c is this pixel's b
    for l in 0..bpp {
        c[l] = b[l];
    }
    out
}

fn paeth_mmi(row: &mut [u8], prev: &[u8], istop: usize, bpp: usize) {
    let blk = if bpp == 3 { 12 } else { 4 };
    let (mut a, mut c) = ([0i16; 4], [0i16; 4]); // a = c = 0: the first pixel uses an Up filter
    let mut pos = 0;
    while pos < istop {
        for k in 0..blk / bpp {
            let at = pos + k * bpp;
            let rp: [u8; 4] = load(row, at, istop);
            let pp: [u8; 4] = load(prev, at, istop);
            let o = paeth_pixel(&mut a, &mut c, pp, rp, bpp);
            store(row, at, istop, &o[..bpp]);
        }
        pos += blk;
    }
}

// C: filter_mmi_inline_assembly.c:png_read_filter_row_paeth3_mmi
pub fn png_read_filter_row_paeth3_mmi(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let istop = clamp_len(row_info, row);
    paeth_mmi(row, prev, istop, 3);
}

// C: filter_mmi_inline_assembly.c:png_read_filter_row_paeth4_mmi
pub fn png_read_filter_row_paeth4_mmi(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let istop = clamp_len(row_info, row);
    paeth_mmi(row, prev, istop, 4);
}

/// The MMI part of mips/mips_init.c:png_init_filter_functions_mips
/// (`PNG_MIPS_MMI_IMPLEMENTATION > 0`; with `full-config` / `PNG_MIPS_MMI_API_SUPPORTED` the option
/// `PNG_MIPS_MMI` must be `PNG_OPTION_ON`, otherwise the MSA init runs).
#[allow(dead_code, unused_variables)]
pub fn init_filter_functions_mmi(table: &mut FilterTable, bpp: u32, options: u32) {
    if MIPS_MMI_OPT == 0 {
        return;
    }
    #[cfg(feature = "full-config")]
    if super::option_value(options, PNG_MIPS_MMI) != PNG_OPTION_ON {
        return;
    }
    set(table, PNG_FILTER_VALUE_UP, png_read_filter_row_up_mmi);
    if bpp == 3 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_mmi);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_mmi);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth3_mmi,
        );
    } else if bpp == 4 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_mmi);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_mmi);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth4_mmi,
        );
    }
}
