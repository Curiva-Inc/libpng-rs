/* Reference harness for the simplified read API: runs the ORIGINAL libpng 1.6.59 over a matrix of
 * (file, format, background, stride, flags) cases and prints one result line per case.  The Rust test
 * (tests/simplified_read.rs) produces the same lines with rs-libpng and compares them.
 *
 * usage: simpread_ref <list-file> <method> <matrix>
 *   list-file: one PNG path per line
 *   method:    0 = memory, 1 = file name, 2 = stdio (FILE*) ; 3 = memory truncated (see below)
 *   matrix:    0 = quick, 1 = full
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <png.h>

static unsigned long long fnv(const unsigned char *p, size_t n)
{
   unsigned long long h = 1469598103934665603ULL;
   size_t i;
   for (i = 0; i < n; ++i) { h ^= p[i]; h *= 1099511628211ULL; }
   return h;
}

static void hexmsg(const png_image *im, char *out)
{
   int i;
   for (i = 0; i < 64; ++i) sprintf(out + 2 * i, "%02x", (unsigned char)im->message[i]);
}

static void show(const char *tag, const png_image *im, int ret)
{
   char hex[130];
   hexmsg(im, hex);
   printf("%s=%d w=%u h=%u fmt=%u fl=%u cme=%u woe=%u op=%d msg=%s", tag, ret, im->width, im->height, im->format,
       im->flags, im->colormap_entries, im->warning_or_error, im->opaque != NULL, hex);
}

static unsigned char *slurp(const char *name, size_t *size)
{
   FILE *f = fopen(name, "rb");
   unsigned char *buf;
   long n;
   if (!f) return NULL;
   fseek(f, 0, SEEK_END); n = ftell(f); fseek(f, 0, SEEK_SET);
   buf = malloc(n > 0 ? n : 1);
   if (fread(buf, 1, n, f) != (size_t)n) { fclose(f); free(buf); return NULL; }
   fclose(f);
   *size = n;
   return buf;
}

static int begin(png_image *im, int method, const char *name, const unsigned char *mem, size_t size, FILE **fp)
{
   memset(im, 0, sizeof *im);
   im->version = PNG_IMAGE_VERSION;
   *fp = NULL;
   switch (method)
   {
      case 0: case 3: return png_image_begin_read_from_memory(im, mem, size);
      case 1: return png_image_begin_read_from_file(im, name);
      default:
         *fp = fopen(name, "rb");
         return png_image_begin_read_from_stdio(im, *fp);
   }
}

int main(int argc, char **argv)
{
   char line[4096];
   FILE *list = fopen(argv[1], "r");
   int method = atoi(argv[2]);
   int full = atoi(argv[3]);

   while (fgets(line, sizeof line, list))
   {
      size_t size, mem_size;
      unsigned char *mem;
      png_image im;
      FILE *fp;
      int ret;
      char *nl = strchr(line, '\n');
      static const png_color bgs[4] = { {0,0,0}, {48,144,208}, {119,119,119}, {255,255,255} };
      /* combos: (bg, stride, flags) */
      static const int qcombos[][3] = { {0,0,0} };
      static const int fcombos[][3] = { {0,0,0},{1,0,0},{2,0,0},{3,0,0},{0,1,0},{0,2,0},{0,3,0},{1,3,0},{0,0,1},{1,0,1},{2,0,1},{0,3,1} };
      const int (*combos)[3] = full ? fcombos : qcombos;
      int ncombos = full ? 12 : 1;
      int fmt, c;
      if (nl) *nl = 0;
      mem = slurp(line, &size);
      if (!mem) { printf("%s unreadable\n", line); continue; }
      mem_size = size;
      if (method == 3) mem_size = size / 2; /* truncated */

      /* The begin result for this file */
      ret = begin(&im, method, line, mem, mem_size, &fp);
      printf("%s B ", line); show("begin", &im, ret); printf("\n");
      if (!ret) { if (fp) fclose(fp); png_image_free(&im); free(mem); continue; }
      png_image_free(&im);
      if (fp) fclose(fp);

      for (fmt = 0; fmt < 128; ++fmt)
      for (c = 0; c < ncombos; ++c)
      {
         int bg = combos[c][0], sm = combos[c][1], fl = combos[c][2];
         png_image im2;
         FILE *fp2;
         png_int_32 stride;
         unsigned char *buf, *cmap = NULL;
         size_t bufsize, cmapsize = 0;
         png_uint_32 rs;
         int r2, r3;
         char hdr[128];

         r2 = begin(&im2, method, line, mem, mem_size, &fp2);
         if (!r2) { printf("UNEXPECTED begin failure\n"); abort(); }
         im2.format = fmt;
         if (fl) im2.flags |= PNG_IMAGE_FLAG_16BIT_sRGB;
         rs = PNG_IMAGE_ROW_STRIDE(im2);
         switch (sm)
         {
            case 0: stride = 0; break;
            case 1: stride = (png_int_32)(rs + 3); break;
            case 2: stride = -(png_int_32)rs; break;
            default: stride = -(png_int_32)(rs + 5); break;
         }
         bufsize = PNG_IMAGE_BUFFER_SIZE(im2, (stride < 0 ? -stride : (stride == 0 ? (png_int_32)rs : stride)));
         buf = malloc(bufsize + 1);
         memset(buf, 0xA5, bufsize + 1);
         if ((fmt & PNG_FORMAT_FLAG_COLORMAP) != 0)
         {
            cmapsize = PNG_IMAGE_COLORMAP_SIZE(im2);
            cmap = malloc(cmapsize + 1);
            memset(cmap, 0xA5, cmapsize + 1);
         }
         sprintf(hdr, "%s F fmt=%d bg=%d sm=%d fl=%d", line, fmt, bg, sm, fl);
         r3 = png_image_finish_read(&im2, bg ? &bgs[bg] : NULL, buf, stride, cmap);
         printf("%s ", hdr);
         show("fin", &im2, r3);
         printf(" buf=%016llx cm=%016llx\n", fnv(buf, bufsize + 1), cmap ? fnv(cmap, cmapsize + 1) : 0ULL);
         free(buf); free(cmap);
         if (fp2) fclose(fp2);
      }
      free(mem);
   }
   return 0;
}
