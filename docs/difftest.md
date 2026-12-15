# Differential testing API (png-oracle, png-difftest)

## png-oracle

`crates/png-oracle` builds the ORIGINAL C libpng 1.6.59 + zlib 1.3.1 (from `oracle/`, found via `$LIBPNG_RS_ORACLE`,
`<checkout>/oracle`, or the git main checkout) in four variants, `png_oracle::Variant::{Default, Full, DefaultSimd,
FullSimd}` (default prebuilt `pnglibconf.h` vs. full-feature one; scalar vs. NEON/SSE2). Every C symbol is renamed
(`orc<v>_png_*`, zlib `oz_*`, found with `nm`), so nothing clashes with the port or with `png-capi`. First build is slow
(about 4 libpng builds + a probe build); it is cached afterwards.

A *scripted driver* (`crates/png-oracle/csrc/drv*.inc`, unity build `drv.c`) executes a plain-data case and returns a
text **transcript**:

    read_session(v, &ReadCase)             -> String          (RM_IMAGE png_read_png | RM_ROWS | RM_PROG | RM_INFO)
    write_session(v, &WriteCase)           -> WriteResult {trace, bytes}
    simple_read(v, &SimpleReadCase)        -> String
    simple_write(v, &SimpleWriteCase)      -> WriteResult

A case contains lists of `Op { code, i[10], d[10], blobs }` (`png_oracle::ops::OP_*`, list in `csrc/ops.def`). The Rust
executor of the same cases against rs-libpng lives in `crates/png-difftest/src/exec.rs` and must print identical text.

