# libpng-rs

A Rust port of [libpng](https://github.com/pnggroup/libpng) v1.6.59 (commit `cd952f49`) together with zlib 1.3.1, with
the goal of behaving bit-identically to the C library: decoded pixels, written PNG bytes (filters, levels, strategies,
interlace, ancillary chunks), error and warning message text, limits and benign-error behaviour. Licences: libpng
licence 2 (`LICENSE`) and zlib licence (`LICENSE.zlib`).

## Layout

| crate | what |
|-------|------|
| `rs-zlib` | zlib 1.3.1 (deflate, inflate, inflateBack, gz*, checksums), `#![forbid(unsafe_code)]` |
| `rs-libpng` | the libpng port (module per C file, see `PORTING.md` and `docs/status.md`); safe Rust except the arch SIMD module |
| `zlib-capi`, `png-capi` | C ABI crates (cdylib + staticlib) exporting the whole zlib / png.h API with the ORIGINAL headers; the only non-Rust code is a ~150 line C shim for setjmp/longjmp |
| `png-oracle` | the original C libpng + zlib compiled by `cc` (4 variants) for differential testing |
| `png-difftest`, `png-fuzz` | differential tests and a deterministic std-only mutation fuzzer, C vs Rust |
| `png-tools`, `png-progs` | Rust ports of every program of the libpng repo (see "What is Rust and what is not") |
| `xtask` | all scripting: `cargo xtask --help` |

## Quick start

```
cargo xtask fetch-oracle            # pinned C originals into oracle/ (git-ignored, read-only)
cargo xtask upstream-tests          # libpng's own C tests, compiled unchanged, run against png-capi + zlib-capi,
                                    # compared with the same run against the C original
cargo xtask zlib-upstream-tests     # same for zlib's own test programs
cargo xtask difftest                # rs-libpng vs the C original (read + write), default and full config
cargo xtask fuzz --count 20000      # fixed-seed mutants, C vs Rust transcripts
cargo xtask ci                      # lint + everything
```

## Results (commands run on the final tree)

* `cargo xtask upstream-tests`: `53/53 passed (impl=rust; baseline C: 53/53)` (pngtest, pngvalid, pngstest, pngunknown,
  pngimage, pnggetset, ... the CMake ctest list, plus the autotools extras).
* `cargo xtask zlib-upstream-tests`: `C 136/136; Rust static 136/136; identical 136/136; Rust shared 19/19`.
* `cargo xtask capi-symbols`: all 256 PNG_EXPORTs of png.h (both config header variants) exported, nothing extra.
* Differential tests: PngSuite + testpngs through ~90 transform configurations, sequential and progressive reads
  (read_diff: 24,442 cases), the write path (~51,000 write configurations, written bytes and message traces
  identical, default and full config), simplified API (204 files x 128 formats; 18 write-side tests), zlib
  (2,400-case + 1,200-grid deflate sweeps, byte-identical).
* Fuzz: `cargo test -p png-fuzz --release` runs 20,000 distinct fixed-seed mutants (188,375 session comparisons), 0
  divergences, 0 panics; a 200,000-mutant run (seed 0xdecaf0200) also had 0 failures and 0 panics.
* The full `cargo xtask ci` run at the final commit is recorded in the git log message of the last commit if it
  completed; see the lead's report.

## What is Rust and what is not

Rust: every `.c` file of libpng and zlib (library, simplified API, arch filters), the C-ABI crates, and the programs
`pngtest`, `pngimage`, `pnggetset`, `pngunknown`, `pngvalid`, `tarith`, `pngstest`, `makepng`, `fakepng`, `timepng`,
`readpng`, `pngcp`, `pngfix`, `png-fix-itxt`, `checksum-icc`, `cvtcolor`, `genpng`, `makesRGB`, `png2pnm`, `pnm2png`,
`pngtopng`, `iccfrompng`, `pngpixel`, `simpleover`, `example`, the gregbook non-GUI programs, the oss-fuzz harness
bodies and the pngminim feature-set smoke programs.

Not Rust (test side only): the oracle build (`png-oracle`, original C), the C test programs compiled against the
Rust build, the C shim of `png-capi` (setjmp/longjmp; unavoidable for the C ABI) and C drivers/harnesses under
`tests/`. `png-capi`/`zlib-capi` are `unsafe` FFI by nature; `rs-libpng`, `rs-zlib`, `png-tools`, `png-progs` are
`forbid(unsafe_code)` apart from the architecture SIMD module.

## Honest gaps

See `docs/deviations.md` for the complete list. Headlines:

* GUI programs (`rpng-x`, `rpng2-x`, Win32 ones, `visupng`) are not ported; only their decoding code is.
* SSE2 and the MIPS/POWER/LoongArch/RISC-V SIMD paths cannot be executed on the aarch64 development host; MSA/MMI/VSX/LSX/RVV
  are scalar lane models checked against the scalar reference.
* `pngvalid`: `--memory` statistics are zero and the random background colours of the `--gamma-background*` families
  are not reproduced (verdict only compared).
* Differential tests avoid inputs where the C library has undefined behaviour; some upstream programs do not compile
  as shipped and the tests build patched copies (listed in `docs/deviations.md`).
* `minizip` round trips of zlib's contrib are not covered; `blast`/`puff` skipped (no zlib use).
* The simplified write API has no colormap round trip in the fuzzer; the fuzzer's round trips cover pixels plus a few
  synthetic ancillary chunks.
