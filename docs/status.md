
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
