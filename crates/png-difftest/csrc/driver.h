/* Plain-data interface between the Rust test code and the C-side driver that runs a scenario against the
 * original libpng. Every struct here has a #[repr(C)] twin in src/ffi.rs. */
#ifndef DIFFTEST_DRIVER_H
#define DIFFTEST_DRIVER_H

#include <stddef.h>
#include <stdint.h>

typedef struct { const uint8_t *p; size_t n; } DBlob;

typedef struct {
   int32_t code;     /* OP_* from ops.def */
   int32_t nblobs;
   int64_t i[10];
   double d[10];
   const DBlob *blobs;
} DOp;

/* read modes */
enum { RM_IMAGE = 0, RM_ROWS = 1, RM_PNG = 2, RM_PROG = 3, RM_INFO = 4 };

typedef struct {
   const uint8_t *data; size_t len;
   int32_t mode;
   int64_t arg;            /* RM_ROWS: variant; RM_PNG: transforms; RM_PROG: chunk size */
   int64_t arg2;
   int32_t sig_skip;       /* bytes of signature "already read" by the application */
   int32_t flags;          /* RF_* */
   const DOp *pre; size_t npre;    /* before png_read_info */
   const DOp *post; size_t npost;  /* after png_read_info, before png_read_update_info */
} DReadCase;

enum { RF_INTERLACE = 1, RF_NO_END = 2, RF_CORRUPT_OK = 4 };

typedef struct {
   uint32_t width, height;
   int32_t color_type, bit_depth, interlace, compression, filter;
   int32_t mode;           /* WM_* */
   int64_t arg;            /* WM_PNG: transforms; WM_ROWS_BULK: group size */
   int32_t flags;
   const uint8_t *pix; size_t pix_len;   /* height rows of `row_stride` bytes (user layout) */
   size_t row_stride;
   const DOp *png_ops; size_t npng;        /* png_struct set-up, before png_write_info */
   const DOp *info_ops; size_t ninfo;      /* info_ptr set-up, before png_write_info */
   const DOp *after_ops; size_t nafter;    /* after png_write_info */
   const DOp *row_ops; size_t nrow;        /* i[0] = after this many row calls */
   const DOp *end_ops; size_t nend;        /* end_info set-up, before png_write_end */
} DWriteCase;

enum { WM_ROWS = 0, WM_IMAGE = 1, WM_PNG = 2, WM_ROWS_BULK = 3, WM_NO_END = 4 };

typedef struct {
   const uint8_t *data; size_t len;
   uint32_t format;        /* 0xFFFFFFFF: keep the native format */
   uint32_t flags_set;     /* image.flags override (0xFFFFFFFF: leave) */
   int32_t bg_mode;        /* 0 none, 1 colour */
   uint8_t bg[3];
   int32_t stride_mode;    /* 0: 0, 1: tight, 2: negative, 3: padded (+7 samples) */
   int32_t version_bad;
   int32_t no_colormap;    /* pass NULL colormap even if the format needs one */
   int32_t two_pass;       /* begin_read twice? (re-use a finished image) */
} DSimpleRead;

typedef struct {
   uint32_t width, height, format, flags;
   uint32_t colormap_entries;
   int32_t convert_to_8bit;
   int32_t stride_mode;    /* 0: 0, 1: tight, 2: negative, 3: padded */
   int32_t mem_mode;       /* 0: size then write; 1: too-small buffer; 2: NULL memory (count only) */
   int32_t version_bad;
   int32_t api;            /* 0 memory, 1 stdio-to-memfile (png_image_write_to_stdio) */
   const uint8_t *buffer; size_t buffer_len;
   const uint8_t *colormap; size_t colormap_len;
} DSimpleWrite;

/* All entry points exist once per oracle variant under the name drv_<variant>_<fn>. */
#define DRV_DECL(V) \
   uint8_t *drv_##V##_read(const DReadCase *, size_t *outlen); \
   uint8_t *drv_##V##_write(const DWriteCase *, size_t *tracelen, uint8_t **bytes, size_t *byteslen); \
   uint8_t *drv_##V##_sread(const DSimpleRead *, size_t *outlen); \
   uint8_t *drv_##V##_swrite(const DSimpleWrite *, size_t *tracelen, uint8_t **bytes, size_t *byteslen); \
   uint8_t *drv_##V##_zdeflate(int level, int method, int wbits, int memlevel, int strategy, const uint8_t *in, size_t inlen, size_t chunk, int flush, size_t *outlen); \
   uint8_t *drv_##V##_zinflate(int wbits, const uint8_t *in, size_t inlen, size_t in_chunk, size_t out_chunk, int flush, int validate, size_t *outlen); \
   uint8_t *drv_##V##_zutil(int what, const uint8_t *in, size_t inlen, uint64_t a, uint64_t b, uint64_t c, size_t *outlen); \
   void drv_##V##_free(uint8_t *);

#endif
