# Deviations from the C original

Everything here was found by differential tests against the pinned C (libpng 1.6.59, zlib 1.3.1). The port is
bit-identical on all well-defined behaviour tested; the items below are the places where it is not, or where the
comparison itself needed care. In-source markers are `// DEVIATION:`.

## Library (`rs-libpng`, `rs-zlib`)

* **Defensive checks instead of undefined behaviour.** Where C reads or writes out of bounds because the application
  broke the API contract, Rust returns an error (never panics): `png_write_rows`/`png_write_image` with a missing row
  (`write.rs`), a too short user row (`write.rs`), NULL `row_pointers` (`write.rs`), destination rows too short in
  `png_read_row` (`rrow.rs`, `read.rs`), `pread.rs` buffer-size wrap-around cases, undersized colour-map and image
  buffers in the simplified API (`simplified/read.rs`, `simplified/write.rs`: the Rust API checks the buffer length
  before the colormap argument, C trusts the caller), `memory_bytes` is `min(*memory_bytes, memory.len())`.
* **`png_do_shift` with `shift_dec == 0`** (an sBIT of 0): C loops forever; Rust stops (`wtran.rs`).
* **Warning callbacks that `longjmp`** (C ABI only): the jump is recorded and raised at the next API boundary
  instead of from inside the warning call (`Png.pending_jump`, `png-capi`).
* **User allocator hooks** are modelled by `Png.alloc_limit` in the safe core; the C ABI layer (`png-capi`) honours
  `png_create_*_struct_2` memory callbacks.
* **SIMD.** NEON and SSE2 filter/palette code is ported with intrinsics; MIPS MSA/MMI, POWER VSX, LoongArch LSX and
  RISC-V RVV are ported as scalar *lane models* (they are checked against the scalar reference on this aarch64 host, not
  executed on their own hardware). Environment variable switch for forcing scalar code is Rust-only.
* **zlib.** Allocation-failure paths (`Z_MEM_ERROR` from `zalloc`) are not ported in `inflate`; `inflateBack` owns its
  window (`2^windowBits` bytes) and the C ABI copies output into the caller's window; `close(fd)` errors in `gzclose`
  cannot be observed (`gzfile.rs`); the Rust `deflatePrime` is only differentially tested when no output is pending
  because C's behaviour there depends on the memory layout of the pending buffer.

## C ABI (`png-capi`, `zlib-capi`)

* The core never `longjmp`s; it returns `Err` to the exported function which drops all Rust destructors and raises
  with the C shim (`csrc/png_rs_shim.c`). A callback that jumps directly with `longjmp(png_jmpbuf(..))` skips the shim
  wrapper frames: the guard stack is trimmed on the next API entry, the skipped Rust frames leak, and the struct must be
  destroyed afterwards (the usual C pattern). No test found a case where this differs from C.
* `png_read_png` goes through the core's own row storage; rows pre-set with `png_set_rows` are copied in afterwards
  (same result as C, different memory use). A NULL row pointer in `png_write_row` becomes an empty slice.
* `png_set_filter_heuristics*` are exported as no-ops, exactly like the C (`pngwrite.c`).
* The cdylib does not export the `png_rs_*` shim symbols (they are in the staticlib only).

## Ported programs (`png-tools`, `png-progs`)

Programs reproduce stdout, stderr, exit status and output bytes of the C programs on every compared input, except:

* **Upstream sources that do not compile as shipped.** `makepng.c` (missing `if (colors[0] == 0)` before an
  `else switch`), `tarith.c` (includes `pngpriv.h` twice, needs three internal symbols), `readpng.c`, `readppm.c`,
  `wpng.c` (do not compile). The tests build patched copies; the Rust ports implement the intended behaviour.
  `readpng2.c` as shipped always fails its init (`png_set_keep_unknown_chunks` with an invalid keep value); the Rust port
  reproduces that and exposes the repaired variant as `init_intended`.
* **Undefined behaviour / hangs in C.** `genpng` with `8*width` wrapping to 0 (C divides by zero, the oracle build
  segfaults; Rust exits 1 with the "too big" message); `wpng`/`readppm` loop forever in C on a header consisting only of
  `#` comment lines at EOF (Rust stops); `pnm2png` returns "Out of memory" above 4 GiB; `simpleover` keeps its sprite in
  memory, skips accesses C makes out of bounds and caps allocations at 4 GiB; `pngpixel` reads past the row as 0;
  `checksum-icc` on files shorter than 132 bytes zeroes the header (C reads uninitialised memory) and on a missing file
  the port sends itself SIGSEGV like the C `fclose(NULL)`; `fakepng` exits 141 on a failed write where C dies of
  SIGPIPE; `makepng` zero-initialises its row buffer; `pngimage` uses a zeroed 16-byte `sig_bits`.
* **`pngfix` runs forever writing `--out`** on some mutated streams, in C *and* in Rust (same behaviour); the tests
  treat "both hit the 15 s timeout / 8 MiB file cap" as equal.
* **`pngvalid`.** libpng's allocation pool is not intercepted, so `--memory` statistics print zeros; `store_seed` is not
  advanced by allocations, so the random background colours of the `--gamma-background*` families differ from C and only
  the verdict/exit status is compared for those; `invert_mono` is not compiled into the default config (same in C).
* **`pngtest`.** The `PNG_DEBUG` memory-tracking block (`png_debug_malloc`) is not ported (the reference build does not
  compile it). `timepng` has no deterministic mode in C; the timing line is normalised in the test.
* **GUI programs.** `rpng-x`, `rpng2-x`, `rpng-win`, `rpng2-win` and `contrib/visupng` need X11/Win32 and are not
  ported; their decoding libraries (`readpng`, `readpng2`, `readppm`) are, with a headless driver.
* **`contrib/pngminim`** holds only makefiles/config: the Rust side is a feature-set smoke test (see `docs/status.md`).
* **Environment determinism.** The C programs read uninitialised `malloc` memory in places; the tests run both sides with
  `GLIBC_TUNABLES=glibc.malloc.tcache_count=0:glibc.malloc.perturb=255` (progs) or a zeroing allocator (read harness) so
  that the oracle is deterministic.

## Differential-test avoidances (C undefined behaviour or order-of-evaluation)

Some inputs are deliberately avoided because the C result is not defined: count arguments larger than the supplied
buffer, a PLTE set after a larger-palette hIST (C writes uninitialised heap), both `cLLI` values overflowing at once (C
argument evaluation order), palette background indices > 255 (C reads the gamma table out of bounds).
