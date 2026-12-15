//! Port of intel/filter_sse2_intrinsics.c and intel/intel_init.c.
//!
//! Functions in this file look at most 3 pixels (a,b,c) to predict the 4th (d), positioned like this:
//! ```text
//!    prev:  c b
//!    row:   a d
//! ```
//! The C `load4`/`store4`/`load3`/`store3` become bounds-checked copies through 4-byte arrays; the C code
//! reads (3-byte pixels: `load4`) and, for the 4-byte functions on a ragged row end, writes up to 3 bytes past
//! `rowbytes`; those bytes are neither read as data nor written here (only the clamped part is).
//!
//! `PNG_INTEL_SSE_IMPLEMENTATION`: this port always implements level 1 (SSE2: `abs_i16` via compare/xor/sub and
//! `if_then_else` via and/andnot/or; the SSSE3/SSE4.1 variants of those two helpers compute the same values).
#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

use super::{clamp_len, load, set, store, FilterTable};
use crate::consts::*;
use crate::types::*;

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn load4(p: &[u8], at: usize, lim: usize) -> __m128i {
    _mm_cvtsi32_si128(i32::from_ne_bytes(load::<4>(p, at, lim)))
}

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn store4(p: &mut [u8], at: usize, lim: usize, v: __m128i) {
    store(p, at, lim, &_mm_cvtsi128_si32(v).to_ne_bytes());
}

/// `load3`: three bytes, the fourth lane zero.
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn load3(p: &[u8], at: usize, lim: usize) -> __m128i {
    let mut b = load::<4>(p, at, lim.min(at.saturating_add(3)));
    b[3] = 0;
    _mm_cvtsi32_si128(i32::from_ne_bytes(b))
}

#[inline]
#[target_feature(enable = "sse2")]
unsafe fn store3(p: &mut [u8], at: usize, lim: usize, v: __m128i) {
    store(p, at, lim, &_mm_cvtsi128_si32(v).to_ne_bytes()[..3]);
}

#[target_feature(enable = "sse2")]
unsafe fn sub3_impl(n: usize, row: &mut [u8]) {
    // The Sub filter predicts each pixel as the previous pixel, a.
    // There is no pixel to the left of the first pixel.  It's encoded directly.
    // That works with our main loop if we just say that left pixel was zero.
    let mut rb = n;
    let mut pos = 0;
    let mut d = _mm_setzero_si128();
    while rb >= 4 {
        let a = d;
        d = load4(row, pos, n);
        d = _mm_add_epi8(d, a);
        store3(row, pos, n, d);
        pos += 3;
        rb -= 3;
    }
    if rb > 0 {
        let a = d;
        d = load3(row, pos, n);
        d = _mm_add_epi8(d, a);
        store3(row, pos, n, d);
    }
}

// C: filter_sse2_intrinsics.c:png_read_filter_row_sub3_sse2
pub fn png_read_filter_row_sub3_sse2(row_info: &RowInfo, row: &mut [u8], _prev: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: SSE2 is part of the x86_64 baseline; on x86 `init_filter_functions_sse2` only installs this
    // function after `is_x86_feature_detected!("sse2")`.
    unsafe { sub3_impl(n, row) }
}

#[target_feature(enable = "sse2")]
unsafe fn sub4_impl(n: usize, row: &mut [u8]) {
    let mut rb = n + 4;
    let mut pos = 0;
    let mut d = _mm_setzero_si128();
    while rb > 4 {
        let a = d;
        d = load4(row, pos, n);
        d = _mm_add_epi8(d, a);
        store4(row, pos, n, d);
        pos += 4;
        rb -= 4;
    }
}

// C: filter_sse2_intrinsics.c:png_read_filter_row_sub4_sse2
pub fn png_read_filter_row_sub4_sse2(row_info: &RowInfo, row: &mut [u8], _prev: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: see png_read_filter_row_sub3_sse2.
    unsafe { sub4_impl(n, row) }
}

