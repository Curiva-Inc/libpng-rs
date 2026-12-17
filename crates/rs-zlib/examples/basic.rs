//! One-shot compress and uncompress, plus the two checksums.
//!
//! Run: `cargo run --release -p rs-zlib --example basic`

use rs_zlib::{adler32, compress2, compress_bound, crc32, uncompress, Z_BEST_COMPRESSION, Z_OK};

fn main() {
    let data = "the quick brown fox jumps over the lazy dog. ".repeat(200).into_bytes();

    // compress2 writes into a caller buffer; compress_bound says how big it must be.
    let mut packed = vec![0u8; compress_bound(data.len() as u64) as usize];
    let (status, len) = compress2(&mut packed, &data, Z_BEST_COMPRESSION);
    assert_eq!(status, Z_OK);
    packed.truncate(len);

    // uncompress takes the largest output size it may produce.
    let (status, unpacked) = uncompress(&packed, data.len());
    assert_eq!(status, Z_OK);
    assert_eq!(unpacked, data);

    println!("{} bytes -> {} bytes (zlib stream), round trip ok", data.len(), packed.len());

    // Standard check values for "123456789".
    assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
    assert_eq!(adler32(1, b"123456789"), 0x091E_01DE);
    println!("crc32(\"123456789\") = {:08x}, adler32 = {:08x}", crc32(0, b"123456789"), adler32(1, b"123456789"));
}
