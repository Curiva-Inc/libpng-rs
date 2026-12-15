/* Differential harness for the progressive reader (pngpread.c): feeds each file in several chunk sizes through
 * png_process_data against the ORIGINAL C libpng and prints an event log that tests/pread_diff.rs reproduces with
 * the Rust port.  usage: pread_harness <flags> <file>...   (flags: see APPLY below) */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>
#include <stdint.h>
#include "png.h"

static const size_t chunk_sizes[] = {1, 2, 7, 64, 1000, 0 /* whole */};

struct state {
   unsigned flags;
   int passes;
   size_t rowbytes;
   png_uint_32 height;
   int interlaced;
   int done;
   unsigned char *full;
};

static uint64_t fnv(const unsigned char *p, size_t n)
{
   uint64_t h = 1469598103934665603ULL;
   size_t i;
   for (i = 0; i < n; i++) { h ^= p[i]; h *= 1099511628211ULL; }
   return h;
}

static void error_fn(png_structp png, png_const_charp msg)
{
   printf("E %s\n", msg);
   longjmp(png_jmpbuf(png), 1);
}

static void warning_fn(png_structp png, png_const_charp msg)
{
   (void)png;
   printf("W %s\n", msg);
}

static void apply(png_structp png, unsigned flags)
{
   if (flags & 0x002) png_set_expand(png);
   if (flags & 0x004) png_set_strip_16(png);
   if (flags & 0x008) png_set_packing(png);
   if (flags & 0x010) png_set_bgr(png);
   if (flags & 0x020) png_set_gray_to_rgb(png);
   if (flags & 0x040) png_set_filler(png, 0xff, PNG_FILLER_AFTER);
   if (flags & 0x080) png_set_swap(png);
   if (flags & 0x100) png_set_packswap(png);
   if (flags & 0x200) png_set_scale_16(png);
   if (flags & 0x400) png_set_invert_alpha(png);
}

static void info_cb(png_structp png, png_infop info)
{
   struct state *st = (struct state *)png_get_progressive_ptr(png);
   png_uint_32 w, h;
   int bd, ct, il, comp, filt;

   png_get_IHDR(png, info, &w, &h, &bd, &ct, &il, &comp, &filt);
   printf("I %u %u %d %d %d %d %d %u\n", (unsigned)w, (unsigned)h, bd, ct, il, comp, filt,
       (unsigned)png_get_valid(png, info, 0xffffffffU));
   st->passes = 1;
   if (st->flags & 1) st->passes = png_set_interlace_handling(png);
   apply(png, st->flags);
   png_read_update_info(png, info);
   st->rowbytes = png_get_rowbytes(png, info);
   st->height = h;
   st->interlaced = il != 0;
   printf("U %u %u %u %u %u\n", (unsigned)st->rowbytes, png_get_channels(png, info), png_get_bit_depth(png, info),
       png_get_color_type(png, info), st->passes);
   st->full = calloc(st->rowbytes * h + 16, 1);
}

static void row_cb(png_structp png, png_bytep new_row, png_uint_32 row_num, int pass)
{
   struct state *st = (struct state *)png_get_progressive_ptr(png);
   if (new_row == NULL)
   {
      printf("R %u %d NULL\n", (unsigned)row_num, pass);
      return;
   }
   printf("R %u %d %u %016llx\n", (unsigned)row_num, pass, (unsigned)st->rowbytes,
       (unsigned long long)fnv(new_row, st->rowbytes));
   if ((!st->interlaced || (st->flags & 1)) && row_num < st->height)
      png_progressive_combine_row(png, st->full + (size_t)row_num * st->rowbytes, new_row);
}

static void end_cb(png_structp png, png_infop info)
{
   struct state *st = (struct state *)png_get_progressive_ptr(png);
   (void)info;
   st->done = 1;
   printf("END %016llx\n", (unsigned long long)fnv(st->full, st->rowbytes * st->height));
}

static void run(unsigned flags, const char *name, const unsigned char *data, size_t len, size_t chunk)
{
   struct state st;
   png_structp png;
   png_infop info;
   size_t pos = 0;
   png_unknown_chunkp unk;
   png_textp text;
   int ntext = 0, nunk;
   png_colorp pal;
   int npal = 0;
   png_bytep trans;
   int ntrans = 0;
   png_color_16p tcol;

   memset(&st, 0, sizeof st);
   st.flags = flags;
   printf("CASE %s %zu %x\n", name, chunk, flags);
   png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, error_fn, warning_fn);
   info = png_create_info_struct(png);
   if (flags & 0x800) png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_ALWAYS, NULL, 0);
   if (flags & 0x1000) png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_IF_SAFE, NULL, 0);
   if (setjmp(png_jmpbuf(png)) == 0)
   {
      png_set_progressive_read_fn(png, &st, info_cb, row_cb, end_cb);
      while (pos < len)
      {
         size_t n = chunk == 0 ? len - pos : (len - pos < chunk ? len - pos : chunk);
         png_process_data(png, info, (png_bytep)data + pos, n);
         pos += n;
      }
      printf("FED %zu\n", pos);
   }
   /* final info state */
   png_get_text(png, info, &text, &ntext);
   nunk = png_get_unknown_chunks(png, info, &unk);
   png_get_PLTE(png, info, &pal, &npal);
   png_get_tRNS(png, info, &trans, &ntrans, &tcol);
   printf("F %u %d %d %d %d %u\n", (unsigned)png_get_valid(png, info, 0xffffffffU), ntext, npal, ntrans, nunk,
       (unsigned)png_get_image_width(png, info));
   free(st.full);
   png_destroy_read_struct(&png, &info, NULL);
}

int main(int argc, char **argv)
{
   unsigned flags;
   int i;
   if (argc < 3) return 2;
   flags = (unsigned)strtoul(argv[1], NULL, 16);
   for (i = 2; i < argc; i++)
   {
      FILE *f = fopen(argv[i], "rb");
      unsigned char *buf;
      long n;
      size_t k;
      if (f == NULL) { fprintf(stderr, "cannot open %s\n", argv[i]); return 1; }
      fseek(f, 0, SEEK_END); n = ftell(f); fseek(f, 0, SEEK_SET);
      buf = malloc((size_t)n + 1);
      if (fread(buf, 1, (size_t)n, f) != (size_t)n) return 1;
      fclose(f);
      for (k = 0; k < sizeof chunk_sizes / sizeof chunk_sizes[0]; k++)
         run(flags, argv[i], buf, (size_t)n, chunk_sizes[k]);
      free(buf);
   }
   return 0;
}
