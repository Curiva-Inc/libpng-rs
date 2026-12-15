/* png-capi: write / read / progressive round trips through every row API, status callbacks, flush, user chunks,
 * transforms that change the application row size, and a read -> write byte-identical round trip. */
#include "common.h"

enum { W_ROW, W_ROWS, W_IMAGE, W_PNG, W_METHODS };
enum { R_IMAGE, R_ROW, R_ROWS, R_PNG, R_METHODS };

static void write_mem(const img *im, int interlace, int method, int level, int filters, membuf *out, int use_flush)
{
   png_structp png = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   png_infop info = png ? png_create_info_struct(png) : NULL;
   png_uint_32 y;
   int passes, p;
   CHECK(png && info);
   if (setjmp(png_jmpbuf(png))) {
      fprintf(stderr, "unexpected libpng error while writing\n");
      exit(1);
   }
   png_set_write_fn(png, out, mb_write, mb_flush);
   png_set_compression_level(png, level);
   if (filters >= 0) png_set_filter(png, PNG_FILTER_TYPE_BASE, filters);
   if (use_flush) png_set_flush(png, 3);
   png_set_IHDR(png, info, im->w, im->h, im->bit_depth, im->color_type,
       interlace ? PNG_INTERLACE_ADAM7 : PNG_INTERLACE_NONE, PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
   if (im->color_type == PNG_COLOR_TYPE_PALETTE) png_set_PLTE(png, info, im->palette, im->npal);
   if (method == W_PNG) {
      png_set_rows(png, info, im->rows);
      png_write_png(png, info, PNG_TRANSFORM_IDENTITY, NULL);
   } else {
      png_write_info(png, info);
      if (method == W_IMAGE) {
         png_write_image(png, im->rows);
      } else {
         passes = png_set_interlace_handling(png);
         CHECK(passes == (interlace ? 7 : 1));
         for (p = 0; p < passes; p++) {
            if (method == W_ROW) {
               for (y = 0; y < im->h; y++) png_write_row(png, im->rows[y]);
            } else {
               for (y = 0; y < im->h; y += 4) {
                  png_uint_32 n = im->h - y < 4 ? im->h - y : 4;
                  png_write_rows(png, im->rows + y, n);
               }
            }
            if (use_flush && p == 0) png_write_flush(png);
         }
      }
      png_write_end(png, NULL);
   }
   png_destroy_write_struct(&png, &info);
}

typedef struct {
   long rows, last_pass;
} status;

static void read_status(png_structp png, png_uint_32 row, int pass)
{
   status *s = (status *)png_get_error_ptr(png);
   (void)row;
   s->rows++;
   s->last_pass = pass;
}

/* Reads `in` with the given method into a freshly allocated image `got`. */
static void read_mem(const membuf *in_, img *got, int method, status *st)
{
   membuf in = *in_;
   png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, st, NULL, NULL);
   png_infop info = png ? png_create_info_struct(png) : NULL;
   png_infop end = png ? png_create_info_struct(png) : NULL;
   png_uint_32 w, h, y;
   int bd, ct, il, passes, p;
   png_colorp pal;
   int npal = 0;
   CHECK(png && info && end);
   in.pos = 0;
   if (setjmp(png_jmpbuf(png))) {
      fprintf(stderr, "unexpected libpng error while reading\n");
      exit(1);
   }
   png_set_read_fn(png, &in, mb_read);
   if (st) png_set_read_status_fn(png, read_status);
   if (method == R_PNG) {
      png_read_png(png, info, PNG_TRANSFORM_IDENTITY, NULL);
   } else {
      png_read_info(png, info);
   }
   CHECK(png_get_IHDR(png, info, &w, &h, &bd, &ct, &il, NULL, NULL));
   got->w = w;
   got->h = h;
   got->bit_depth = bd;
   got->color_type = ct;
   got->channels = channels_of(ct);
   if (png_get_PLTE(png, info, &pal, &npal)) {
      memcpy(got->palette, pal, sizeof(png_color) * npal);
      got->npal = npal;
   }
   if (method == R_PNG) {
      png_bytepp rows = png_get_rows(png, info);
      size_t rb = png_get_rowbytes(png, info);
      CHECK(rows != NULL);
      got->rowbytes = rb;
      got->buf = (png_byte *)malloc(rb * h);
      got->rows = (png_bytep *)malloc(sizeof(png_bytep) * h);
      for (y = 0; y < h; y++) {
         got->rows[y] = got->buf + y * rb;
         memcpy(got->rows[y], rows[y], rb);
      }
   } else {
      passes = png_set_interlace_handling(png);
      png_read_update_info(png, info);
      got->rowbytes = png_get_rowbytes(png, info);
      got->rows = alloc_rows(h, got->rowbytes, &got->buf);
      if (method == R_IMAGE) {
         png_read_image(png, got->rows);
      } else {
         for (p = 0; p < passes; p++) {
            if (method == R_ROW) {
               for (y = 0; y < h; y++) png_read_row(png, got->rows[y], NULL);
            } else {
               for (y = 0; y < h; y += 5) {
                  png_uint_32 n = h - y < 5 ? h - y : 5;
                  png_read_rows(png, got->rows + y, NULL, n);
               }
            }
         }
      }
      png_read_end(png, end);
   }
   png_destroy_read_struct(&png, &info, &end);
   CHECK(png == NULL && info == NULL && end == NULL);
}