/// The truncating average of a and b (`_mm_avg_epu8` rounds up; subtract the rounding bit).
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn avg_trunc(a: __m128i, b: __m128i) -> __m128i {
    let avg = _mm_avg_epu8(a, b);
    _mm_sub_epi8(avg, _mm_and_si128(_mm_xor_si128(a, b), _mm_set1_epi8(1)))
}

#[target_feature(enable = "sse2")]
unsafe fn avg3_impl(n: usize, row: &mut [u8], prev: &[u8]) {
    // The Avg filter predicts each pixel as the (truncated) average of a and b.
    // There's no pixel to the left of the first pixel.  Luckily, it's
    // predicted to be half of the pixel above it.  So again, this works
    // perfectly with our loop if we make sure a starts at zero.
    let mut rb = n;
    let mut pos = 0;
    let mut d = _mm_setzero_si128();
    while rb >= 4 {
        let b = load4(prev, pos, n);
        let a = d;
        d = load4(row, pos, n);
        d = _mm_add_epi8(d, avg_trunc(a, b));
        store3(row, pos, n, d);
        pos += 3;
        rb -= 3;
    }
    if rb > 0 {
        let b = load3(prev, pos, n);
        let a = d;
        d = load3(row, pos, n);
        d = _mm_add_epi8(d, avg_trunc(a, b));
        store3(row, pos, n, d);
    }
}

// C: filter_sse2_intrinsics.c:png_read_filter_row_avg3_sse2
pub fn png_read_filter_row_avg3_sse2(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: see png_read_filter_row_sub3_sse2.
    unsafe { avg3_impl(n, row, prev) }
}

#[target_feature(enable = "sse2")]
unsafe fn avg4_impl(n: usize, row: &mut [u8], prev: &[u8]) {
    let mut rb = n + 4;
    let mut pos = 0;
    let mut d = _mm_setzero_si128();
    while rb > 4 {
        let b = load4(prev, pos, n);
        let a = d;
        d = load4(row, pos, n);
        d = _mm_add_epi8(d, avg_trunc(a, b));
        store4(row, pos, n, d);
        pos += 4;
        rb -= 4;
    }
}

// C: filter_sse2_intrinsics.c:png_read_filter_row_avg4_sse2
pub fn png_read_filter_row_avg4_sse2(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: see png_read_filter_row_sub3_sse2.
    unsafe { avg4_impl(n, row, prev) }
}

/// C: filter_sse2_intrinsics.c:abs_i16 (the PNG_INTEL_SSE_IMPLEMENTATION < 2 branch)
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn abs_i16(x: __m128i) -> __m128i {
    let is_negative = _mm_cmplt_epi16(x, _mm_setzero_si128());
    // Flip negative lanes.
    let x = _mm_xor_si128(x, is_negative);
    // +1 to negative lanes, else +0.
    _mm_sub_epi16(x, is_negative)
}

/// C: filter_sse2_intrinsics.c:if_then_else (the PNG_INTEL_SSE_IMPLEMENTATION < 3 branch): bytewise c ? t : e
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn if_then_else(c: __m128i, t: __m128i, e: __m128i) -> __m128i {
    _mm_or_si128(_mm_and_si128(c, t), _mm_andnot_si128(c, e))
}

/// The shared body of one Paeth pixel step (`c = b; b = prev; a = d; d = row`, then predict and add).
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn paeth_step(a: __m128i, b: __m128i, c: __m128i, d: __m128i) -> __m128i {
    // (p-a) == (a+b-c - a) == (b-c)
    let pa = _mm_sub_epi16(b, c);
    // (p-b) == (a+b-c - b) == (a-c)
    let pb = _mm_sub_epi16(a, c);
    // (p-c) == (a+b-c - c) == (a+b-c-c) == (b-c)+(a-c)
    let pc = _mm_add_epi16(pa, pb);

    let pa = abs_i16(pa); // |p-a|
    let pb = abs_i16(pb); // |p-b|
    let pc = abs_i16(pc); // |p-c|

    let smallest = _mm_min_epi16(pc, _mm_min_epi16(pa, pb));

    // Paeth breaks ties favoring a over b over c.
    let nearest = if_then_else(
        _mm_cmpeq_epi16(smallest, pa),
        a,
        if_then_else(_mm_cmpeq_epi16(smallest, pb), b, c),
    );

    // Note `_epi8`: we need addition to wrap modulo 255.
    _mm_add_epi8(d, nearest)
}

