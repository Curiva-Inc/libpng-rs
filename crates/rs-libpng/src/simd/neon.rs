//! Port of arm/filter_neon_intrinsics.c (the intrinsics implementation; arm/filter_neon.S is a placeholder that
//! raises a build error in C, there is nothing to port) and arm/arm_init.c:png_init_filter_functions_neon.
//!
//! The C code reads and writes whole 16-byte (4-byte pixel) or 12-byte (3-byte pixel) blocks and so depends on
//! the row buffer padding. Here every block is loaded into / stored from a fixed-size local array (zero padded
//! at the end of the row, clamped to `rowbytes` on store), so the intrinsics only ever touch local memory and
//! no byte past `rowbytes` is written. The visible results are those of the C code.
use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;
use core::arch::aarch64::*;

/// 16-byte aligned scratch (`vld4_u32` / `vst4_lane_u32` take `uint32_t *`).
#[repr(align(16))]
struct A16<const N: usize>([u8; N]);

#[inline]
fn block32(src: &[u8], at: usize, lim: usize) -> A16<32> {
    let mut a = A16([0u8; 32]);
    a.0[..16].copy_from_slice(&load::<16>(src, at, lim));
    a
}

// C: filter_neon_intrinsics.c:png_read_filter_row_up_neon
pub fn png_read_filter_row_up_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    let mut i = 0;
    while i < n {
        let mut r: [u8; 16] = load(row, i, n);
        let p: [u8; 16] = load(prev_row, i, n);
        // SAFETY: r and p are 16-byte arrays, vld1q_u8/vst1q_u8 access exactly 16 bytes and need no alignment.
        unsafe {
            let q = vaddq_u8(vld1q_u8(r.as_ptr()), vld1q_u8(p.as_ptr()));
            vst1q_u8(r.as_mut_ptr(), q);
        }
        store(row, i, n, &r);
        i += 16;
    }
}

// C: filter_neon_intrinsics.c:png_read_filter_row_sub3_neon
pub fn png_read_filter_row_sub3_neon(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: vdup_n_u8 has no memory access.
    let mut d3 = unsafe { vdup_n_u8(0) };
    let mut i = 0;
    while i < n {
        let r: [u8; 16] = load(row, i, n);
        let mut o = [0u8; 8];
        let mut out = [0u8; 12];
        // SAFETY: r is a 16-byte array (vld1q_u8 reads 16 bytes); o is an 8-byte array (vst1_u8 writes 8 bytes).
        unsafe {
            let vtmp = vld1q_u8(r.as_ptr());
            let (v0, v1) = (vget_low_u8(vtmp), vget_high_u8(vtmp));
            let vtmp1 = vext_u8::<3>(v0, v1);
            let d0 = vadd_u8(d3, v0);
            let vtmp2 = vext_u8::<6>(v0, v1);
            let d1 = vadd_u8(d0, vtmp1);
            let vtmp1 = vext_u8::<1>(v1, v1);
            let d2 = vadd_u8(d1, vtmp2);
            d3 = vadd_u8(d2, vtmp1);
            for (k, d) in [d0, d1, d2, d3].into_iter().enumerate() {
                vst1_u8(o.as_mut_ptr(), d);
                out[3 * k..3 * k + 3].copy_from_slice(&o[..3]);
            }
        }
        store(row, i, n, &out);
        i += 12;
    }
}

// C: filter_neon_intrinsics.c:png_read_filter_row_sub4_neon
pub fn png_read_filter_row_sub4_neon(row_info: &RowInfo, row: &mut [u8], _prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: vdup_n_u8 has no memory access.
    let mut d3 = unsafe { vdup_n_u8(0) };
    let mut i = 0;
    while i < n {
        let r = block32(row, i, n);
        let mut o = A16([0u8; 32]);
        // SAFETY: r/o are 16-byte aligned 32-byte arrays: vld4_u32 reads 32 bytes, vst4_lane_u32 writes 16 bytes,
        // both at the (u32-aligned) start of the array.
        unsafe {
            let t = vld4_u32(r.0.as_ptr() as *const u32);
            let d0 = vadd_u8(d3, vreinterpret_u8_u32(t.0));
            let d1 = vadd_u8(d0, vreinterpret_u8_u32(t.1));
            let d2 = vadd_u8(d1, vreinterpret_u8_u32(t.2));
            d3 = vadd_u8(d2, vreinterpret_u8_u32(t.3));
            let dv = uint32x2x4_t(
                vreinterpret_u32_u8(d0),
                vreinterpret_u32_u8(d1),
                vreinterpret_u32_u8(d2),
                vreinterpret_u32_u8(d3),
            );
            vst4_lane_u32::<0>(o.0.as_mut_ptr() as *mut u32, dv);
        }
        store(row, i, n, &o.0[..16]);
        i += 16;
    }
}