/* ---- progressive ------------------------------------------------------------------------------------ */
typedef struct {
   img got;
   int info_calls, row_calls, end_calls;
   int passes;
} prog;

static void prog_info(png_structp png, png_infop info)
{
   prog *c = (prog *)png_get_progressive_ptr(png);
   png_uint_32 w, h;
   int bd, ct;
   c->info_calls++;
   png_get_IHDR(png, info, &w, &h, &bd, &ct, NULL, NULL, NULL);
   c->passes = png_set_interlace_handling(png);
   png_read_update_info(png, info);
   c->got.w = w;
   c->got.h = h;
   c->got.bit_depth = bd;
   c->got.color_type = ct;
   c->got.rowbytes = png_get_rowbytes(png, info);
   c->got.rows = alloc_rows(h, c->got.rowbytes, &c->got.buf);
}

static void prog_row(png_structp png, png_bytep new_row, png_uint_32 row_num, int pass)
{
   prog *c = (prog *)png_get_progressive_ptr(png);
   (void)pass;
   c->row_calls++;
   if (new_row) png_progressive_combine_row(png, c->got.rows[row_num], new_row);
}

static void prog_end(png_structp png, png_infop info)
{
   prog *c = (prog *)png_get_progressive_ptr(png);
   (void)info;
   c->end_calls++;
}

static void read_progressive(const membuf *in, img *got, size_t chunk)
{
   prog c;
   size_t pos = 0;
   png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   png_infop info = png_create_info_struct(png);
   CHECK(png && info);
   memset(&c, 0, sizeof c);
   if (setjmp(png_jmpbuf(png))) {
      fprintf(stderr, "unexpected libpng error while reading progressively\n");
      exit(1);
   }
   png_set_progressive_read_fn(png, &c, prog_info, prog_row, prog_end);
   CHECK(png_get_progressive_ptr(png) == &c);
   while (pos < in->len) {
      size_t n = in->len - pos < chunk ? in->len - pos : chunk;
      png_process_data(png, info, in->data + pos, n);
      pos += n;
   }
   CHECK(c.info_calls == 1);
   CHECK(c.end_calls == 1);
   CHECK(c.row_calls >= (int)c.got.h);
   png_destroy_read_struct(&png, &info, NULL);
   *got = c.got;
}

/* ---- the tests -------------------------------------------------------------------------------------- */
typedef struct {
   int ct, bd;
} fmt;

static const fmt formats[] = {
   {PNG_COLOR_TYPE_GRAY, 1}, {PNG_COLOR_TYPE_GRAY, 2}, {PNG_COLOR_TYPE_GRAY, 4}, {PNG_COLOR_TYPE_GRAY, 8},
   {PNG_COLOR_TYPE_GRAY, 16}, {PNG_COLOR_TYPE_GRAY_ALPHA, 8}, {PNG_COLOR_TYPE_GRAY_ALPHA, 16},
   {PNG_COLOR_TYPE_RGB, 8}, {PNG_COLOR_TYPE_RGB, 16}, {PNG_COLOR_TYPE_RGBA, 8}, {PNG_COLOR_TYPE_RGBA, 16},
   {PNG_COLOR_TYPE_PALETTE, 1}, {PNG_COLOR_TYPE_PALETTE, 2}, {PNG_COLOR_TYPE_PALETTE, 4}, {PNG_COLOR_TYPE_PALETTE, 8},
};