#[target_feature(enable = "sse2")]
unsafe fn paeth3_impl(n: usize, row: &mut [u8], prev: &[u8]) {
    // The first pixel has no left context, and so uses an Up filter, p = b.
    // This works naturally with our main loop's p = a+b-c if we force a and c
    // to zero.
    // Here we zero b and d, which become c and a respectively at the start of
    // the loop.
    let zero = _mm_setzero_si128();
    let (mut b, mut d) = (zero, zero);
    let mut rb = n;
    let mut pos = 0;
    while rb >= 4 {
        let c = b;
        b = _mm_unpacklo_epi8(load4(prev, pos, n), zero);
        let a = d;
        d = _mm_unpacklo_epi8(load4(row, pos, n), zero);
        d = paeth_step(a, b, c, d);
        store3(row, pos, n, _mm_packus_epi16(d, d));
        pos += 3;
        rb -= 3;
    }
    if rb > 0 {
        let c = b;
        b = _mm_unpacklo_epi8(load3(prev, pos, n), zero);
        let a = d;
        d = _mm_unpacklo_epi8(load3(row, pos, n), zero);
        d = paeth_step(a, b, c, d);
        store3(row, pos, n, _mm_packus_epi16(d, d));
    }
}

// C: filter_sse2_intrinsics.c:png_read_filter_row_paeth3_sse2
pub fn png_read_filter_row_paeth3_sse2(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: see png_read_filter_row_sub3_sse2.
    unsafe { paeth3_impl(n, row, prev) }
}

#[target_feature(enable = "sse2")]
unsafe fn paeth4_impl(n: usize, row: &mut [u8], prev: &[u8]) {
    let zero = _mm_setzero_si128();
    let (mut b, mut d) = (zero, zero);
    let mut rb = n + 4;
    let mut pos = 0;
    while rb > 4 {
        let c = b;
        b = _mm_unpacklo_epi8(load4(prev, pos, n), zero);
        let a = d;
        d = _mm_unpacklo_epi8(load4(row, pos, n), zero);
        d = paeth_step(a, b, c, d);
        store4(row, pos, n, _mm_packus_epi16(d, d));
        pos += 4;
        rb -= 4;
    }
}

// C: filter_sse2_intrinsics.c:png_read_filter_row_paeth4_sse2
pub fn png_read_filter_row_paeth4_sse2(row_info: &RowInfo, row: &mut [u8], prev: &[u8]) {
    let n = clamp_len(row_info, row);
    // SAFETY: see png_read_filter_row_sub3_sse2.
    unsafe { paeth4_impl(n, row, prev) }
}

/// C: intel/intel_init.c:png_init_filter_functions_sse2
///
/// No `PNG_FILTER_VALUE_UP` replacement: "The compiler should autovectorize".
pub fn init_filter_functions_sse2(table: &mut FilterTable, bpp: u32) {
    #[cfg(target_arch = "x86")]
    if !is_x86_feature_detected!("sse2") {
        return;
    }
    if bpp == 3 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub3_sse2);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg3_sse2);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth3_sse2,
        );
    } else if bpp == 4 {
        set(table, PNG_FILTER_VALUE_SUB, png_read_filter_row_sub4_sse2);
        set(table, PNG_FILTER_VALUE_AVG, png_read_filter_row_avg4_sse2);
        set(
            table,
            PNG_FILTER_VALUE_PAETH,
            png_read_filter_row_paeth4_sse2,
        );
    }
}
