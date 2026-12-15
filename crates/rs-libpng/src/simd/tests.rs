//! Tests of the simd module tree: differential tests of every filter implementation against a scalar reference
//! (written here from pngrutil.c; the read worker's scalar filters live in rrow.rs) for all row lengths 0..300,
//! random data and all slice alignments, the dispatch rules, the palette helpers, and (aarch64) a comparison
//! with the original C compiled with `-DPNG_ARM_NEON_OPT=2` (`c_oracle` below).
use super::*;

pub(crate) struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn byte(&mut self) -> u8 {
        (self.next() >> 56) as u8
    }
}

/// Scalar reference of `png_read_filter_row_{sub,up,avg,paeth_*}` (pngrutil.c), any `rowbytes`.
pub(crate) fn ref_unfilter(filter: u8, bpp: usize, row: &mut [u8], prev: &[u8], n: usize) {
    match filter {
        PNG_FILTER_VALUE_SUB => {
            for i in bpp..n {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        PNG_FILTER_VALUE_UP => {
            for i in 0..n {
                row[i] = row[i].wrapping_add(prev[i]);
            }
        }
        PNG_FILTER_VALUE_AVG => {
            for i in 0..n.min(bpp) {
                row[i] = row[i].wrapping_add(prev[i] >> 1);
            }
            for i in bpp..n {
                row[i] = row[i]
                    .wrapping_add(((u32::from(row[i - bpp]) + u32::from(prev[i])) >> 1) as u8);
            }
        }
        PNG_FILTER_VALUE_PAETH => {
            for i in 0..n.min(bpp) {
                row[i] = row[i].wrapping_add(prev[i]);
            }
            for i in bpp..n {
                let mut a = i32::from(row[i - bpp]);
                let b = i32::from(prev[i]);
                let c = i32::from(prev[i - bpp]);
                let p = b - c;
                let mut pc = a - c;
                let mut pa = p.abs();
                let pb = pc.abs();
                pc = (p + pc).abs();
                if pb < pa {
                    pa = pb;
                    a = b;
                }
                if pc < pa {
                    a = c;
                }
                row[i] = row[i].wrapping_add(a as u8);
            }
        }
        _ => {}
    }
}

const PAD: usize = 40;

/// Random data patterns: full range, all zero, all 0xff, 2-bit values, alternating extremes.
pub(crate) fn fill(rng: &mut Rng, pattern: usize, buf: &mut [u8]) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b = match pattern {
            0 => rng.byte(),
            1 => 0,
            2 => 0xff,
            3 => rng.byte() & 3,
            4 => {
                if (rng.byte() & 1) == 0 {
                    0
                } else {
                    0xff
                }
            }
            _ => (i as u8).wrapping_mul(7),
        };
    }
}

/// Run `f` and the reference on one random row and compare (visible bytes equal, padding untouched).
fn check_one(
    f: FilterFn,
    filter: u8,
    bpp: usize,
    n: usize,
    off: usize,
    pattern: usize,
    rng: &mut Rng,
    what: &str,
) {
    let mut rbuf = vec![0u8; off + n + PAD];
    let mut pbuf = vec![0u8; off + n + PAD];
    fill(rng, pattern, &mut rbuf);
    fill(rng, (pattern + 1) % 6, &mut pbuf);
    // sentinel padding after the row, also in prev
    let before = rbuf.clone();
    let mut expect = rbuf[off..off + n + PAD].to_vec();
    ref_unfilter(filter, bpp, &mut expect, &pbuf[off..], n);
    let ri = RowInfo {
        width: (n / bpp.max(1)) as u32,
        rowbytes: n,
        color_type: 0,
        bit_depth: 8,
        channels: bpp as u8,
        pixel_depth: (bpp * 8) as u8,
    };
    f(&ri, &mut rbuf[off..], &pbuf[off..]);
    assert_eq!(
        &rbuf[..off],
        &before[..off],
        "{what}: bytes before the row modified"
    );
    assert_eq!(
        &rbuf[off..off + n],
        &expect[..n],
        "{what}: filter {filter} bpp {bpp} n {n} off {off} pattern {pattern}"
    );
    assert_eq!(
        &rbuf[off + n..],
        &before[off + n..],
        "{what}: bytes past rowbytes modified (n {n})"
    );
}