static void test_all_methods(void)
{
   size_t f;
   int il, m, r, count = 0;
   static const png_uint_32 sizes[][2] = {{1, 1}, {7, 5}, {37, 29}, {64, 3}};
   for (f = 0; f < sizeof formats / sizeof formats[0]; f++)
      for (il = 0; il < 2; il++) {
         size_t s;
         for (s = 0; s < 4; s++) {
            img im;
            membuf ref;
            memset(&ref, 0, sizeof ref);
            rng_state = 99u + (unsigned)f * 31u + (unsigned)s;
            img_make(&im, sizes[s][0], sizes[s][1], formats[f].ct, formats[f].bd);
            write_mem(&im, il, W_ROW, 6, -1, &ref, 0);
            for (m = 1; m < W_METHODS; m++) {
               membuf other;
               memset(&other, 0, sizeof other);
               write_mem(&im, il, m, 6, -1, &other, 0);
               if (other.len != ref.len || memcmp(other.data, ref.data, ref.len) != 0) {
                  fprintf(stderr, "write method %d differs (ct %d bd %d il %d %ux%u)\n", m, formats[f].ct,
                      formats[f].bd, il, (unsigned)im.w, (unsigned)im.h);
                  exit(1);
               }
               mb_free(&other);
            }
            for (r = 0; r < R_METHODS; r++) {
               img got;
               status st;
               memset(&got, 0, sizeof got);
               memset(&st, 0, sizeof st);
               read_mem(&ref, &got, r, r == R_PNG ? NULL : &st);
               CHECK(got.w == im.w && got.h == im.h && got.bit_depth == im.bit_depth);
               CHECK(got.color_type == im.color_type && got.rowbytes == im.rowbytes);
               if (!img_equal(&im, got.rows)) {
                  fprintf(stderr, "read method %d differs (ct %d bd %d il %d %ux%u)\n", r, formats[f].ct,
                      formats[f].bd, il, (unsigned)im.w, (unsigned)im.h);
                  exit(1);
               }
               if (im.color_type == PNG_COLOR_TYPE_PALETTE) {
                  CHECK(got.npal == im.npal);
                  CHECK(memcmp(got.palette, im.palette, sizeof(png_color) * im.npal) == 0);
               }
               if (r != R_PNG) {
                  /* one status call per row actually read: rows skipped by interlace handling do not report */
                  long expect = (long)im.h;
                  if (il) {
                     static const int xs[7] = {0, 4, 0, 2, 0, 1, 0}, ys[7] = {0, 0, 4, 0, 2, 0, 1};
                     static const int yi[7] = {8, 8, 8, 4, 4, 2, 2};
                     int q;
                     expect = 0;
                     for (q = 0; q < 7; q++)
                        if (im.w > (png_uint_32)xs[q] && im.h > (png_uint_32)ys[q])
                           expect += (long)((im.h - ys[q] + yi[q] - 1) / yi[q]);
                  }
                  CHECK(st.rows == expect);
               }
               img_free(&got);
            }
            {
               static const size_t chunks[] = {1, 3, 4096};
               size_t k;
               for (k = 0; k < 3; k++) {
                  img got;
                  read_progressive(&ref, &got, chunks[k]);
                  CHECK(got.rowbytes == im.rowbytes);
                  if (!img_equal(&im, got.rows)) {
                     fprintf(stderr, "progressive (chunk %u) differs (ct %d bd %d il %d %ux%u)\n",
                         (unsigned)chunks[k], formats[f].ct, formats[f].bd, il, (unsigned)im.w, (unsigned)im.h);
                     exit(1);
                  }
                  img_free(&got);
               }
            }
            img_free(&im);
            mb_free(&ref);
            count++;
         }
      }
   printf("all-methods: %d image configurations ok\n", count);
}

