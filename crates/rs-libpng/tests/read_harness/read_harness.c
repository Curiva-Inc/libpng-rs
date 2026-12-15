/* Differential harness for the read path (pngread.c / pngrutil.c row side) of rs-libpng.
 *
 * Usage: read_harness <case-list-file>
 * Each case line: <mode> <flags> <transforms> <trunc_mode> <path>
 *   mode:   png   = png_read_png(transforms), dump row_pointers
 *           rows  = png_read_info + transforms + png_read_row loop (flags select variants)
 * Output is a deterministic text trace that the Rust side reproduces exactly.
 */
#include <png.h>
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

static void err_fn(png_structp p, png_const_charp m)
{
   printf("E %s\n", m);
   longjmp(png_jmpbuf(p), 1);
}

static void warn_fn(png_structp p, png_const_charp m)
{
   (void)p;
   printf("W %s\n", m);
}

/* png_read_png() allocates its row buffers with png_malloc(), i.e. uninitialised memory, and png_combine_row()
 * preserves the destination's pad bits beyond the image width (end_mask), so the C output of 1/2/4-bit images with
 * a partial last byte depends on the heap history of the harness process.  Make the allocator zeroing so the oracle
 * is deterministic; the Rust port models png_malloc'd memory as zero-filled Vec. */
static png_voidp zmalloc_fn(png_structp p, png_alloc_size_t n)
{
   (void)p;
   return calloc(1, n ? n : 1);
}

static void zfree_fn(png_structp p, png_voidp ptr)
{
   (void)p;
   free(ptr);
}

typedef struct { const unsigned char *data; size_t len, pos; } membuf;

static void read_fn(png_structp p, png_bytep out, size_t n)
{
   membuf *m = (membuf *)png_get_io_ptr(p);
   if (m->len - m->pos < n)
      png_error(p, "Read Error");
   memcpy(out, m->data + m->pos, n);
   m->pos += n;
}

static void status_fn(png_structp p, png_uint_32 row, int pass)
{
   (void)p;
   printf("S %u %d\n", (unsigned)row, pass);
}

static uint64_t fnv(const unsigned char *b, size_t n)
{
   uint64_t h = 1469598103934665603ULL;
   size_t i;
   for (i = 0; i < n; i++) { h ^= b[i]; h *= 1099511628211ULL; }
   return h;
}

static void dump_info(png_structp p, png_infop info, const char *tag)
{
   png_uint_32 w, h; int bd, ct, il, cm, ft;
   png_colorp pal; int npal = 0; png_bytep ta; int nt = 0; png_color_16p tv;
   png_get_IHDR(p, info, &w, &h, &bd, &ct, &il, &cm, &ft);
   printf("I %s %u %u bd=%d ct=%d il=%d cm=%d ft=%d ch=%d rb=%zu valid=%x\n", tag, (unsigned)w, (unsigned)h, bd, ct, il, cm, ft,
          (int)png_get_channels(p, info), png_get_rowbytes(p, info), (unsigned)png_get_valid(p, info, 0xffffffffU));
   if (png_get_PLTE(p, info, &pal, &npal))
      printf("I PLTE %d %llx\n", npal, (unsigned long long)fnv((unsigned char *)pal, (size_t)npal * 3));
   if (png_get_tRNS(p, info, &ta, &nt, &tv))
      printf("I tRNS %d\n", nt);
}

static unsigned lcg_state;

static void apply_transforms(png_structp p, png_infop info, unsigned t, unsigned extra)
{
   if (t & PNG_TRANSFORM_SCALE_16) png_set_scale_16(p);
   if (t & PNG_TRANSFORM_STRIP_16) png_set_strip_16(p);
   if (t & PNG_TRANSFORM_STRIP_ALPHA) png_set_strip_alpha(p);
   if (t & PNG_TRANSFORM_PACKING) png_set_packing(p);
   if (t & PNG_TRANSFORM_PACKSWAP) png_set_packswap(p);
   if (t & PNG_TRANSFORM_EXPAND) png_set_expand(p);
   if (t & PNG_TRANSFORM_INVERT_MONO) png_set_invert_mono(p);
   if (t & PNG_TRANSFORM_SHIFT) {
      if (png_get_valid(p, info, PNG_INFO_sBIT)) {
         png_color_8p sb;
         png_get_sBIT(p, info, &sb);
         png_set_shift(p, sb);
      }
   }
   if (t & PNG_TRANSFORM_BGR) png_set_bgr(p);
   if (t & PNG_TRANSFORM_SWAP_ALPHA) png_set_swap_alpha(p);
   if (t & PNG_TRANSFORM_SWAP_ENDIAN) png_set_swap(p);
   if (t & PNG_TRANSFORM_INVERT_ALPHA) png_set_invert_alpha(p);
   if (t & PNG_TRANSFORM_GRAY_TO_RGB) png_set_gray_to_rgb(p);
   if (t & PNG_TRANSFORM_EXPAND_16) png_set_expand_16(p);
   if (extra & 1) png_set_filler(p, 0xab, PNG_FILLER_AFTER);
   if (extra & 2) png_set_filler(p, 0xcd, PNG_FILLER_BEFORE);
   if (extra & 4) png_set_rgb_to_gray(p, 1, -1.0, -1.0);
   if (extra & 8) {
      png_color_16 bg;
      memset(&bg, 0, sizeof bg);
      bg.red = bg.green = bg.blue = bg.gray = 0x8080;
      png_set_gamma(p, 2.2, 0.45455);
      png_set_background(p, &bg, PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0);
   }
   if (extra & 16) png_set_gamma(p, 2.2, 0.45455);
   if (extra & 32) png_set_add_alpha(p, 0x7fff, PNG_FILLER_AFTER);
}

