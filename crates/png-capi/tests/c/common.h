/* Shared helpers of the png-capi C test programs (compiled against the original png.h, linked to libpng_capi.a). */
#ifndef PNG_CAPI_TEST_COMMON_H
#define PNG_CAPI_TEST_COMMON_H
#include <png.h>
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(c)                                                                                         \
   do {                                                                                                  \
      if (!(c)) {                                                                                        \
         fprintf(stderr, "CHECK failed: %s (%s:%d)\n", #c, __FILE__, __LINE__);                          \
         exit(1);                                                                                        \
      }                                                                                                  \
   } while (0)

/* ---- memory buffer I/O ------------------------------------------------------------------------------ */
typedef struct {
   unsigned char *data;
   size_t len, cap, pos;
   int flushes;
   int writes;
   int fail_after_writes; /* >0: the Nth write callback longjmps (direct longjmp) */
   int error_after_writes; /* >0: the Nth write callback calls png_error */
} membuf;

static void mb_free(membuf *m)
{
   free(m->data);
   memset(m, 0, sizeof *m);
}

static void mb_write(png_structp png, png_bytep d, size_t n)
{
   membuf *m = (membuf *)png_get_io_ptr(png);
   m->writes++;
   if (m->fail_after_writes > 0 && m->writes == m->fail_after_writes)
      longjmp(png_jmpbuf(png), 7);
   if (m->error_after_writes > 0 && m->writes == m->error_after_writes)
      png_error(png, "write callback error");
   if (m->len + n > m->cap) {
      size_t c = m->cap ? m->cap * 2 : 4096;
      while (c < m->len + n) c *= 2;
      m->data = (unsigned char *)realloc(m->data, c);
      m->cap = c;
   }
   memcpy(m->data + m->len, d, n);
   m->len += n;
}

static void mb_flush(png_structp png)
{
   ((membuf *)png_get_io_ptr(png))->flushes++;
}

static void mb_read(png_structp png, png_bytep d, size_t n)
{
   membuf *m = (membuf *)png_get_io_ptr(png);
   if (m->pos + n > m->len)
      png_error(png, "Read Error");
   memcpy(d, m->data + m->pos, n);
   m->pos += n;
}

/* ---- counting allocator ----------------------------------------------------------------------------- */
typedef struct {
   long allocs, frees, live;
} memstat;

static void *cnt_malloc(png_structp png, png_alloc_size_t n)
{
   memstat *s = (memstat *)png_get_mem_ptr(png);
   void *p = malloc(n);
   if (p) {
      s->allocs++;
      s->live++;
   }
   return p;
}

static void cnt_free(png_structp png, void *p)
{
   memstat *s = (memstat *)png_get_mem_ptr(png);
   if (p) {
      s->frees++;
      s->live--;
   }
   free(p);
}

/* ---- images ----------------------------------------------------------------------------------------- */
typedef struct {
   png_uint_32 w, h;
   int color_type, bit_depth, channels;
   size_t rowbytes;
   png_byte *buf;
   png_bytep *rows;
   png_color palette[256];
   int npal;
} img;

static unsigned rng_state = 12345;
static unsigned rng(void)
{
   rng_state = rng_state * 1664525u + 1013904223u;
   return rng_state >> 8;
}

static int channels_of(int ct)
{
   switch (ct) {
      case PNG_COLOR_TYPE_GRAY: return 1;
      case PNG_COLOR_TYPE_PALETTE: return 1;
      case PNG_COLOR_TYPE_GRAY_ALPHA: return 2;
      case PNG_COLOR_TYPE_RGB: return 3;
      default: return 4;
   }
}

/* Deterministic pseudo-random image with smooth parts (so every filter type gets picked) and zero padding bits. */
static void img_make(img *im, png_uint_32 w, png_uint_32 h, int ct, int bd)
{
   png_uint_32 y;
   size_t x;
   im->w = w;
   im->h = h;
   im->color_type = ct;
   im->bit_depth = bd;
   im->channels = channels_of(ct);
   im->rowbytes = ((size_t)w * im->channels * bd + 7) / 8;
   im->buf = (png_byte *)calloc(im->rowbytes * h, 1);
   im->rows = (png_bytep *)malloc(sizeof(png_bytep) * h);
   for (y = 0; y < h; y++) {
      png_bytep r = im->buf + y * im->rowbytes;
      im->rows[y] = r;
      for (x = 0; x < im->rowbytes; x++)
         r[x] = (png_byte)((x * 3 + y * 5) + ((y % 7 == 3) ? (rng() & 0xff) : 0));
      if (bd < 8) {
         size_t bits = (size_t)w * im->channels * bd;
         if (bits & 7)
            r[im->rowbytes - 1] &= (png_byte)(0xff << (8 - (bits & 7)));
      }
   }
   im->npal = 0;
   if (ct == PNG_COLOR_TYPE_PALETTE) {
      int n = 1 << bd, i;
      im->npal = n;
      for (i = 0; i < n; i++) {
         im->palette[i].red = (png_byte)(i * 7);
         im->palette[i].green = (png_byte)(255 - i * 3);
         im->palette[i].blue = (png_byte)(i * 11 + 1);
      }
   }
}

static void img_free(img *im)
{
   free(im->buf);
   free(im->rows);
   memset(im, 0, sizeof *im);
}

static int img_equal(const img *a, const png_bytep *rows)
{
   png_uint_32 y;
   for (y = 0; y < a->h; y++)
      if (memcmp(a->rows[y], rows[y], a->rowbytes) != 0) {
         fprintf(stderr, "row %u differs\n", (unsigned)y);
         return 0;
      }
   return 1;
}

static png_bytep *alloc_rows(png_uint_32 h, size_t rowbytes, png_byte **store)
{
   png_uint_32 y;
   png_bytep *rows = (png_bytep *)malloc(sizeof(png_bytep) * h);
   *store = (png_byte *)calloc(rowbytes * h, 1);
   for (y = 0; y < h; y++) rows[y] = *store + y * rowbytes;
   return rows;
}

#endif