// C: filter_neon_intrinsics.c:png_read_filter_row_avg3_neon
pub fn png_read_filter_row_avg3_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: vdup_n_u8 has no memory access.
    let mut d3 = unsafe { vdup_n_u8(0) };
    let mut i = 0;
    while i < n {
        let r: [u8; 16] = load(row, i, n);
        let p: [u8; 16] = load(prev_row, i, n);
        let mut o = [0u8; 8];
        let mut out = [0u8; 12];
        // SAFETY: r, p are 16-byte arrays; o is an 8-byte array (vst1_u8 writes 8 bytes).
        unsafe {
            let vtmp = vld1q_u8(r.as_ptr());
            let (r0, r1) = (vget_low_u8(vtmp), vget_high_u8(vtmp));
            let vtmp = vld1q_u8(p.as_ptr());
            let (p0, p1) = (vget_low_u8(vtmp), vget_high_u8(vtmp));

            let vtmp1 = vext_u8::<3>(r0, r1);
            let mut d0 = vhadd_u8(d3, p0);
            d0 = vadd_u8(d0, r0);

            let vtmp2 = vext_u8::<3>(p0, p1);
            let vtmp3 = vext_u8::<6>(r0, r1);
            let mut d1 = vhadd_u8(d0, vtmp2);
            d1 = vadd_u8(d1, vtmp1);

            let vtmp2 = vext_u8::<6>(p0, p1);
            let vtmp1 = vext_u8::<1>(r1, r1);

            let mut d2 = vhadd_u8(d1, vtmp2);
            d2 = vadd_u8(d2, vtmp3);

            let vtmp2 = vext_u8::<1>(p1, p1);

            d3 = vhadd_u8(d2, vtmp2);
            d3 = vadd_u8(d3, vtmp1);

            for (k, d) in [d0, d1, d2, d3].into_iter().enumerate() {
                vst1_u8(o.as_mut_ptr(), d);
                out[3 * k..3 * k + 3].copy_from_slice(&o[..3]);
            }
        }
        store(row, i, n, &out);
        i += 12;
    }
}

// C: filter_neon_intrinsics.c:png_read_filter_row_avg4_neon
pub fn png_read_filter_row_avg4_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: vdup_n_u8 has no memory access.
    let mut d3 = unsafe { vdup_n_u8(0) };
    let mut i = 0;
    while i < n {
        let r = block32(row, i, n);
        let p = block32(prev_row, i, n);
        let mut o = A16([0u8; 32]);
        // SAFETY: as in sub4: 16-byte aligned 32-byte arrays for vld4_u32 / vst4_lane_u32.
        unsafe {
            let vr = vld4_u32(r.0.as_ptr() as *const u32);
            let vp = vld4_u32(p.0.as_ptr() as *const u32);
            let (r0, r1, r2, r3) = (
                vreinterpret_u8_u32(vr.0),
                vreinterpret_u8_u32(vr.1),
                vreinterpret_u8_u32(vr.2),
                vreinterpret_u8_u32(vr.3),
            );
            let (p0, p1, p2, p3) = (
                vreinterpret_u8_u32(vp.0),
                vreinterpret_u8_u32(vp.1),
                vreinterpret_u8_u32(vp.2),
                vreinterpret_u8_u32(vp.3),
            );
            let d0 = vadd_u8(vhadd_u8(d3, p0), r0);
            let d1 = vadd_u8(vhadd_u8(d0, p1), r1);
            let d2 = vadd_u8(vhadd_u8(d1, p2), r2);
            d3 = vadd_u8(vhadd_u8(d2, p3), r3);
            let dv = uint32x2x4_t(
                vreinterpret_u32_u8(d0),
                vreinterpret_u32_u8(d1),
                vreinterpret_u32_u8(d2),
                vreinterpret_u32_u8(d3),
            );
            vst4_lane_u32::<0>(o.0.as_mut_ptr() as *mut u32, dv);
        }
        store(row, i, n, &o.0[..16]);
        i += 16;
    }
}

/// C: filter_neon_intrinsics.c:paeth (static)
///
/// # Safety
/// Pure register arithmetic (requires NEON, always present on aarch64).
#[inline]
unsafe fn paeth(a: uint8x8_t, b: uint8x8_t, c: uint8x8_t) -> uint8x8_t {
    let p1 = vaddl_u8(a, b); // a + b
    let pc = vaddl_u8(c, c); // c * 2
    let pa = vabdl_u8(b, c); // pa
    let pb = vabdl_u8(a, c); // pb
    let pc = vabdq_u16(p1, pc); // pc

    let p1 = vcleq_u16(pa, pb); // pa <= pb
    let pa = vcleq_u16(pa, pc); // pa <= pc
    let pb = vcleq_u16(pb, pc); // pb <= pc

    let p1 = vandq_u16(p1, pa); // pa <= pb && pa <= pc

    let d = vmovn_u16(pb);
    let e = vmovn_u16(p1);

    let d = vbsl_u8(d, b, c);
    vbsl_u8(e, a, d)
}

