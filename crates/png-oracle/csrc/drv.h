/* Plain-data interface between the Rust test code and the scripted C driver that runs a scenario against the
 * ORIGINAL libpng (png-oracle). Every struct has a #[repr(C)] twin in ../src/lib.rs (keep them in sync). The driver is
 * compiled once per variant (see ../build.rs); its entry points are drv_<variant>_{read,write,sread,swrite}. */
#ifndef DRV_H
#define DRV_H

#include <stddef.h>
#include <stdint.h>

typedef struct { const uint8_t *p; size_t n; } DBlob;

/* One scripted operation. `code` is an OP_* of ops.def; the meaning of i[]/d[]/blobs per op is documented in
 * docs/difftest.md ("op table"). */
typedef struct {
   int32_t code;
   int32_t nblobs;
   int64_t i[10];
   double d[10];
   const DBlob *blobs;
} DOp;

typedef struct { const DOp *ops; size_t n; } DOps;

/* ---- sequential / progressive read session ---- */
enum { RM_IMAGE = 0 /* png_read_png, arg = transforms */,
       RM_ROWS = 1  /* low-level; arg = row variant (RV_*), arg2 = rows per png_read_rows call (RV_ROWS) */,
       RM_PROG = 2  /* progressive; arg = bytes per png_process_data call (0: everything at once) */,
       RM_INFO = 3  /* png_read_info only (+ optional png_read_end) */ };
enum { RV_ROW = 0 /* png_read_row(row, NULL) */, RV_ROW_DISPLAY = 1 /* (row, display) */, RV_DISPLAY_ONLY = 2 /* (NULL, display) */,
       RV_SKIP = 3 /* (NULL, NULL) */, RV_ROWS = 4 /* png_read_rows(rows, NULL/display, n) */, RV_IMAGE = 5 /* png_read_image */ };
enum { RF_NO_END = 1, RF_END_NULL = 2, RF_END_SAME_INFO = 4, RF_START_IMAGE = 8, RF_VERBOSE = 16, RF_NO_UPDATE = 32,
       RF_PROG_ROWS_NULL = 64 /* progressive: do not combine rows into an image */ };

typedef struct {
   const uint8_t *data; size_t len;
   int32_t mode, flags;
   int64_t arg, arg2;
   int32_t sig_skip;       /* bytes of signature "already read" by the application (png_set_sig_bytes) */
   DOps pre;               /* before png_read_info (png_struct options) */
   DOps post;              /* after png_read_info, before png_read_update_info (transforms) */
} DReadCase;

/* ---- write session ---- */
enum { WM_ROWS = 0, WM_IMAGE = 1, WM_PNG = 2 /* arg = transforms */, WM_ROWS_BULK = 3 /* arg = rows per png_write_rows */ };
enum { WF_NO_END = 1, WF_END_NULL = 2, WF_VERBOSE = 4, WF_NO_IHDR = 8 /* skip png_set_IHDR (error path) */,
       WF_INFO_AS_END = 16 /* png_write_end(info) with the main info */, WF_PIX_MISSING = 32 /* last row buffer absent */ };

typedef struct {
   uint32_t width, height;
   int32_t color_type, bit_depth, interlace, compression, filter;
   int32_t mode, flags;
   int64_t arg;
   const uint8_t *pix; size_t pix_len;   /* height rows of `row_stride` bytes (user layout) */
   size_t row_stride;
   DOps png_ops;           /* png_struct set-up, before png_write_info */
   DOps info_ops;          /* info_ptr set-up, before png_write_info */
   DOps after_ops;         /* after png_write_info (png_write_chunk, flush ...) */
   DOps row_ops;           /* i[0] = apply after this many png_write_row calls (across passes) */
   DOps end_ops;           /* end_info set-up, before png_write_end */
} DWriteCase;

/* ---- simplified API ---- */
typedef struct {
   const uint8_t *data; size_t len;
   uint32_t format;        /* 0xFFFFFFFF: keep the native format */
   uint32_t set_flags;     /* 0xFFFFFFFF: leave image.flags */
   int32_t bg_mode;        /* 0 none (NULL), 1 colour */
   uint8_t bg[3];
   int32_t stride_mode;    /* 0: 0, 1: tight, 2: negative, 3: padded (+7 samples) */
   int32_t version_bad;
   int32_t no_colormap;
   int32_t two_pass;       /* begin_read again after finishing (image re-use) */
   int32_t verbose;
   int32_t source;         /* 0 memory, 1 stdio (fmemopen) */
} DSimpleRead;

typedef struct {
   uint32_t width, height, format, flags;
   uint32_t colormap_entries;
   int32_t convert_to_8bit;
   int32_t stride_mode;    /* 0: 0, 1: tight, 2: negative, 3: padded */
   int32_t mem_mode;       /* 0: size then write; 1: too-small buffer; 2: NULL memory (count only) */
   int32_t version_bad;
   int32_t api;            /* 0 memory, 1 stdio (open_memstream) */
   const uint8_t *buffer; size_t buffer_len;
   const uint8_t *colormap; size_t colormap_len;
} DSimpleWrite;

#define DRV_CAT_(a, b) a##b
#define DRV_CAT(a, b) DRV_CAT_(a, b)
#define DRV_FN(name) DRV_CAT(DRV_CAT(drv_, DRV_V), DRV_CAT(_, name))

/* Entry points (variant tag DRV_V). Every returned buffer is malloc()ed; the caller free()s it. */
uint8_t *DRV_FN(read)(const DReadCase *, size_t *outlen);
uint8_t *DRV_FN(write)(const DWriteCase *, size_t *tracelen, uint8_t **bytes, size_t *byteslen);
uint8_t *DRV_FN(sread)(const DSimpleRead *, size_t *outlen);
uint8_t *DRV_FN(swrite)(const DSimpleWrite *, size_t *tracelen, uint8_t **bytes, size_t *byteslen);

#endif
