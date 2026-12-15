/* Simplified API round trip against the Rust png-capi library (compiled with the original png.h). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <png.h>

static int failures;
#define CHECK(c) do { if (!(c)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

#define W 17
#define H 9

static void fill_rgba(unsigned char *p)
{
   for (int y = 0; y < H; y++)
      for (int x = 0; x < W; x++)
      {
         unsigned char *q = p + 4 * (y * W + x);
         q[0] = (unsigned char)(x * 15); q[1] = (unsigned char)(y * 28);
         q[2] = (unsigned char)(x * y); q[3] = (unsigned char)(255 - x * 3 - y);
      }
}

int main(int argc, char **argv)
{
   const char *dir = argc > 1 ? argv[1] : ".";
   char path[1024];
   unsigned char src[W * H * 4], back[W * H * 4];
   fill_rgba(src);

   /* --- write to memory: size query, short buffer, full buffer --- */
   png_image wi;
   memset(&wi, 0, sizeof wi);
   wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
   png_alloc_size_t size = 0;
   CHECK(png_image_write_get_memory_size(wi, size, 0, src, 0, NULL) != 0);
   CHECK(size > 50 && wi.opaque == NULL);
   unsigned char *mem = malloc(size);
   png_alloc_size_t sz2 = size - 1;
   CHECK(png_image_write_to_memory(&wi, mem, &sz2, 0, src, 0, NULL) == 0); /* too small */
   CHECK(sz2 == size);
   CHECK(wi.opaque == NULL);
   sz2 = size;
   memset(&wi, 0, sizeof wi);
   wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
   CHECK(png_image_write_to_memory(&wi, mem, &sz2, 0, src, 0, NULL) != 0);
   CHECK(sz2 == size && (wi.warning_or_error & 3) == 0);

   /* --- write to file and to a stdio FILE: byte identical --- */
   snprintf(path, sizeof path, "%s/simp-a.png", dir);
   memset(&wi, 0, sizeof wi);
   wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
   CHECK(png_image_write_to_file(&wi, path, 0, src, 0, NULL) != 0);
   char path2[1024];
   snprintf(path2, sizeof path2, "%s/simp-b.png", dir);
   FILE *fo = fopen(path2, "wb");
   CHECK(fo != NULL);
   memset(&wi, 0, sizeof wi);
   wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
   CHECK(png_image_write_to_stdio(&wi, fo, 0, src, 0, NULL) != 0);
   CHECK(fclose(fo) == 0);
   for (int k = 0; k < 2; k++)
   {
      FILE *f = fopen(k ? path2 : path, "rb");
      unsigned char *buf = malloc(size + 10);
      CHECK(f != NULL);
      size_t n = fread(buf, 1, size + 10, f);
      CHECK(n == size && memcmp(buf, mem, size) == 0);
      fclose(f); free(buf);
   }

   /* --- read back from memory, file and stdio --- */
   for (int k = 0; k < 3; k++)
   {
      png_image ri;
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      FILE *f = NULL;
      int ok = 0;
      if (k == 0) ok = png_image_begin_read_from_memory(&ri, mem, size);
      else if (k == 1) ok = png_image_begin_read_from_file(&ri, path);
      else { f = fopen(path, "rb"); ok = png_image_begin_read_from_stdio(&ri, f); }
      CHECK(ok != 0);
      CHECK(ri.width == W && ri.height == H && (ri.format & PNG_FORMAT_FLAG_ALPHA));
      ri.format = PNG_FORMAT_RGBA;
      CHECK(PNG_IMAGE_SIZE(ri) == sizeof back);
      memset(back, 0, sizeof back);
      CHECK(png_image_finish_read(&ri, NULL, back, 0, NULL) != 0);
      CHECK(ri.opaque == NULL && memcmp(back, src, sizeof back) == 0);
      if (f) fclose(f);
   }

   /* --- bottom-up (negative stride) read --- */
   {
      png_image ri;
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size) != 0);
      ri.format = PNG_FORMAT_RGBA;
      memset(back, 0, sizeof back);
      CHECK(png_image_finish_read(&ri, NULL, back, -(png_int_32)(W * 4), NULL) != 0);
      for (int y = 0; y < H; y++)
         CHECK(memcmp(back + y * W * 4, src + (H - 1 - y) * W * 4, W * 4) == 0);
   }

   /* --- read converted: gray+alpha 8 bit, RGB over a background, linear 16-bit --- */
   {
      png_image ri;
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size) != 0);
      ri.format = PNG_FORMAT_RGB;
      png_color bg = { 10, 20, 30 };
      unsigned char *rgb = malloc(PNG_IMAGE_SIZE(ri));
      CHECK(png_image_finish_read(&ri, &bg, rgb, 0, NULL) != 0);
      /* opaque-ish pixel (alpha 255 at x=0,y=0): equals the source */
      CHECK(rgb[0] == src[0] && rgb[1] == src[1] && rgb[2] == src[2]);
      free(rgb);

      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size) != 0);
      ri.format = PNG_FORMAT_LINEAR_RGB_ALPHA;
      png_uint_16 *lin = malloc(PNG_IMAGE_SIZE(ri));
      CHECK(png_image_finish_read(&ri, NULL, lin, 0, NULL) != 0);
      CHECK(lin[3] == 65535 || lin[3] == 65280 || lin[3] > 65000);
      /* write the linear image back as 8-bit and 16-bit */
      png_image wl;
      memset(&wl, 0, sizeof wl);
      wl.version = PNG_IMAGE_VERSION; wl.width = W; wl.height = H; wl.format = PNG_FORMAT_LINEAR_RGB_ALPHA;
      png_alloc_size_t s8 = 0, s16 = 0;
      CHECK(png_image_write_get_memory_size(wl, s8, 1, lin, 0, NULL) != 0);
      memset(&wl, 0, sizeof wl);
      wl.version = PNG_IMAGE_VERSION; wl.width = W; wl.height = H; wl.format = PNG_FORMAT_LINEAR_RGB_ALPHA;
      CHECK(png_image_write_get_memory_size(wl, s16, 0, lin, 0, NULL) != 0);
      CHECK(s8 > 0 && s16 > s8);
      free(lin);
   }

   /* --- colour-mapped round trip --- */
   {
      unsigned char cmap[4 * 4] = { 255,0,0,255, 0,255,0,255, 0,0,255,255, 10,20,30,128 };
      unsigned char idx[W * H];
      for (int i = 0; i < W * H; i++) idx[i] = (unsigned char)(i % 4);
      png_image ci;
      memset(&ci, 0, sizeof ci);
      ci.version = PNG_IMAGE_VERSION; ci.width = W; ci.height = H;
      ci.format = PNG_FORMAT_RGBA_COLORMAP; ci.colormap_entries = 4;
      png_alloc_size_t cs = 0;
      CHECK(png_image_write_get_memory_size(ci, cs, 0, idx, 0, cmap) != 0);
      unsigned char *cm = malloc(cs);
      png_alloc_size_t cs2 = cs;
      memset(&ci, 0, sizeof ci);
      ci.version = PNG_IMAGE_VERSION; ci.width = W; ci.height = H;
      ci.format = PNG_FORMAT_RGBA_COLORMAP; ci.colormap_entries = 4;
      CHECK(png_image_write_to_memory(&ci, cm, &cs2, 0, idx, 0, cmap) != 0);

      png_image ri;
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, cm, cs2) != 0);
      CHECK((ri.format & PNG_FORMAT_FLAG_COLORMAP) && ri.colormap_entries == 4);
      ri.format = PNG_FORMAT_RGBA_COLORMAP;
      unsigned char rmap[PNG_IMAGE_MAXIMUM_COLORMAP_COMPONENTS(PNG_FORMAT_RGBA_COLORMAP)];
      unsigned char ridx[W * H];
      CHECK(png_image_finish_read(&ri, NULL, ridx, 0, rmap) != 0);
      CHECK(ri.colormap_entries == 4);
      CHECK(memcmp(ridx, idx, sizeof idx) == 0 && memcmp(rmap, cmap, sizeof cmap) == 0);
      free(cm);
   }

   /* --- error reporting: messages, flags, opaque freed --- */
   {
      png_image ri;
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      static const unsigned char junk[16] = "not a png at al";
      CHECK(png_image_begin_read_from_memory(&ri, junk, sizeof junk) == 0);
      CHECK(PNG_IMAGE_FAILED(ri) && ri.opaque == NULL);
      CHECK(strlen(ri.message) > 0);
      fprintf(stderr, "junk message: %s\n", ri.message);

      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      snprintf(path2, sizeof path2, "%s/does-not-exist.png", dir);
      CHECK(png_image_begin_read_from_file(&ri, path2) == 0);
      CHECK(strcmp(ri.message, "No such file or directory") == 0);

      memset(&ri, 0, sizeof ri);
      ri.version = 99;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size) == 0);
      CHECK(strcmp(ri.message, "png_image_begin_read_from_memory: incorrect PNG_IMAGE_VERSION") == 0);

      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, NULL, 10) == 0);
      CHECK(strcmp(ri.message, "png_image_begin_read_from_memory: invalid argument") == 0);

      /* truncated data: header ok, rows fail in finish_read */
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size - 30) != 0);
      ri.format = PNG_FORMAT_RGBA;
      CHECK(png_image_finish_read(&ri, NULL, back, 0, NULL) == 0);
      CHECK(PNG_IMAGE_FAILED(ri) && ri.opaque == NULL);

      /* finish_read with a NULL buffer and a too-small stride */
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size) != 0);
      ri.format = PNG_FORMAT_RGBA;
      CHECK(png_image_finish_read(&ri, NULL, NULL, 0, NULL) == 0);
      CHECK(strcmp(ri.message, "png_image_finish_read: invalid argument") == 0);
      CHECK(ri.opaque == NULL);

      /* png_image_free: after a successful begin, frees and NULLs; calling it twice is fine */
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      CHECK(png_image_begin_read_from_memory(&ri, mem, size) != 0);
      CHECK(ri.opaque != NULL);
      png_image_free(&ri);
      CHECK(ri.opaque == NULL);
      png_image_free(&ri);
      png_image_free(NULL);

      /* write errors: NULL buffer, bad file */
      memset(&wi, 0, sizeof wi);
      wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
      CHECK(png_image_write_to_file(&wi, path, 0, NULL, 0, NULL) == 0);
      CHECK(strcmp(wi.message, "png_image_write_to_file: invalid argument") == 0);
      memset(&wi, 0, sizeof wi);
      wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
      CHECK(png_image_write_to_file(&wi, "/nonexistent-dir/x.png", 0, src, 0, NULL) == 0);
      CHECK(strcmp(wi.message, "No such file or directory") == 0);
   }

   /* --- more error texts (identical to the C original's) --- */
   {
      memset(&wi, 0, sizeof wi);
      wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
      FILE *ro = fopen("/dev/null", "rb");
      CHECK(ro != NULL);
      CHECK(png_image_write_to_stdio(&wi, ro, 0, src, 0, NULL) == 0);
      CHECK(strcmp(wi.message, "Write Error") == 0 && PNG_IMAGE_FAILED(wi) && wi.opaque == NULL);
      if (ro) fclose(ro);

      memset(&wi, 0, sizeof wi);
      wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
      CHECK(png_image_write_to_stdio(&wi, NULL, 0, src, 0, NULL) == 0);
      CHECK(strcmp(wi.message, "png_image_write_to_stdio: invalid argument") == 0);

      memset(&wi, 0, sizeof wi);
      wi.version = PNG_IMAGE_VERSION; wi.width = W; wi.height = H; wi.format = PNG_FORMAT_RGBA;
      /* (a failed write_to_file removes the file it created, so use a scratch name) */
      snprintf(path2, sizeof path2, "%s/simp-scratch.png", dir);
      CHECK(png_image_write_to_file(&wi, path2, 0, src, 3, NULL) == 0);
      CHECK(strcmp(wi.message, "supplied row stride too small") == 0);

      png_image ri;
      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      FILE *f = fopen(path, "rb");
      CHECK(png_image_begin_read_from_stdio(&ri, f) != 0);
      CHECK(png_image_begin_read_from_stdio(&ri, f) == 0);
      CHECK(strcmp(ri.message, "png_image_read: opaque pointer not NULL") == 0 && ri.opaque == NULL);
      fclose(f);

      memset(&ri, 0, sizeof ri);
      ri.version = PNG_IMAGE_VERSION;
      f = fopen("/dev/null", "rb");
      CHECK(png_image_begin_read_from_stdio(&ri, f) == 0);
      CHECK(strcmp(ri.message, "Read Error") == 0);
      fclose(f);
   }

   free(mem);
   if (failures) { fprintf(stderr, "%d failure(s)\n", failures); return 1; }
   printf("simplified round trip OK\n");
   return 0;
}
