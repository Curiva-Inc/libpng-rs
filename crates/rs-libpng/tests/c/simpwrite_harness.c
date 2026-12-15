/* Differential harness for the simplified write API (png_image_write_to_memory / _to_stdio / _to_file).
 * Compiled by tests/simpwrite_oracle.rs against the pristine C libpng in oracle/libpng.
 * usage: harness <op> <format> <flags> <colormap_entries> <width> <height> <convert_to_8bit> <row_stride>
 *                <memsize|-1> <buffer-file|-> <colormap-file|-> <out-file> [version]
 * op: mem | mem_nullmem | stdio | file
 * Prints one line: ret=R memory_bytes=N woe=W msg=TEXT  (memory_bytes only for mem ops)
 */
#include <png.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static unsigned char *slurp(const char *name, size_t *len)
{
   FILE *f;
   unsigned char *b;
   long n;
   *len = 0;
   if (strcmp(name, "-") == 0) return NULL;
   f = fopen(name, "rb");
   if (!f) { fprintf(stderr, "cannot open %s\n", name); exit(2); }
   fseek(f, 0, SEEK_END); n = ftell(f); fseek(f, 0, SEEK_SET);
   b = malloc(n ? n : 1);
   if (n && fread(b, 1, n, f) != (size_t)n) exit(2);
   fclose(f);
   *len = n;
   return b;
}

int main(int argc, char **argv)
{
   png_image image;
   const char *op;
   size_t blen, clen;
   unsigned char *buf, *cmap;
   long memsize;
   int convert, ret;
   png_int_32 stride;
   png_alloc_size_t mb = 0;
   unsigned char *mem = NULL;

   if (argc < 13) { fprintf(stderr, "usage\n"); return 2; }
   op = argv[1];
   memset(&image, 0, sizeof image);
   image.version = PNG_IMAGE_VERSION;
   image.format = (png_uint_32)strtoul(argv[2], 0, 0);
   image.flags = (png_uint_32)strtoul(argv[3], 0, 0);
   image.colormap_entries = (png_uint_32)strtoul(argv[4], 0, 0);
   image.width = (png_uint_32)strtoul(argv[5], 0, 0);
   image.height = (png_uint_32)strtoul(argv[6], 0, 0);
   convert = atoi(argv[7]);
   stride = (png_int_32)strtol(argv[8], 0, 0);
   memsize = strtol(argv[9], 0, 0);
   buf = slurp(argv[10], &blen);
   cmap = slurp(argv[11], &clen);
   if (argc > 13) image.version = (png_uint_32)strtoul(argv[13], 0, 0);
   /* Pre-set a message/state so that "warning preserved" semantics are exercised only via the library. */

   if (strcmp(op, "mem") == 0 || strcmp(op, "mem_nullmem") == 0)
   {
      if (strcmp(op, "mem") == 0)
      {
         mem = malloc(memsize > 0 ? memsize : 1);
         memset(mem, 0xA5, memsize > 0 ? memsize : 1);
         mb = (png_alloc_size_t)memsize;
      }
      else
         mb = 12345; /* must be reset to 0 */
      ret = png_image_write_to_memory(&image, mem, &mb, convert, buf, stride, cmap);
      printf("ret=%d memory_bytes=%lu woe=%u msg=%s\n", ret, (unsigned long)mb,
             (unsigned)image.warning_or_error, image.message);
      if (argv[12][0] != '-')
      {
         FILE *f = fopen(argv[12], "wb");
         if (mem && memsize > 0) fwrite(mem, 1, memsize, f);
         fclose(f);
      }
   }
   else if (strcmp(op, "mem_nullargs") == 0)
   {
      /* invalid-argument paths: buffer NULL or memory_bytes NULL */
      ret = png_image_write_to_memory(&image, NULL, NULL, convert, buf, stride, cmap);
      printf("ret=%d woe=%u msg=%s\n", ret, (unsigned)image.warning_or_error, image.message);
      memset(&image, 0, sizeof image); image.version = PNG_IMAGE_VERSION;
      image.format = 0; image.width = image.height = 1;
      mb = 7;
      ret = png_image_write_to_memory(&image, NULL, &mb, convert, NULL, stride, cmap);
      printf("ret=%d mb=%lu woe=%u msg=%s\n", ret, (unsigned long)mb, (unsigned)image.warning_or_error, image.message);
   }
   else if (strcmp(op, "stdio") == 0 || strcmp(op, "file") == 0)
   {
      if (strcmp(op, "stdio") == 0)
      {
         FILE *f = fopen(argv[12], "wb");
         ret = png_image_write_to_stdio(&image, f, convert, buf, stride, cmap);
         fclose(f);
      }
      else
         ret = png_image_write_to_file(&image, argv[12], convert, buf, stride, cmap);
      printf("ret=%d woe=%u msg=%s\n", ret, (unsigned)image.warning_or_error, image.message);
   }
   else if (strcmp(op, "stdio_nullfile") == 0)
   {
      ret = png_image_write_to_stdio(&image, NULL, convert, buf, stride, cmap);
      printf("ret=%d woe=%u msg=%s\n", ret, (unsigned)image.warning_or_error, image.message);
   }
   else if (strcmp(op, "file_nullname") == 0)
   {
      ret = png_image_write_to_file(&image, NULL, convert, buf, stride, cmap);
      printf("ret=%d woe=%u msg=%s\n", ret, (unsigned)image.warning_or_error, image.message);
   }
   else if (strcmp(op, "file_baddir") == 0)
   {
      ret = png_image_write_to_file(&image, "/nonexistent-dir/x.png", convert, buf, stride, cmap);
      printf("ret=%d woe=%u msg=%s\n", ret, (unsigned)image.warning_or_error, image.message);
   }
   else return 2;
   return 0;
}