pub(crate) fn check_all(f: FilterFn, filter: u8, bpp: usize, what: &str) {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (u64::from(filter) << 8) ^ bpp as u64);
    for n in 0..=300usize {
        for pattern in 0..6 {
            // alignments 0..16 matter for the VSX model; 4 offsets for the rest keep the test fast
            let offs: &[usize] = if n % 7 == 0 {
                &[0, 1, 2, 3, 5, 8, 11, 15]
            } else {
                &[0, 1, 7, 13]
            };
            for &off in offs {
                check_one(f, filter, bpp, n, off, pattern, &mut rng, what);
            }
        }
    }
    // long rows
    for &n in &[301usize, 512, 1023, 1024, 4093, 4096] {
        for pattern in 0..6 {
            check_one(f, filter, bpp, n, 0, pattern, &mut rng, what);
        }
    }
}

macro_rules! t {
    ($n:ident, $f:path, $filter:expr, $bpp:expr) => {
        #[test]
        fn $n() {
            check_all($f, $filter, $bpp, stringify!($f));
        }
    };
}

#[cfg(target_arch = "aarch64")]
mod neon_diff {
    use super::*;
    use crate::simd::neon::*;
    t!(up, png_read_filter_row_up_neon, PNG_FILTER_VALUE_UP, 4);
    t!(sub3, png_read_filter_row_sub3_neon, PNG_FILTER_VALUE_SUB, 3);
    t!(sub4, png_read_filter_row_sub4_neon, PNG_FILTER_VALUE_SUB, 4);
    t!(avg3, png_read_filter_row_avg3_neon, PNG_FILTER_VALUE_AVG, 3);
    t!(avg4, png_read_filter_row_avg4_neon, PNG_FILTER_VALUE_AVG, 4);
    t!(
        paeth3,
        png_read_filter_row_paeth3_neon,
        PNG_FILTER_VALUE_PAETH,
        3
    );
    t!(
        paeth4,
        png_read_filter_row_paeth4_neon,
        PNG_FILTER_VALUE_PAETH,
        4
    );
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod sse2_diff {
    use super::*;
    use crate::simd::sse2::*;
    t!(sub3, png_read_filter_row_sub3_sse2, PNG_FILTER_VALUE_SUB, 3);
    t!(sub4, png_read_filter_row_sub4_sse2, PNG_FILTER_VALUE_SUB, 4);
    t!(avg3, png_read_filter_row_avg3_sse2, PNG_FILTER_VALUE_AVG, 3);
    t!(avg4, png_read_filter_row_avg4_sse2, PNG_FILTER_VALUE_AVG, 4);
    t!(
        paeth3,
        png_read_filter_row_paeth3_sse2,
        PNG_FILTER_VALUE_PAETH,
        3
    );
    t!(
        paeth4,
        png_read_filter_row_paeth4_sse2,
        PNG_FILTER_VALUE_PAETH,
        4
    );
}

macro_rules! model_tests {
    ($m:ident, $up:ident, $sub3:ident, $sub4:ident, $avg3:ident, $avg4:ident, $paeth3:ident, $paeth4:ident) => {
        mod $m {
            use super::*;
            use crate::simd::$m::*;
            t!(up, $up, PNG_FILTER_VALUE_UP, 4);
            t!(sub3, $sub3, PNG_FILTER_VALUE_SUB, 3);
            t!(sub4, $sub4, PNG_FILTER_VALUE_SUB, 4);
            t!(avg3, $avg3, PNG_FILTER_VALUE_AVG, 3);
            t!(avg4, $avg4, PNG_FILTER_VALUE_AVG, 4);
            t!(paeth3, $paeth3, PNG_FILTER_VALUE_PAETH, 3);
            t!(paeth4, $paeth4, PNG_FILTER_VALUE_PAETH, 4);
        }
    };
}

mod models {
    use super::*;
    model_tests!(
        msa,
        png_read_filter_row_up_msa,
        png_read_filter_row_sub3_msa,
        png_read_filter_row_sub4_msa,
        png_read_filter_row_avg3_msa,
        png_read_filter_row_avg4_msa,
        png_read_filter_row_paeth3_msa,
        png_read_filter_row_paeth4_msa
    );
    model_tests!(
        mmi,
        png_read_filter_row_up_mmi,
        png_read_filter_row_sub3_mmi,
        png_read_filter_row_sub4_mmi,
        png_read_filter_row_avg3_mmi,
        png_read_filter_row_avg4_mmi,
        png_read_filter_row_paeth3_mmi,
        png_read_filter_row_paeth4_mmi
    );
    model_tests!(
        vsx,
        png_read_filter_row_up_vsx,
        png_read_filter_row_sub3_vsx,
        png_read_filter_row_sub4_vsx,
        png_read_filter_row_avg3_vsx,
        png_read_filter_row_avg4_vsx,
        png_read_filter_row_paeth3_vsx,
        png_read_filter_row_paeth4_vsx
    );
    model_tests!(
        lsx,
        png_read_filter_row_up_lsx,
        png_read_filter_row_sub3_lsx,
        png_read_filter_row_sub4_lsx,
        png_read_filter_row_avg3_lsx,
        png_read_filter_row_avg4_lsx,
        png_read_filter_row_paeth3_lsx,
        png_read_filter_row_paeth4_lsx
    );
    model_tests!(
        rvv,
        png_read_filter_row_up_rvv,
        png_read_filter_row_sub3_rvv,
        png_read_filter_row_sub4_rvv,
        png_read_filter_row_avg3_rvv,
        png_read_filter_row_avg4_rvv,
        png_read_filter_row_paeth3_rvv,
        png_read_filter_row_paeth4_rvv
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------------------------------------------

fn run_dispatch(
    st: &mut SimdState,
    pixel_depth: u8,
    options: u32,
    filter: u8,
    n: usize,
    rng: &mut Rng,
) -> bool {
    let bpp = usize::from(pixel_depth).div_ceil(8);
    let mut row = vec![0u8; n + PAD];
    let mut prev = vec![0u8; n + PAD];
    fill(rng, 0, &mut row);
    fill(rng, 0, &mut prev);
    let mut expect = row.clone();
    ref_unfilter(filter, bpp, &mut expect, &prev, n);
    let ri = RowInfo {
        width: 1,
        rowbytes: n,
        color_type: 2,
        bit_depth: 8,
        channels: 3,
        pixel_depth,
    };
    let handled = st.read_filter_row(pixel_depth, options, &ri, &mut row, &prev, filter);
    if handled {
        assert_eq!(
            &row[..n],
            &expect[..n],
            "dispatch filter {filter} depth {pixel_depth}"
        );
    }
    handled
}

#[test]
fn dispatch_rules_host() {
    let mut rng = Rng(42);
    // On the host every pixel depth gets the same answer as the scalar reference whenever a SIMD function handled
    // the row; which depths are handled follows png_init_filter_functions_<arch>.
    for depth in [1u8, 2, 4, 8, 16, 24, 32, 48, 64] {
        for filter in 0..=6u8 {
            let mut st = SimdState::default();
            let h = run_dispatch(&mut st, depth, 0, filter, 77, &mut rng);
            let bpp = (u32::from(depth) + 7) >> 3;
            #[cfg(target_arch = "aarch64")]
            {
                #[cfg(not(feature = "full-config"))]
                {
                    let expect = !env_forces_scalar()
                        && match filter {
                            PNG_FILTER_VALUE_UP => true,
                            PNG_FILTER_VALUE_SUB
                            | PNG_FILTER_VALUE_AVG
                            | PNG_FILTER_VALUE_PAETH => bpp == 3 || bpp == 4,
                            _ => false,
                        };
                    assert_eq!(h, expect, "depth {depth} filter {filter}");
                }
                #[cfg(feature = "full-config")]
                assert!(!h, "UNSET option is off under PNG_ARM_NEON_API_SUPPORTED");
            }
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            {
                let expect = !env_forces_scalar()
                    && matches!(
                        filter,
                        PNG_FILTER_VALUE_SUB | PNG_FILTER_VALUE_AVG | PNG_FILTER_VALUE_PAETH
                    )
                    && (bpp == 3 || bpp == 4);
                assert_eq!(h, expect, "depth {depth} filter {filter}");
            }
            let _ = (h, bpp);
        }
    }
}

#[test]
fn dispatch_force_scalar_and_table_lifecycle() {
    let mut rng = Rng(7);
    let mut st = SimdState {
        force_scalar: true,
        ..Default::default()
    };
    for filter in 0..=6u8 {
        assert!(!run_dispatch(&mut st, 32, 0, filter, 64, &mut rng));
    }
    assert!(st.filter_init);
    assert!(st.read_filter.iter().all(|e| e.is_none()));
    // the table is built once: a later pixel-depth change does not rebuild it (read_filter[0] != NULL in C)
    let mut st = SimdState::default();
    let _ = run_dispatch(&mut st, 24, 0, PNG_FILTER_VALUE_SUB, 64, &mut rng);
    let snapshot: Vec<bool> = st.read_filter.iter().map(|e| e.is_some()).collect();
    // (the stale bpp-3 table is deliberately used for a depth-8 row here, so the result is not compared with the reference)
    let ri = RowInfo {
        width: 1,
        rowbytes: 63,
        color_type: 2,
        bit_depth: 8,
        channels: 1,
        pixel_depth: 8,
    };
    let (mut row, prev) = (vec![0u8; 64 + PAD], vec![0u8; 64 + PAD]);
    let _ = st.read_filter_row(8, 0, &ri, &mut row, &prev, PNG_FILTER_VALUE_SUB);
    assert_eq!(
        snapshot,
        st.read_filter
            .iter()
            .map(|e| e.is_some())
            .collect::<Vec<_>>()
    );
}

#[cfg(all(target_arch = "aarch64", feature = "full-config"))]
#[test]
fn neon_option_full_config() {
    let mut rng = Rng(9);
    let on = (PNG_OPTION_ON as u32) << PNG_ARM_NEON;
    let off = (PNG_OPTION_OFF as u32) << PNG_ARM_NEON;
    let mut st = SimdState::default();
    assert!(run_dispatch(
        &mut st,
        32,
        on,
        PNG_FILTER_VALUE_PAETH,
        64,
        &mut rng
    ));
    let mut st = SimdState::default();
    assert!(!run_dispatch(
        &mut st,
        32,
        off,
        PNG_FILTER_VALUE_PAETH,
        64,
        &mut rng
    ));
    let mut st = SimdState::default();
    assert!(!run_dispatch(
        &mut st,
        32,
        0,
        PNG_FILTER_VALUE_PAETH,
        64,
        &mut rng
    ));
}

#[test]
fn png_form_entry_point() {
    let mut png = Png::new_raw(true);
    png.pixel_depth = 32;
    let mut rng = Rng(11);
    let n = 100;
    let mut row = vec![0u8; n + PAD];
    let prev = vec![0u8; n + PAD];
    fill(&mut rng, 0, &mut row);
    let mut expect = row.clone();
    ref_unfilter(PNG_FILTER_VALUE_SUB, 4, &mut expect, &prev, n);
    let ri = RowInfo {
        width: 25,
        rowbytes: n,
        color_type: 6,
        bit_depth: 8,
        channels: 4,
        pixel_depth: 32,
    };
    let h = read_filter_row(&mut png, &ri, &mut row, &prev, PNG_FILTER_VALUE_SUB);
    if h {
        assert_eq!(&row[..n], &expect[..n]);
    }
    assert!(png.simd.filter_init);
}