static void test_filters_and_levels(void)
{
   static const int filters[] = {PNG_FILTER_NONE, PNG_FILTER_SUB, PNG_FILTER_UP, PNG_FILTER_AVG, PNG_FILTER_PAETH,
       PNG_ALL_FILTERS, PNG_FILTER_SUB | PNG_FILTER_PAETH};
   int i, lvl;
   img im;
   membuf prev;
   memset(&prev, 0, sizeof prev);
   rng_state = 7;
   img_make(&im, 50, 40, PNG_COLOR_TYPE_RGB, 8);
   for (i = 0; i < 7; i++)
      for (lvl = 0; lvl <= 9; lvl += 3) {
         membuf m;
         img got;
         memset(&m, 0, sizeof m);
         memset(&got, 0, sizeof got);
         write_mem(&im, 0, W_ROW, lvl, filters[i], &m, 0);
         read_mem(&m, &got, R_IMAGE, NULL);
         CHECK(img_equal(&im, got.rows));
         if (i == 0 && lvl == 0) CHECK(m.len > im.rowbytes * im.h); /* stored */
         img_free(&got);
         mb_free(&m);
      }
   /* flush interval and png_write_flush reach the application's flush callback */
   {
      membuf m;
      memset(&m, 0, sizeof m);
      write_mem(&im, 0, W_ROW, 6, -1, &m, 1);
      CHECK(m.flushes > 0);
      mb_free(&m);
   }
   img_free(&im);
   printf("filters/levels/flush ok\n");
}

/* ---- unknown chunks and text ------------------------------------------------------------------------ */
typedef struct {
   int calls;
   int ret;
   char name[5];
   size_t size;
   unsigned char data[16];
} uc;

static int user_chunk(png_structp png, png_unknown_chunkp chunk)
{
   uc *u = (uc *)png_get_user_chunk_ptr(png);
   u->calls++;
   memcpy(u->name, chunk->name, 5);
   u->size = chunk->size;
   memcpy(u->data, chunk->data, chunk->size < 16 ? chunk->size : 16);
   return u->ret;
}