// C: filter_neon_intrinsics.c:png_read_filter_row_paeth3_neon
pub fn png_read_filter_row_paeth3_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: vdup_n_u8 has no memory access.
    let (mut d3, mut vlast) = unsafe { (vdup_n_u8(0), vdup_n_u8(0)) };
    let mut i = 0;
    while i < n {
        let r: [u8; 16] = load(row, i, n);
        let p: [u8; 16] = load(prev_row, i, n);
        let mut o = [0u8; 8];
        let mut out = [0u8; 12];
        // SAFETY: r, p are 16-byte arrays; o is an 8-byte array (vst1_u8 writes 8 bytes).
        unsafe {
            let vtmp = vld1q_u8(r.as_ptr());
            let (r0, r1) = (vget_low_u8(vtmp), vget_high_u8(vtmp));
            let vtmp = vld1q_u8(p.as_ptr());
            let (p0, p1) = (vget_low_u8(vtmp), vget_high_u8(vtmp));

            let mut d0 = paeth(d3, p0, vlast);
            d0 = vadd_u8(d0, r0);

            let vtmp1 = vext_u8::<3>(r0, r1);
            let vtmp2 = vext_u8::<3>(p0, p1);
            let mut d1 = paeth(d0, vtmp2, p0);
            d1 = vadd_u8(d1, vtmp1);

            let vtmp1 = vext_u8::<6>(r0, r1);
            let vtmp3 = vext_u8::<6>(p0, p1);
            let mut d2 = paeth(d1, vtmp3, vtmp2);
            d2 = vadd_u8(d2, vtmp1);

            let vtmp1 = vext_u8::<1>(r1, r1);
            let vtmp2 = vext_u8::<1>(p1, p1);

            d3 = paeth(d2, vtmp2, vtmp3);
            d3 = vadd_u8(d3, vtmp1);

            vlast = vtmp2;

            for (k, d) in [d0, d1, d2, d3].into_iter().enumerate() {
                vst1_u8(o.as_mut_ptr(), d);
                out[3 * k..3 * k + 3].copy_from_slice(&o[..3]);
            }
        }
        store(row, i, n, &out);
        i += 12;
    }
}

// C: filter_neon_intrinsics.c:png_read_filter_row_paeth4_neon
pub fn png_read_filter_row_paeth4_neon(row_info: &RowInfo, row: &mut [u8], prev_row: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: vdup_n_u8 has no memory access.
    let (mut d3, mut vlast) = unsafe { (vdup_n_u8(0), vdup_n_u8(0)) };
    let mut i = 0;
    while i < n {
        let r = block32(row, i, n);
        let p = block32(prev_row, i, n);
        let mut o = A16([0u8; 32]);
        // SAFETY: as in sub4: 16-byte aligned 32-byte arrays for vld4_u32 / vst4_lane_u32.
        unsafe {
            let vr = vld4_u32(r.0.as_ptr() as *const u32);
            let vp = vld4_u32(p.0.as_ptr() as *const u32);
            let (r0, r1, r2, r3) = (
                vreinterpret_u8_u32(vr.0),
                vreinterpret_u8_u32(vr.1),
                vreinterpret_u8_u32(vr.2),
                vreinterpret_u8_u32(vr.3),
            );
            let (p0, p1, p2, p3) = (
                vreinterpret_u8_u32(vp.0),
                vreinterpret_u8_u32(vp.1),
                vreinterpret_u8_u32(vp.2),
                vreinterpret_u8_u32(vp.3),
            );
            let d0 = vadd_u8(paeth(d3, p0, vlast), r0);
            let d1 = vadd_u8(paeth(d0, p1, p0), r1);
            let d2 = vadd_u8(paeth(d1, p2, p1), r2);
            d3 = vadd_u8(paeth(d2, p3, p2), r3);

            vlast = p3;

            let dv = uint32x2x4_t(
                vreinterpret_u32_u8(d0),
                vreinterpret_u32_u8(d1),
                vreinterpret_u32_u8(d2),
                vreinterpret_u32_u8(d3),
            );
            vst4_lane_u32::<0>(o.0.as_mut_ptr() as *mut u32, dv);
        }
        store(row, i, n, &o.0[..16]);
        i += 16;
    }
}

/// C: arm/arm_init.c:png_init_filter_functions_neon
///
/// Default configuration (`PNG_ARM_NEON_OPT 2`, no `PNG_ARM_NEON_API_SUPPORTED`, no
/// `PNG_ARM_NEON_CHECK_SUPPORTED`): the `switch` is compiled out and NEON is used unconditionally. With
/// `full-config` (`PNG_ARM_NEON_API_SUPPORTED`, still no CHECK) only `PNG_OPTION_ON` selects NEON; UNSET, OFF
/// and INVALID take the `default: return`.
#[allow(unused_variables)]
pub fn init_filter_functions_neon(table: &mut FilterTable, bpp: u32, options: u32) {
    #[cfg(feature = "full-config")]
    if super::option_value(options, PNG_ARM_NEON) != PNG_OPTION_ON {
        return;
    }

    set(table, PNG_FILTER_VALUE_UP, png_read_filter_row_up_neon);

    if bpp == 3 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_neon);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_neon);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth3_neon,
        );
    } else if bpp == 4 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_neon);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_neon);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth4_neon,
        );
    }
}
