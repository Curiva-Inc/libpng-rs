//! Pure-Rust port of zlib 1.3.1 (madler/zlib tag v1.3.1). Zero dependencies, no `unsafe`.
//! Compressed bytes and inflate behaviour are checked against the original C by the differential tests in
//! `tests/diff_*.rs` (they need the C sources: `cargo xtask fetch-oracle`).
//!
//! The API is zlib's: [`compress()`] / [`uncompress()`] for whole buffers, [`Deflater`] (`deflateInit2`, `deflate`)
//! and [`Inflater`] (`inflateInit2`, `inflate`) for streams, [`GzFile`] for `.gz` files, [`crc32()`] and
//! [`adler32()`]. Results are zlib's return codes (`Z_OK`, `Z_STREAM_END`, `Z_DATA_ERROR`, ...).
//!
//! ```
//! use rs_zlib::*;
//!
//! let data = b"hello, hello, hello, hello!".repeat(10);
//!
//! // whole buffers
//! let mut packed = vec![0u8; compress_bound(data.len() as u64) as usize];
//! let (ret, len) = compress2(&mut packed, &data, Z_BEST_COMPRESSION);
//! assert_eq!(ret, Z_OK);
//! assert!(len < data.len());
//! let (ret, back) = uncompress(&packed[..len], data.len());
//! assert_eq!((ret, back), (Z_OK, data.clone()));
//!
//! // a stream: windowBits 15 = zlib wrapper, -15 = raw deflate, 31 = gzip
//! let mut inflater = Inflater::new(15).expect("inflateInit2");
//! let mut out = vec![0u8; data.len()];
//! let (ret, consumed, produced) = inflater.inflate(&packed[..len], &mut out, Z_NO_FLUSH);
//! assert_eq!((ret, consumed, produced), (Z_STREAM_END, len, data.len()));
//!
//! // damaged input is an error code, not a panic
//! assert_eq!(uncompress(b"not zlib data", 100).0, Z_DATA_ERROR);
//! ```
#![forbid(unsafe_code)]
// The code follows the C line by line (ranges as `a < 0 || a > n`, index loops over the static tables, ...); these
// style lints would rewrite it away from the C it mirrors.
#![allow(
    clippy::manual_range_contains,
    clippy::needless_range_loop,
    clippy::manual_div_ceil,
    clippy::implicit_saturating_sub
)]

pub mod adler32;
pub mod compress;
pub mod consts;
pub mod crc32;
pub mod deflate;
pub mod gzfile;
pub mod gzheader;
pub mod infback;
pub mod inffast;
pub mod inflate;
pub mod inftrees;
pub(crate) mod trees;
pub mod uncompress;
pub mod zutil;

pub use adler32::{adler32, adler32_combine, adler32_z};
pub use compress::{compress, compress2, compress_bound};
pub use consts::*;
pub use crc32::{
    crc32, crc32_combine, crc32_combine_gen, crc32_combine_op, crc32_z, get_crc_table,
};
pub use deflate::Deflater;
pub use gzfile::{GzFile, GzIo};
pub use gzheader::GzHeader;
pub use infback::{BackResult, InflateBack};
pub use inflate::Inflater;
pub use uncompress::{uncompress, uncompress2};
pub use zutil::{z_error, zlib_compile_flags, zlib_version};