static void test_user_chunk_and_text(void)
{
   img im;
   membuf out;
   png_structp png;
   png_infop info;
   uc u;
   png_textp text;
   int ntext = 0;
   png_text t[1];
   png_byte name[5] = {'p', 'r', 'V', 't', 0};
   png_byte payload[6] = {1, 2, 3, 4, 5, 6};
   png_byte ihdr_row[1];
   (void)ihdr_row;
   memset(&out, 0, sizeof out);
   rng_state = 3;
   img_make(&im, 9, 9, PNG_COLOR_TYPE_GRAY, 8);
   png = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   info = png_create_info_struct(png);
   CHECK(png && info);
   if (setjmp(png_jmpbuf(png))) exit(1);
   png_set_write_fn(png, &out, mb_write, mb_flush);
   png_set_IHDR(png, info, im.w, im.h, 8, PNG_COLOR_TYPE_GRAY, PNG_INTERLACE_NONE, PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
   memset(t, 0, sizeof t);
   t[0].compression = PNG_TEXT_COMPRESSION_NONE;
   t[0].key = (png_charp)"Title";
   t[0].text = (png_charp)"capi roundtrip";
   t[0].text_length = strlen(t[0].text);
   png_set_text(png, info, t, 1);
   png_write_info(png, info);
   png_write_chunk(png, name, payload, sizeof payload); /* private ancillary chunk before IDAT */
   png_write_image(png, im.rows);
   png_write_end(png, NULL);
   png_destroy_write_struct(&png, &info);

   {
      int ret;
      for (ret = 0; ret <= 1; ret++) {
         png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
         info = png_create_info_struct(png);
         CHECK(png && info);
         memset(&u, 0, sizeof u);
         u.ret = ret;
         if (setjmp(png_jmpbuf(png))) exit(1);
         out.pos = 0;
         png_set_read_fn(png, &out, mb_read);
         png_set_read_user_chunk_fn(png, &u, user_chunk);
         png_read_info(png, info);
         CHECK(u.calls == 1 && strcmp(u.name, "prVt") == 0 && u.size == 6 && memcmp(u.data, payload, 6) == 0);
         CHECK(png_get_text(png, info, &text, &ntext) == 1 && ntext == 1);
         CHECK(strcmp(text[0].key, "Title") == 0 && strcmp(text[0].text, "capi roundtrip") == 0);
         png_destroy_read_struct(&png, &info, NULL);
      }
   }
   img_free(&im);
   mb_free(&out);
   printf("user chunk + text ok\n");
}

/* ---- transforms that change the row size the application sees --------------------------------------- */
static void test_packing_transforms(void)
{
   int bd;
   for (bd = 1; bd <= 4; bd *= 2) {
      img im;
      membuf packed, via_pack;
      png_structp png;
      png_infop info;
      png_byte *ebuf;
      png_bytep *erows;
      png_uint_32 x, y;
      size_t ew;
      int mode;
      memset(&packed, 0, sizeof packed);
      memset(&via_pack, 0, sizeof via_pack);
      rng_state = 41u + (unsigned)bd;
      img_make(&im, 21, 11, PNG_COLOR_TYPE_GRAY, bd);
      write_mem(&im, 0, W_ROW, 6, -1, &packed, 0);
      /* read with png_set_packing's inverse: png_set_packing expands to bytes on *write*, and on read it packs. Use
       * png_read_png(PNG_TRANSFORM_PACKING) on a 1 sample/byte image is not possible; instead expand on read via
       * png_set_expand_gray_1_2_4_to_8 (png_read_png has no flag for it) and check against manual expansion. */
      png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
      info = png_create_info_struct(png);
      if (setjmp(png_jmpbuf(png))) exit(1);
      packed.pos = 0;
      png_set_read_fn(png, &packed, mb_read);
      png_read_info(png, info);
      png_set_expand_gray_1_2_4_to_8(png);
      png_read_update_info(png, info);
      ew = png_get_rowbytes(png, info);
      CHECK(ew == im.w);
      erows = alloc_rows(im.h, ew, &ebuf);
      png_read_image(png, erows);
      png_read_end(png, NULL);
      png_destroy_read_struct(&png, &info, NULL);
      for (y = 0; y < im.h; y++)
         for (x = 0; x < im.w; x++) {
            int shift = 8 - bd - (int)((x * bd) & 7);
            int v = (im.rows[y][(x * bd) >> 3] >> shift) & ((1 << bd) - 1);
            int e = v * 255 / ((1 << bd) - 1);
            CHECK(erows[y][x] == e);
         }
      /* write 8-bit-per-sample rows through png_set_packing / PNG_TRANSFORM_PACKING and compare to the packed file */
      for (mode = 0; mode < 2; mode++) {
         png_byte *vbuf;
         png_bytep *vrows = alloc_rows(im.h, im.w, &vbuf);
         membuf o;
         memset(&o, 0, sizeof o);
         for (y = 0; y < im.h; y++)
            for (x = 0; x < im.w; x++) {
               int shift = 8 - bd - (int)((x * bd) & 7);
               vrows[y][x] = (png_byte)((im.rows[y][(x * bd) >> 3] >> shift) & ((1 << bd) - 1));
            }
         png = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
         info = png_create_info_struct(png);
         if (setjmp(png_jmpbuf(png))) exit(1);
         png_set_write_fn(png, &o, mb_write, mb_flush);
         png_set_IHDR(png, info, im.w, im.h, bd, PNG_COLOR_TYPE_GRAY, PNG_INTERLACE_NONE, PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
         if (mode == 0) {
            png_write_info(png, info);
            png_set_packing(png);
            png_write_image(png, vrows);
            png_write_end(png, NULL);
         } else {
            png_set_rows(png, info, vrows);
            png_write_png(png, info, PNG_TRANSFORM_PACKING, NULL);
         }
         png_destroy_write_struct(&png, &info);
         CHECK(o.len == packed.len && memcmp(o.data, packed.data, o.len) == 0);
         mb_free(&o);
         free(vrows);
         free(vbuf);
      }
      free(erows);
      free(ebuf);
      img_free(&im);
      mb_free(&packed);
      (void)via_pack;
   }
   printf("packing/expand transforms ok\n");
}

/* ---- read -> write round trip is byte-identical ----------------------------------------------------- */
static void test_read_write_identity(void)
{
   size_t f;
   int il;
   int count = 0;
   for (f = 0; f < sizeof formats / sizeof formats[0]; f++)
      for (il = 0; il < 2; il++) {
         img im;
         membuf a, b;
         png_structp rp, wp;
         png_infop ri, wi;
         png_uint_32 w, h;
         int bd, ct, ilace;
         png_colorp pal;
         int npal;
         memset(&a, 0, sizeof a);
         memset(&b, 0, sizeof b);
         rng_state = 500u + (unsigned)f;
         img_make(&im, 33, 17, formats[f].ct, formats[f].bd);
         write_mem(&im, il, W_ROW, 6, -1, &a, 0);
         rp = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
         ri = png_create_info_struct(rp);
         wp = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
         wi = png_create_info_struct(wp);
         if (setjmp(png_jmpbuf(rp)) || setjmp(png_jmpbuf(wp))) exit(1);
         a.pos = 0;
         png_set_read_fn(rp, &a, mb_read);
         png_read_png(rp, ri, PNG_TRANSFORM_IDENTITY, NULL);
         png_get_IHDR(rp, ri, &w, &h, &bd, &ct, &ilace, NULL, NULL);
         png_set_write_fn(wp, &b, mb_write, mb_flush);
         png_set_IHDR(wp, wi, w, h, bd, ct, ilace, PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
         if (png_get_PLTE(rp, ri, &pal, &npal)) png_set_PLTE(wp, wi, pal, npal);
         png_set_rows(wp, wi, png_get_rows(rp, ri));
         png_write_png(wp, wi, PNG_TRANSFORM_IDENTITY, NULL);
         png_destroy_write_struct(&wp, &wi);
         png_destroy_read_struct(&rp, &ri, NULL);
         CHECK(a.len == b.len && memcmp(a.data, b.data, a.len) == 0);
         img_free(&im);
         mb_free(&a);
         mb_free(&b);
         count++;
      }
   printf("read->write identity: %d formats ok\n", count);
}

/* ---- allocation balance through the application's malloc/free --------------------------------------- */
static void test_memory_balance(void)
{
   memstat ms;
   img im;
   membuf out, in;
   png_structp png;
   png_infop info;
   png_uint_32 w, h;
   int bd, ct;
   png_bytep *rows;
   png_byte *store;
   memset(&ms, 0, sizeof ms);
   memset(&out, 0, sizeof out);
   rng_state = 21;
   img_make(&im, 30, 20, PNG_COLOR_TYPE_RGBA, 8);
   png = png_create_write_struct_2(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL, &ms, cnt_malloc, cnt_free);
   info = png_create_info_struct(png);
   CHECK(png && info);
   if (setjmp(png_jmpbuf(png))) exit(1);
   png_set_write_fn(png, &out, mb_write, mb_flush);
   png_set_IHDR(png, info, im.w, im.h, 8, PNG_COLOR_TYPE_RGBA, PNG_INTERLACE_NONE, PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
   png_write_info(png, info);
   png_write_image(png, im.rows);
   png_write_end(png, info);
   png_destroy_write_struct(&png, &info);
   CHECK(ms.live == 0 && ms.allocs > 0);
   in = out;
   in.pos = 0;
   memset(&ms, 0, sizeof ms);
   png = png_create_read_struct_2(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL, &ms, cnt_malloc, cnt_free);
   info = png_create_info_struct(png);
   CHECK(png && info);
   if (setjmp(png_jmpbuf(png))) exit(1);
   png_set_read_fn(png, &in, mb_read);
   png_read_info(png, info);
   png_get_IHDR(png, info, &w, &h, &bd, &ct, NULL, NULL, NULL);
   rows = alloc_rows(h, png_get_rowbytes(png, info), &store);
   png_read_image(png, rows);
   png_read_end(png, info);
   png_destroy_read_struct(&png, &info, NULL);
   CHECK(ms.live == 0 && ms.allocs > 0);
   free(rows);
   free(store);
   img_free(&im);
   mb_free(&out);
   printf("allocator balance ok\n");
}

int main(void)
{
   test_all_methods();
   test_filters_and_levels();
   test_user_chunk_and_text();
   test_packing_transforms();
   test_read_write_identity();
   test_memory_balance();
   printf("roundtrip: PASS\n");
   return 0;
}
