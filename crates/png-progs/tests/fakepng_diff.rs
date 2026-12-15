//! Differential test of the Rust `fakepng` against the original `fakepng.c`: the (endless) output is compared over the
//! first megabyte, at a few sizes (so the buffering of either side cannot hide a difference).
mod progsc_util;
use progsc_util::*;

#[test]
fn fakepng_prefix_identical() {
    let c = build_c("fakepng");
    let rs = rust_bin!("fakepng");
    for n in [1usize, 8, 33, 45, 4096, 65_537, 1 << 20] {
        let a = read_prefix(&c, n);
        let b = read_prefix(&rs, n);
        assert_eq!(a, b, "first {n} bytes differ");
    }
    // sanity: signature, IHDR chunk length and the first unKn chunk (length 0, tag, crc)
    let a = read_prefix(&c, 8 + 25 + 12);
    assert_eq!(&a[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(&a[8..12], &[0, 0, 0, 13]);
    assert_eq!(&a[33..37], &[0, 0, 0, 0]);
    assert_eq!(&a[37..41], b"unKn");
}
