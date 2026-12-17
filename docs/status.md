
## progs-d: contrib/examples, example.c, contrib/pngminim

Ported (binaries in `crates/png-progs/src/bin/`, shared code in `exutil.rs`, `example.rs`, `pngminim.rs`;
differential tests `tests/examples_diff.rs` and `tests/pngminim_diff.rs` run the ORIGINAL C programs, compiled with gcc
against the C oracle libraries, against the Rust ports and compare stdout, stderr, exit status and output file bytes):

| C source | Rust | notes |
|----------|------|-------|
| contrib/examples/pngtopng.c | `pngtopng` | simplified API |
| contrib/examples/iccfrompng.c | `iccfrompng` | |
| contrib/examples/pngpixel.c | `pngpixel` | exit status is always 1, as in C |
| contrib/examples/simpleover.c | `simpleover` | quirks kept: `--at` offset discarded, unexpanded `%" str(...) "s%c` scan format |
| example.c | `example` + `example.rs` | the unchanged simplified-API `main` is compared directly; the `#if 0` template (read_png, write_png, progressive reader) is ported against a concrete C rendition in `tests/c/example_template.c` |
| contrib/pngminim/{decoder,encoder,preader} | `pngminim_decoder`, `pngminim_encoder`, `pngminim_preader` | see below |

Deliberate deviations (all in the Rust ports, none observable on valid C behaviour):
- simpleover keeps its sprite in memory (C: `tmpfile()`); sprite pixel accesses that C performs out of bounds (heap
  corruption) are skipped; allocations above 4 GiB fail cleanly instead of crashing in `memset(NULL)`.
- example.c template: the quantize transform uses a copy of the palette (32 colours) since the template leaves
  `palette`/`num_palette` to the application.

### contrib/pngminim

The directory holds no program of its own, only makefiles, `pngusr.h` and `pngusr.dfa` for minimal libpng builds
(`everything = off` plus a few options). The stock programs they link (`png2pnm.c`, `pnm2png.c`, `rpng2-x.c`) no longer
build against them: `png_read_png`/`png_get_rows`/`png_set_rows` need `PNG_INFO_IMAGE`, which the minimal configs
compile out, and `rpng2-x.c` needs X11. So the Rust side is a feature-set smoke test per directory, compared against
a C program using only the API subset the dfa leaves enabled, linked both against the full oracle libpng and against the
REAL minimal libraries (built by the pngminim makefiles into `target/pngminim-c/<dir>`).

| directory | dfa options | Rust program | API used |
|-----------|-------------|--------------|----------|
| decoder | SEQUENTIAL_READ, READ_EXPAND, READ_STRIP_16_TO_8, USER_LIMITS (defaults only), FIXED_POINT, SETJMP, STDIO | `pngminim_decoder IN OUT` | read_info, set_expand, set_strip_16, interlace handling, read_rows, read_end |
| encoder | WRITE, WRITE_INVERT, WRITE_PACK, FIXED_POINT, SETJMP, STDIO | `pngminim_encoder W H COLOR DEPTH XF OUT` | set_IHDR, set_PLTE, write_info, set_invert_mono, set_packing, write_row, write_end |
| preader | PROGRESSIVE_READ, READ_bKGD, READ_GAMMA, READ_EXPAND, READ_STRIP_16_TO_8, READ_GRAY_TO_RGB, FLOATING_ARITHMETIC | `pngminim_preader CHUNK IN OUT` | progressive read fn, process_data, get_bKGD, set_expand, set_strip_16, set_gray_to_rgb, set_gamma_fixed, progressive_combine_row |

Behaviours of the minimal builds that the Rust programs reproduce deliberately (found by the diff tests):
- no ancillary chunk readers: the decoder and preader drop everything but PLTE/IDAT (+bKGD for preader) from `info.valid`
  and ignore tRNS; the full C library only agrees on inputs without a tRNS chunk, so those inputs are compared against the
  minimal library only;
- encoder: no WRITE_FILTER (rows are filter none, but `do_filter` stays ALL so zlib uses Z_FILTERED) and no WRITE_16BIT
  (16-bit samples are rejected by png_write_IHDR after the signature is written); the minimal build also omits
  `PNG_WRITE_OPTIMIZE_CMF`, so only the 2-byte zlib header of IDAT may differ (the test compares everything else
  byte-for-byte; the full-library comparison is byte-exact);
- preader: FLOATING_POINT off, so only `png_set_gamma_fixed` exists; no BENIGN_READ_ERRORS, so a benign error (for example an
  ADLER32 mismatch in a progressive read) is a plain error;
- the minimal libraries are built without message text, so stderr is not compared against them.

Known gap: the decoder does not reproduce the minimal library silently skipping malformed *ancillary* chunks whose
reader is compiled out (the superset library parses them and may raise a benign error); the corpus has no such input
that differs.

