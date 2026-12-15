/* Unit-level differential harness for the pure row functions of pngrutil.c: png_read_filter_row,
 * png_do_read_interlace and png_combine_row (built against the original sources). Output is a text trace that
 * the Rust side (tests/read_diff.rs, read_unit_matches_c_original) reproduces exactly. */
#include "pngpriv.h"
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

static uint32_t st = 12345;
static uint32_t rnd(void) { st = st * 1664525u + 1013904223u; return st >> 8; }

static uint64_t fnv(const unsigned char *b, size_t n)
{
   uint64_t h = 1469598103934665603ULL;
   size_t i;
   for (i = 0; i < n; i++) { h ^= b[i]; h *= 1099511628211ULL; }
   return h;
}

static void err_fn(png_structp p, png_const_charp m)
{
   printf("E %s\n", m);
   longjmp(png_jmpbuf(p), 1);
}
static void warn_fn(png_structp p, png_const_charp m) { (void)p; (void)m; }

static const unsigned depths[] = {1, 2, 4, 8, 16, 24, 32, 48, 64};
#define ND 9

static void fill(unsigned char *b, size_t n) { size_t i; for (i = 0; i < n; i++) b[i] = (unsigned char)rnd(); }

int main(void)
{
   png_structp p = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, err_fn, warn_fn);
   unsigned char row[1024], prev[1024], dp[1024], sp[1024];
   unsigned d, w, f, pass, k, tr, disp, il;
   png_struct *pp = (png_struct *)p;

   /* png_read_filter_row */
   for (d = 0; d < ND; d++)
      for (w = 1; w <= 40; w += (w < 20 ? 1 : 7))
         for (f = 1; f <= 4; f++)
            for (k = 0; k < 3; k++) {
               png_row_info ri;
               memset(&ri, 0, sizeof ri);
               ri.width = w; ri.pixel_depth = (png_byte)depths[d];
               ri.rowbytes = PNG_ROWBYTES(depths[d], w);
               pp->pixel_depth = (png_byte)depths[d];
               pp->read_filter[0] = NULL;
               fill(row, sizeof row); fill(prev, sizeof prev);
               png_read_filter_row(pp, &ri, row, prev, (int)f);
               printf("F d=%u w=%u f=%u k=%u %016llx\n", depths[d], w, f, k, (unsigned long long)fnv(row, sizeof row));
            }

   /* png_do_read_interlace */
   for (d = 0; d < ND; d++)
      for (pass = 0; pass < 6; pass++)
         for (w = 1; w <= 40; w++)
            for (tr = 0; tr < 2; tr++) {
               png_row_info ri;
               png_uint_32 pw = PNG_PASS_COLS(w, pass);
               if (pw == 0) continue;
               memset(&ri, 0, sizeof ri);
               ri.width = pw; ri.pixel_depth = (png_byte)depths[d];
               ri.rowbytes = PNG_ROWBYTES(depths[d], pw);
               fill(row, sizeof row);
               png_do_read_interlace(&ri, row, (int)pass, tr ? PNG_PACKSWAP : 0);
               printf("L d=%u pass=%u w=%u tr=%u rw=%u rb=%zu %016llx\n", depths[d], pass, w, tr, (unsigned)ri.width, ri.rowbytes,
                      (unsigned long long)fnv(row, sizeof row));
            }

   /* png_combine_row */
   for (d = 0; d < ND + 3; d++) {
      unsigned depth = d < ND ? depths[d] : (d == ND ? 12 : (d == ND + 1 ? 20 : 8));
      for (pass = 0; pass < 7; pass++)
         for (w = 1; w <= 30; w++)
            for (il = 0; il < 2; il++)
               for (tr = 0; tr < 4; tr++)
                  for (disp = 0; disp < 3; disp++) {
                     png_uint_32 trf = 0;
                     size_t rb = PNG_ROWBYTES(depth, w);
                     int display = (int)disp - 1;
                     if (tr & 1) trf |= PNG_INTERLACE;
                     if (tr & 2) trf |= PNG_PACKSWAP;
                     if (d == ND + 2 && (w & 1)) continue; /* the info_rowbytes mismatch case, every other width */
                     fill(sp, sizeof sp); fill(dp, sizeof dp);
                     pp->row_buf = sp - 1; /* row_buf + 1 == sp */
                     pp->transformed_pixel_depth = (png_byte)depth;
                     pp->width = w;
                     pp->pass = (png_byte)pass;
                     pp->interlaced = (png_byte)il;
                     pp->transformations = trf;
                     pp->info_rowbytes = (d == ND + 2) ? rb + 1 : 0;
                     if (setjmp(png_jmpbuf(p))) { printf("X\n"); continue; }
                     png_combine_row(pp, dp, display);
                     printf("C d=%u pass=%u w=%u il=%u tr=%u disp=%d %016llx\n", depth, pass, w, il, tr, display,
                            (unsigned long long)fnv(dp, sizeof dp));
                  }
   }
   (void)k;
   png_destroy_read_struct(&p, NULL, NULL);
   return 0;
}
