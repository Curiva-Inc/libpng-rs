# libpng-rs

A Rust port of [libpng](https://github.com/pnggroup/libpng) v1.6.59 (commit `cd952f49`) together with zlib 1.3.1:
the PNG reader and writer, the transforms, the progressive reader, the simplified API, the programs of the libpng
repository and a C ABI.

- **No dependencies.** `rs-libpng` and `rs-zlib` use only the Rust standard library and are safe Rust, except
  the SIMD module of `rs-libpng`. No C is compiled when they are built.
- **Same output as the C library.** The goal is bit-identical behaviour: decoded pixels, written PNG bytes, error
  and warning texts, limits. It is checked by running both on the same inputs. See [Status](#status).
- **Same API as the C library.** `png_read_info(png_ptr, info_ptr)` is `png.read_info(&mut info)`, `png_set_IHDR`
  is `Png::set_IHDR`, `png_image_finish_read` is `Image::finish_read`; the libpng manual applies.

## Install

The crates are not on crates.io. Use a git dependency:

```toml
[dependencies]
rs-libpng = { git = "https://github.com/Curiva-Inc/libpng-rs" }
```

Code says `use rs_libpng::...`. For zlib alone, depend on `rs-zlib` the same way.

## Quick start

```rust
use rs_libpng::simplified::{image_size, Image};
use rs_libpng::PNG_FORMAT_RGBA;

// write: `rgba` holds packed R,G,B,A rows
let mut image = Image::new();
image.width = width;
image.height = height;
image.format = PNG_FORMAT_RGBA as u32;
let file: Vec<u8> = image.write_to_memory(false, &rgba, 0, None).expect("encode");

// read: the header first, then the pixels in the layout you ask for
let mut image = Image::new();
assert!(image.begin_read_from_memory(&file));
image.format = PNG_FORMAT_RGBA as u32;
let mut pixels = vec![0u8; image_size(&image) as usize];
assert!(image.finish_read(&mut pixels, 0, None));
assert_eq!(pixels, rgba); // PNG is lossless
```

## What to use for what

| Task | Start at | Example |
|---|---|---|
| Read or write a whole image in one call, any pixel layout | `simplified::Image` | `simple` |
| Write with a chosen colour type, bit depth, interlacing, filters, compression | `Png::create_write_struct`, `set_IHDR`, `write_info`, `write_image`, `write_end` | `write_png` |
| Read row by row and convert anything to 8-bit RGBA | `Png::create_read_struct`, `read_info`, the `set_*` transforms, `read_image`, `read_end` | `read_png` |
| Decode while the bytes arrive | `Png::set_progressive_read_fn`, `Png::process_data` | `progressive` |
| Text, time, resolution, gamma, sRGB, EXIF, private chunks | `Png::set_*` / `Png::get_*` | `metadata` |
| zlib: deflate, inflate, gzip files, CRC-32, Adler-32 | `rs_zlib::{compress, uncompress, Deflater, Inflater, GzFile}` | |

The examples are in `crates/rs-libpng/examples`. Each runs with no arguments and also accepts file paths:

```
cargo run --release -p rs-libpng --example simple
cargo run --release -p rs-libpng --example read_png -- photo.png photo.pam
cargo doc -p rs-libpng --no-deps     # API documentation, in target/doc/rs_libpng
```

A function that can fail returns `Result<_, PngError>` (the simplified API returns `false` or `None` and keeps
the message in the `Image`). A malformed file is an error, not a panic.

## Command-line tools

The programs of the libpng repository are ported in `crates/png-tools` and `crates/png-progs`:

```
cargo run --release -p png-tools --bin png2pnm -- photo.png photo.pnm
cargo run --release -p png-tools --bin pnm2png -- photo.pnm photo.png
cargo run --release -p png-tools --bin pngfix -- photo.png
cargo run --release -p png-progs --bin pngtest -- photo.png out.png
```

Also there: `png-fix-itxt`, `checksum-icc`, `cvtcolor`, `genpng`, `makesRGB`, `wpng`, `pngvalid`, `pngstest`,
`pngimage`, `pngunknown`, `pnggetset`, `makepng`, `timepng`, `readpng`, `pngtopng`, `iccfrompng`, `pngpixel`,
`simpleover`, `tarith`. The GUI viewers of libpng's `contrib` are not ported.

## Repository layout

| Crate | What it is |
|---|---|
| `crates/rs-libpng` | The PNG library (one module per C file, see [PORTING.md](PORTING.md)) |
| `crates/rs-zlib` | zlib 1.3.1: deflate, inflate, inflateBack, gz files, checksums |
| `crates/png-capi`, `zlib-capi` | C ABI libraries exporting the png.h and zlib.h functions, with the original headers |
| `crates/png-tools`, `png-progs` | The command-line and test programs of the libpng repository |
| `crates/png-oracle`, `png-difftest`, `png-fuzz` | The original C code and the tests that compare the port with it |
| `crates/xtask` | All scripting: `cargo xtask --help` |

## Tests

These need nothing but the repository:

```
cargo test --release -p rs-libpng --test api_roundtrip
cargo test --release -p rs-libpng --doc
cargo test --release -p rs-zlib --test api_roundtrip --test example
```

Every other test compares the port with the original C code. Those need the C sources (`cargo xtask
fetch-oracle`) and a C compiler; without them `cargo test -p rs-libpng` fails in the `*_diff` tests. The commands
and their recorded results are in [docs/status.md](docs/status.md).

## Status

- Every `.c` file of libpng and zlib is ported, with the programs of the libpng repository except the GUI viewers.
- The comparison against the C libraries was done on aarch64 Linux: libpng's own test suite run against the C
  ABI build, differential read and write tests, and a mutation fuzzer. The counts are in
  [docs/status.md](docs/status.md).
- On macOS (Apple silicon) the library crates build and the tests listed above pass. The comparison tests have
  not been run there.
- SSE2 and the MIPS, POWER, LoongArch and RISC-V SIMD paths have not been executed on real hardware. This and the
  other known gaps are listed in [docs/status.md](docs/status.md) and [docs/deviations.md](docs/deviations.md).

More: [docs/difftest.md](docs/difftest.md), [PORTING.md](PORTING.md) (conventions for contributors).

## Licence

Licences: libpng licence 2 (`LICENSE`) and zlib licence (`LICENSE.zlib`).