### Config-only directories, no port needed

`oracle/libpng/contrib/conftest/*.dfa` (build-configuration files for the configure-based release validation),
`contrib/arm-neon`, `contrib/mips-msa`, `contrib/mips-mmi`, `contrib/powerpc-vsx` (operating system specific CPU-feature
detection shims for the C SIMD code paths; the Rust port has no SIMD variants to select) need no port.

## Library port status (every C file)

Legend: ported = every function of the C file is present in Rust (`// C: file:function` pointers); tested = differential
test against the C original passes. Tests live in `crates/rs-libpng/tests`, `crates/png-difftest`, `crates/png-fuzz`,
`crates/png-capi/tests` and the upstream suite.

| C file | Rust | ported | tested by |
|--------|------|--------|-----------|
| png.c | `png.rs`, `png/{fp,gamma,icc,srgb}.rs` | yes | getset, rutil/read/write diffs, difftest |
| pngerror.c | `error.rs` | yes | difftest message traces, capi errors.c |
| pngmem.c | `mem.rs` | yes | capi mem, alloc-limit tests |
| pngget.c | `get.rs` | yes | getset harness, pnggetset |
| pngset.c | `set.rs` | yes | getset harness, capi set_get.c, write_chunks |
| pngrio.c / pngwio.c | `rio.rs` / `wio.rs` | yes | read/write diffs, capi io |
| pngread.c | `read.rs` | yes | read_diff (24k cases), difftest read, fuzz |
| pngrutil.c | `rutil.rs` (+`rutil/`), `rrow.rs` | yes | rutil_diff, read_diff, fuzz |
| pngrtran.c, pngtrans.c | `rtran.rs`, `trans.rs` | yes | difftest read (~90 transforms), capi transforms_rw.c |
| pngpread.c | `pread.rs` | yes | pread_diff, difftest progressive, fuzz |
| pngwrite.c | `write.rs` | yes | write_diff, difftest write_* (51k configs) |
| pngwutil.c, pngwtran.c | `wutil.rs`, `wtran.rs` | yes | write_diff, difftest write_* |
| simplified read (pngread.c) | `simplified/read.rs`, `tables.rs` | yes | simplified_read (204 files x 128 formats) |
| simplified write (pngwrite.c) | `simplified/write.rs` | yes | simpwrite_oracle (18) |
| arm/ (NEON filter + palette) | `simd/neon.rs`, `neon_palette.rs` | yes (intrinsics, aarch64) | simd tests, difftest scalar==SIMD, upstream |
| intel/ (SSE2) | `simd/sse2.rs` | yes (x86_64 intrinsics, not executable on this host) | compile-only here |
| mips/, powerpc/, loongarch/, riscv/ | `simd/{msa,mmi,vsx,lsx,rvv}.rs` | scalar lane models | simd tests vs scalar reference |
| zlib 1.3.1 (all .c) | `rs-zlib` | yes | diff_deflate/inflate/misc vs C, zlib upstream tests |
| C ABI | `png-capi`, `zlib-capi` | yes (256 PNG_EXPORTs, all zlib/gz entry points) | upstream-tests, zlib-upstream-tests, capi-symbols |

## Programs

| C program | Rust | tested |
|-----------|------|--------|
| pngtest, pngimage, pnggetset, pngunknown | `png-progs` bins | `*_diff` tests vs C, upstream suite |
| pngvalid, tarith | `pngvalid`, `tarith` | `pngvalid_diff` (44), `tarith_diff` (18) |
| pngstest, makepng, fakepng, timepng, readpng (libtests) | `png-progs` bins | `*_diff` tests |
| contrib/examples (pngtopng, iccfrompng, pngpixel, simpleover), example.c | `png-progs` bins | `examples_diff` (22) |
| contrib/pngminim (config only) | `pngminim_*` | `pngminim_diff` (4) |
| contrib/tools: pngcp, cvtcolor, genpng, makesRGB, pngfix, png-fix-itxt, checksum-icc | `png-tools` bins | `*_diff` tests vs C |
| contrib/pngminus: png2pnm, pnm2png | `png-tools` bins | `png2pnm_diff`, `pnm2png_diff` |
| contrib/gregbook: readpng, readpng2, readppm, writepng, wpng | `png-tools` `gregbook` + `wpng` | `gregbook_diff`, `wpng_diff` |
| gregbook rpng-x, rpng2-x, rpng-win, rpng2-win, contrib/visupng | not ported (windowing) | - |
| contrib/oss-fuzz (4 harnesses) | `png-tools` `fuzzers.rs`, `fuzz_corpus` | `fuzz_diff` |

# Test record and gaps

The sections below were the body of the README until it was shortened; the text is unchanged (the first heading
was "Quick start").

## Commands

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