static void dump_row(unsigned idx, const unsigned char *r, size_t n)
{
   printf("R %u %016llx\n", idx, (unsigned long long)fnv(r, n));
}

static int pass_rows(png_uint_32 h, png_uint_32 w, int pass)
{
   static const int ystart[7] = {0, 0, 4, 0, 2, 0, 1}, yinc[7] = {8, 8, 8, 4, 4, 2, 2};
   static const int xstart[7] = {0, 4, 0, 2, 0, 1, 0}, xinc[7] = {8, 8, 4, 4, 2, 2, 1};
   int rows = (int)((h + yinc[pass] - 1 - ystart[pass]) / yinc[pass]);
   int cols = (int)((w + xinc[pass] - 1 - xstart[pass]) / xinc[pass]);
   return cols > 0 ? rows : 0;
}

static void run_case(const char *mode, unsigned flags, unsigned transforms, unsigned extra, const unsigned char *data, size_t len)
{
   membuf m;
   png_structp p;
   png_infop info, end_info = NULL;
   png_bytepp rows = NULL;
   png_uint_32 height = 0;
   size_t rowbytes = 0;
   unsigned char *volatile rowbuf = NULL, *volatile dspbuf = NULL;

   m.data = data; m.len = len; m.pos = 0;
   p = png_create_read_struct_2(PNG_LIBPNG_VER_STRING, NULL, err_fn, warn_fn, NULL, zmalloc_fn, zfree_fn);
   info = png_create_info_struct(p);
   if (flags & 0x80) end_info = png_create_info_struct(p);
   png_set_read_fn(p, &m, read_fn);
   if (flags & 0x100) png_set_read_status_fn(p, status_fn);
   if (setjmp(png_jmpbuf(p))) {
      printf("X\n");
      free(rowbuf); free(dspbuf);
      png_destroy_read_struct(&p, &info, &end_info);
      return;
   }
   if (strcmp(mode, "png") == 0) {
      png_read_png(p, info, (int)transforms, NULL);
      dump_info(p, info, "end");
      rows = png_get_rows(p, info);
      height = png_get_image_height(p, info);
      rowbytes = png_get_rowbytes(p, info);
      {
         png_uint_32 i;
         for (i = 0; i < height; i++) dump_row(i, rows[i], rowbytes);
      }
   } else {
      int passes = 1, total, i, pass;
      png_uint_32 w, h;
      png_read_info(p, info);
      dump_info(p, info, "info");
      png_get_IHDR(p, info, &w, &h, NULL, NULL, NULL, NULL, NULL);
      apply_transforms(p, info, transforms, extra);
      if (flags & 1) passes = png_set_interlace_handling(p);
      if (flags & 8) png_start_read_image(p); else png_read_update_info(p, info);
      if (flags & 8) { /* start_read_image does not update info; still dump */ }
      dump_info(p, info, "upd");
      rowbytes = png_get_rowbytes(p, info);
      rowbuf = (unsigned char *)malloc(rowbytes + 8);
      dspbuf = (unsigned char *)malloc(rowbytes + 8);
      if (flags & 1) total = (int)h * passes;
      else if (png_get_interlace_type(p, info) == PNG_INTERLACE_ADAM7) {
         total = 0;
         for (pass = 0; pass < 7; pass++) total += pass_rows(h, w, pass);
      } else total = (int)h;
      for (i = 0; i < total; i++) {
         memset(rowbuf, 0xaa, rowbytes + 8);
         memset(dspbuf, 0x55, rowbytes + 8);
         if (flags & 2) png_read_row(p, rowbuf, dspbuf);
         else if (flags & 4) png_read_row(p, NULL, dspbuf);
         else if (flags & 0x200) png_read_row(p, NULL, NULL);
         else png_read_row(p, rowbuf, NULL);
         if (!(flags & 0x200) && !(flags & 4)) dump_row((unsigned)i, rowbuf, rowbytes + 8);
         if (flags & (2 | 4)) dump_row((unsigned)i + 100000u, dspbuf, rowbytes + 8);
      }
      if (flags & 0x40) { /* skip png_read_end; destroy directly */ }
      else png_read_end(p, (flags & 0x80) ? end_info : ((flags & 0x20) ? NULL : info));
      dump_info(p, info, "fin");
   }
   free(rowbuf); free(dspbuf);
   png_destroy_read_struct(&p, &info, &end_info);
   printf("OK\n");
}

int main(int argc, char **argv)
{
   FILE *f;
   char line[8192];
   if (argc < 2) return 2;
   f = fopen(argv[1], "r");
   if (!f) return 2;
   while (fgets(line, sizeof line, f)) {
      char mode[16], path[4096];
      unsigned flags, transforms, extra;
      FILE *pf;
      unsigned char *data;
      long len;
      if (sscanf(line, "%15s %x %x %x %4095s", mode, &flags, &transforms, &extra, path) != 5) continue;
      pf = fopen(path, "rb");
      if (!pf) { printf("CASE %s\nNOFILE\n", line); continue; }
      fseek(pf, 0, SEEK_END); len = ftell(pf); fseek(pf, 0, SEEK_SET);
      data = (unsigned char *)malloc((size_t)len + 1);
      if (fread(data, 1, (size_t)len, pf) != (size_t)len) { fclose(pf); free(data); continue; }
      fclose(pf);
      line[strcspn(line, "\n")] = 0;
      printf("CASE %s\n", line);
      run_case(mode, flags, transforms, extra, data, (size_t)len);
      free(data);
      fflush(stdout);
   }
   fclose(f);
   (void)lcg_state;
   return 0;
}