### Transcript lines (read)
`E <msg>` / `W <msg>` handler calls in order (message escaped: printable ASCII except `\` and `"` verbatim, else `\xNN`);
`I <tag> ...` info dump (every getter, fixed and floating variants; doubles as hex bit patterns); `R <tag> <idx> <fnv64>
[hex row if RF_VERBOSE]` rows; `PAD` write beyond rowbytes; `S row pass` read status; `UT ...` user transform;
`UC ...` user chunk; `PI`/`PR`/`PE` progressive info/row/end callbacks; `OP ...` return values of ops;
`END`, `DONE` or `ABORT` (an error longjmp'ed out). Write: `INFO out=`, `ROWS n out=`, `FLUSH`, `WS row pass`,
`END`, `OUT len= hash=` (+ the bytes). Simplified API: `SR`/`SW` lines (see `drv_simple.inc`).

### Op table (parameters)
Ops are shared by read and write sessions (`png_ops`, `pre`, `post`, ... lists). `info` = info_ptr of the list.
* Transforms: `EXPAND PALETTE_TO_RGB EXPAND_GRAY_1_2_4_TO_8 TRNS_TO_ALPHA EXPAND_16 GRAY_TO_RGB STRIP_16 SCALE_16
  STRIP_ALPHA SWAP INVERT_MONO BGR PACKING PACKSWAP SWAP_ALPHA INVERT_ALPHA` no args.
* `BACKGROUND[_FIXED]`: i0..i4 = png_color_16 {index,red,green,blue,gray}, i5 = gamma code, i6 = need_expand,
  d0 = gamma (FIXED: i8), i7 != 0: use the file bKGD if present.
* `GAMMA`: d0 screen, d1 file, i0 != 0: file gamma from gAMA if present. `GAMMA_FIXED`: i1, i2, i0.
* `ALPHA_MODE`: i0 mode, d0 gamma (FIXED i1). `RGB_TO_GRAY`: i0 action, d0 red, d1 green (FIXED i1, i2).
* `QUANTIZE`: i0 max colours, i1 full_quantize, i2 use histogram (blob1 = u16 LE), i3 take palette from PLTE;
  blob0 = palette (rgb triplets).
* `SHIFT`: i0..i4 red,green,blue,gray,alpha; i5 != 0: take from sBIT. `FILLER`/`ADD_ALPHA`: i0 value, i1 location.
* `INTERLACE_HANDLING`: logs `OP passes=N`; the session then loops N passes. `USER_TRANSFORM`: i0 mode (0 log, 1 xor),
  i1 xor byte, i2 depth, i3 channels. `STATUS_FN` logs row status. `USER_CHUNK_FN`: i0 return value.
* Options: `CRC_ACTION i0 i1`, `BENIGN_ERRORS i0`, `CHECK_INVALID_INDEX i0`, `USER_LIMITS i0 i1`, `CHUNK_CACHE_MAX i0`,
  `CHUNK_MALLOC_MAX i0`, `KEEP_UNKNOWN i0 + blob0 list (5 bytes per chunk)`, `SET_OPTION i0 i1`, `PERMIT_MNG i0`,
  `COMPRESSION_BUFFER_SIZE i0`, `SIG_BYTES i0`.
* Write options: `FILTER i0 i1`, `FILTER_HEURISTICS[_FIXED] i0 method, i1 n, blob0 weights (f64 / i32 LE), blob1 costs`,
  `COMPRESSION_*`/`TEXT_COMPRESSION_* i0`, `SET_FLUSH i0`, `WRITE_FLUSH`, `WRITE_CHUNK blob0 name blob1 data`,
  `WRITE_CHUNK_PIECES i0 piece size`.
* Chunk setters (info): `PLTE blob0 rgb (i0 = num or -1)`, `TRNS blob0 alpha, i0..i4 colour, i5 NULL alpha, i6 num (-1 =
  blob len), i7 NULL colour`, `BKGD i0..i4`, `CHRM d0..d7`, `CHRM_FIXED i0..i7`, `CHRM_XYZ d0..d8`, `CHRM_XYZ_FIXED i0..i8`,
  `GAMA d0`, `GAMA_FIXED i0`, `SRGB i0`, `SRGB_GAMA_CHRM i0`, `ICCP blob0 name blob1 profile i0 comp`, `SBIT i0..i4`,
  `SPLT blob0 name i0 depth blob1 entries (5 x u16 LE)`, `TEXT i0 compression, blobs key,text,lang,lang_key, i1 bit0
  text NULL bit1 lang NULL bit2 lang_key NULL, i3 length override (-1 none)`, `TEXT_DIRECT_NULL i0 num`, `TIME i0..i5`,
  `HIST blob0 u16 LE`, `OFFS i0..i2`, `PCAL blob0 purpose blob1 units blob2.. params, i0 x0 i1 x1 i2 type i3 nparams`,
  `SCAL i0 d0 d1`, `SCAL_S i0 blobs w,h`, `SCAL_FIXED i0..i2`, `PHYS i0..i2`, `CICP i0..i3`, `CLLI d0 d1`,
  `CLLI_FIXED i0 i1`, `MDCV d0..d9` (white, red, green, blue, max, min), `MDCV_FIXED i0..i9`, `EXIF blob0 (i0 length or
  -1)`, `EXIF_OLD`, `UNKNOWN blob0 name blob1 data i0 location`, `UNKNOWN_LOCATION i0 index i1 loc`, `INVALID i0 mask`.

### Write session
`png_ops` -> `png_set_IHDR` (unless `WF_NO_IHDR`) -> `info_ops` -> `png_write_info` -> `after_ops` -> rows (`WM_ROWS`,
`WM_ROWS_BULK`, `WM_IMAGE`; `INTERLACE_HANDLING` in `png_ops`/`after_ops` sets the number of passes; `row_ops` run after
`i[0]` rows) -> `end_ops` on end_info -> `png_write_end`. `WM_PNG` uses `png_set_rows` + `png_write_png(transforms)`.

## Read-side difftest status and caveats

- `cargo test -p png-difftest --release -j4 [--features full-config]` runs `tests/read.rs` (sequential and progressive
  read, every transform, combinations, options, damaged inputs, scalar-vs-SIMD oracle consistency) over the whole
  corpus. `DIFFTEST_FILTER=<substr>` selects cases, `DIFFTEST_DUMP=<dir>` writes both transcripts of each mismatch,
  `DIFFTEST_VERBOSE=1` adds row hex, `DIFFTEST_PAL=1` adds palette hex.
- Not comparable by construction (libpng hands out uninitialised heap bytes): rows read without
  `png_set_interlace_handling` on Adam7 images, user transforms that declare more depth/channels than the data
  has, and a palette background above 255 with background gamma "file" (out-of-bounds table read). The cases avoid them.
- The simplified API exists only on the C side (`simple_read`, `simple_write`); there is no Rust executor yet.
