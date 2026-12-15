/* png-capi: setjmp/longjmp error recovery in the read, write and progressive paths, including callbacks that raise
 * an error (png_error / png_longjmp) or longjmp straight to the application's jmp_buf. Every scenario is repeated so
 * leftover state from a skipped frame (guard stack, taken callbacks) would show up as a crash or a wrong result. */
#include "common.h"

typedef struct {
   char msg[256];
   int errors, warnings;
   int calls;        /* generic call counter for callbacks */
   int trigger;      /* the callback misbehaves on this call (1-based) */
   int mode;         /* which way it misbehaves */
   int jump_value;
} errlog;

enum { M_PNG_ERROR, M_PNG_LONGJMP, M_DIRECT_LONGJMP, M_RETURN_NEG };

static void err_fn(png_structp png, png_const_charp m)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   e->errors++;
   strncpy(e->msg, m, sizeof e->msg - 1);
   png_longjmp(png, 1);
}

static void warn_fn(png_structp png, png_const_charp m)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   e->warnings++;
   strncpy(e->msg, m, sizeof e->msg - 1);
}

static void warn_jump_fn(png_structp png, png_const_charp m)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   e->warnings++;
   strncpy(e->msg, m, sizeof e->msg - 1);
   png_longjmp(png, 4);
}

/* an error handler that longjmps itself with the libc function (as many applications do) */
static void err_direct_fn(png_structp png, png_const_charp m)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   e->errors++;
   strncpy(e->msg, m, sizeof e->msg - 1);
   longjmp(png_jmpbuf(png), 3);
}

/* misbehave according to e->mode when e->calls == e->trigger */
static void misbehave(png_structp png, errlog *e, const char *what)
{
   e->calls++;
   if (e->calls != e->trigger) return;
   switch (e->mode) {
      case M_PNG_ERROR: png_error(png, what); break;
      case M_PNG_LONGJMP: png_longjmp(png, e->jump_value); break;
      case M_DIRECT_LONGJMP: longjmp(png_jmpbuf(png), e->jump_value); break;
      default: break;
   }
}

/* ---- a valid file ----------------------------------------------------------------------------------- */
static void write_file(membuf *out, int interlace, int with_chunk)
{
   img im;
   png_structp png = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   png_infop info = png_create_info_struct(png);
   png_byte name[5] = {'p', 'r', 'V', 't', 0};
   png_byte payload[4] = {9, 8, 7, 6};
   CHECK(png && info);
   rng_state = 77;
   img_make(&im, 40, 30, PNG_COLOR_TYPE_RGB, 8);
   if (setjmp(png_jmpbuf(png))) exit(1);
   png_set_write_fn(png, out, mb_write, mb_flush);
   png_set_IHDR(png, info, im.w, im.h, 8, PNG_COLOR_TYPE_RGB, interlace ? PNG_INTERLACE_ADAM7 : PNG_INTERLACE_NONE,
       PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
   png_write_info(png, info);
   if (with_chunk) png_write_chunk(png, name, payload, 4);
   png_write_image(png, im.rows);
   png_write_end(png, NULL);
   png_destroy_write_struct(&png, &info);
   img_free(&im);
}

/* ---- reading with misbehaving callbacks -------------------------------------------------------------- */
enum { H_NONE, H_READ_STATUS, H_USER_CHUNK, H_USER_XFORM, H_READ_CB };

static void read_status_cb(png_structp png, png_uint_32 row, int pass)
{
   (void)row;
   (void)pass;
   misbehave(png, (errlog *)png_get_error_ptr(png), "read status boom");
}

static int user_chunk_cb(png_structp png, png_unknown_chunkp chunk)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   (void)chunk;
   misbehave(png, e, "user chunk boom");
   return e->mode == M_RETURN_NEG && e->calls == e->trigger ? -1 : 1;
}

static void user_xform_cb(png_structp png, png_row_infop ri, png_bytep row)
{
   (void)ri;
   (void)row;
   misbehave(png, (errlog *)png_get_error_ptr(png), "transform boom");
}

/* the read callback of this test counts reads, the others use mb_read */
static void read_cb_counting(png_structp png, png_bytep d, size_t n)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   membuf *m = (membuf *)png_get_io_ptr(png);
   misbehave(png, e, "read callback boom");
   mb_read(png, d, n);
   (void)d;
   (void)n;
   (void)m;
}

/* Returns the longjmp value that came back to the application's setjmp, or 0 when the read completed. */
static int try_read(membuf *in, errlog *e, int hook, int use_png_read_png, int direct_err_handler)
{
   png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, e, direct_err_handler ? err_direct_fn : err_fn, warn_fn);
   png_infop info = png_create_info_struct(png);
   png_infop end = png_create_info_struct(png);
   int jv;
   CHECK(png && info && end);
   in->pos = 0;
   jv = setjmp(png_jmpbuf(png));
   if (jv == 0) {
      png_uint_32 y;
      png_bytep *rows;
      png_byte *store;
      png_set_read_fn(png, in, hook == H_READ_CB ? read_cb_counting : mb_read);
      if (hook == H_READ_STATUS) png_set_read_status_fn(png, read_status_cb);
      if (hook == H_USER_CHUNK) png_set_read_user_chunk_fn(png, e, user_chunk_cb);
      if (hook == H_USER_XFORM) png_set_read_user_transform_fn(png, user_xform_cb);
      if (use_png_read_png) {
         png_read_png(png, info, PNG_TRANSFORM_IDENTITY, NULL);
      } else {
         png_read_info(png, info);
         png_set_interlace_handling(png);
         png_read_update_info(png, info);
         rows = alloc_rows(png_get_image_height(png, info), png_get_rowbytes(png, info), &store);
         for (y = 0; y < png_get_image_height(png, info); y++) png_read_row(png, rows[y], NULL);
         png_read_end(png, end);
         free(rows);
         free(store);
      }
   }
   png_destroy_read_struct(&png, &info, &end);
   CHECK(png == NULL);
   return jv;
}

static void test_truncated_and_corrupt(void)
{
   membuf f;
   size_t cut, step;
   int n = 0, rep;
   errlog e;
   memset(&f, 0, sizeof f);
   write_file(&f, 0, 0);
   for (rep = 0; rep < 3; rep++)
      for (step = 0; step < 2; step++)
         for (cut = 0; cut < f.len; cut += (f.len / 37) + 1) {
            membuf t = f;
            t.len = cut;
            memset(&e, 0, sizeof e);
            CHECK(try_read(&t, &e, H_NONE, step, 0) == 1);
            CHECK(e.errors == 1);
            CHECK(strcmp(e.msg, "Read Error") == 0);
            n++;
         }
   /* bad signature */
   {
      membuf t = f;
      unsigned char *d = (unsigned char *)malloc(f.len);
      memcpy(d, f.data, f.len);
      d[0] ^= 1;
      t.data = d;
      memset(&e, 0, sizeof e);
      CHECK(try_read(&t, &e, H_NONE, 0, 0) == 1);
      CHECK(strcmp(e.msg, "Not a PNG file") == 0);
      free(d);
   }
   /* corrupt IHDR crc, and a flipped byte inside the compressed data (CRC of IDAT) */
   {
      membuf t = f;
      unsigned char *d = (unsigned char *)malloc(f.len);
      size_t pos;
      memcpy(d, f.data, f.len);
      d[8 + 8 + 4] ^= 0x10; /* IHDR height byte */
      t.data = d;
      memset(&e, 0, sizeof e);
      CHECK(try_read(&t, &e, H_NONE, 1, 0) == 1);
      CHECK(strstr(e.msg, "CRC error") != NULL);
      memcpy(d, f.data, f.len);
      for (pos = 0; pos + 4 < f.len; pos++)
         if (memcmp(d + pos, "IDAT", 4) == 0) break;
      d[pos + 4 + 5] ^= 0x55;
      memset(&e, 0, sizeof e);
      CHECK(try_read(&t, &e, H_NONE, 1, 0) == 1);
      CHECK(e.errors == 1);
      free(d);
   }
   mb_free(&f);
   printf("truncated/corrupt reads recover (%d cuts)\n", n);
}

static void test_read_callbacks(void)
{
   static const int modes[] = {M_PNG_ERROR, M_PNG_LONGJMP, M_DIRECT_LONGJMP};
   membuf f, g;
   int hook, mi, rep, trig, il;
   errlog e;
   int count = 0;
   memset(&f, 0, sizeof f);
   memset(&g, 0, sizeof g);
   for (il = 0; il < 2; il++) {
      mb_free(&f);
      write_file(&f, il, 1);
      for (hook = H_READ_STATUS; hook <= H_READ_CB; hook++)
         for (mi = 0; mi < 3; mi++)
            for (trig = 1; trig <= (hook == H_USER_CHUNK ? 1 : 12); trig += (hook == H_READ_CB ? 5 : 3))
               for (rep = 0; rep < 3; rep++) {
                  int jv, expect;
                  memset(&e, 0, sizeof e);
                  e.mode = modes[mi];
                  e.trigger = trig;
                  e.jump_value = 5 + mi;
                  jv = try_read(&f, &e, hook, hook == H_USER_XFORM ? 0 : (rep & 1), mi == 2 && (rep == 2));
                  if (hook == H_USER_XFORM && !(e.calls >= trig)) { /* transform only runs when rows are read with it */ }
                  expect = e.calls >= trig;
                  if (!expect) {
                     CHECK(jv == 0);
                     continue;
                  }
                  if (mi == 0) {
                     CHECK(jv == 1); /* err_fn -> png_longjmp(png, 1) */
                     CHECK(e.errors == 1);
                  } else {
                     CHECK(jv == e.jump_value);
                  }
                  count++;
               }
   }
   /* the user chunk callback returning < 0 is "error in user chunk" */
   memset(&e, 0, sizeof e);
   e.mode = M_RETURN_NEG;
   e.trigger = 1;
   CHECK(try_read(&f, &e, H_USER_CHUNK, 0, 0) == 1);
   CHECK(strstr(e.msg, "error in user chunk") != NULL);
   /* a read of the intact file with a harmless callback still works afterwards */
   memset(&e, 0, sizeof e);
   e.trigger = 1000000;
   CHECK(try_read(&f, &e, H_READ_STATUS, 0, 0) == 0);
   CHECK(try_read(&f, &e, H_READ_STATUS, 1, 0) == 0);
   mb_free(&f);
   printf("read callbacks that raise errors: %d scenarios ok\n", count);
   (void)g;
}

/* ---- writing ---------------------------------------------------------------------------------------- */
static void write_status_cb(png_structp png, png_uint_32 row, int pass)
{
   (void)row;
   (void)pass;
   misbehave(png, (errlog *)png_get_error_ptr(png), "write status boom");
}

static void write_user_xform_cb(png_structp png, png_row_infop ri, png_bytep row)
{
   (void)ri;
   (void)row;
   misbehave(png, (errlog *)png_get_error_ptr(png), "write transform boom");
}

/* write the image; returns the value that came back to setjmp (0 = completed) */
static int try_write(membuf *out, errlog *e, int hook, int interlace, int direct_handler)
{
   img im;
   png_structp png = png_create_write_struct(PNG_LIBPNG_VER_STRING, e, direct_handler ? err_direct_fn : err_fn, warn_fn);
   png_infop info = png_create_info_struct(png);
   int jv;
   CHECK(png && info);
   rng_state = 5;
   img_make(&im, 40, 30, PNG_COLOR_TYPE_RGB, 8);
   jv = setjmp(png_jmpbuf(png));
   if (jv == 0) {
      png_set_write_fn(png, out, mb_write, mb_flush);
      if (hook == 1) png_set_write_status_fn(png, write_status_cb);
      if (hook == 2) png_set_write_user_transform_fn(png, write_user_xform_cb);
      png_set_IHDR(png, info, im.w, im.h, 8, PNG_COLOR_TYPE_RGB, interlace ? PNG_INTERLACE_ADAM7 : PNG_INTERLACE_NONE,
          PNG_COMPRESSION_TYPE_DEFAULT, PNG_FILTER_TYPE_DEFAULT);
      png_write_info(png, info);
      png_write_image(png, im.rows);
      png_write_end(png, NULL);
   }
   png_destroy_write_struct(&png, &info);
   CHECK(png == NULL);
   img_free(&im);
   return jv;
}

static void test_write_failures(void)
{
   membuf ok, m;
   int total, n, mode, rep, hook, trig;
   errlog e;
   int count = 0;
   memset(&ok, 0, sizeof ok);
   memset(&e, 0, sizeof e);
   CHECK(try_write(&ok, &e, 0, 0, 0) == 0);
   total = ok.writes;
   CHECK(total > 4);
   /* every write callback fails in turn: direct longjmp(png_jmpbuf) with a value, and png_error */
   for (rep = 0; rep < 2; rep++)
      for (mode = 0; mode < 3; mode++)
         for (n = 1; n <= total; n++) {
            int jv;
            memset(&m, 0, sizeof m);
            memset(&e, 0, sizeof e);
            if (mode == 0) m.fail_after_writes = n;
            else m.error_after_writes = n;
            jv = try_write(&m, &e, 0, rep, mode == 2);
            if (mode == 0) CHECK(jv == 7);
            else if (mode == 1) CHECK(jv == 1 && e.errors == 1 && strcmp(e.msg, "write callback error") == 0);
            else CHECK(jv == 3 && e.errors == 1);
            CHECK(m.writes == n); /* nothing was written after the failure */
            mb_free(&m);
            count++;
         }
   /* status and user transform callbacks */
   for (hook = 1; hook <= 2; hook++)
      for (mode = 0; mode < 3; mode++)
         for (trig = 1; trig <= 30; trig += 7) {
            int jv;
            static const int modes[] = {M_PNG_ERROR, M_PNG_LONGJMP, M_DIRECT_LONGJMP};
            memset(&m, 0, sizeof m);
            memset(&e, 0, sizeof e);
            e.mode = modes[mode];
            e.trigger = trig;
            e.jump_value = 12 + mode;
            jv = try_write(&m, &e, hook, trig & 1, 0);
            CHECK(e.calls >= trig);
            if (mode == 0) CHECK(jv == 1 && e.errors == 1);
            else CHECK(jv == e.jump_value);
            mb_free(&m);
            count++;
         }
   /* the writer still works after all that */
   memset(&m, 0, sizeof m);
   memset(&e, 0, sizeof e);
   CHECK(try_write(&m, &e, 0, 1, 0) == 0);
   mb_free(&m);
   mb_free(&ok);
   printf("write failures (callbacks that raise errors): %d scenarios ok\n", count);
}

/* a warning handler that longjmps */
static void test_warning_longjmp(void)
{
   errlog e;
   png_structp png;
   png_infop info;
   int jv, reached = 0;
   memset(&e, 0, sizeof e);
   png = png_create_write_struct(PNG_LIBPNG_VER_STRING, &e, err_fn, warn_jump_fn);
   info = png_create_info_struct(png);
   CHECK(png && info);
   jv = setjmp(png_jmpbuf(png));
   if (jv == 0) {
      png_warning(png, "explicit warning");
      reached = 1;
   }
   CHECK(jv == 4 && reached == 0 && strcmp(e.msg, "explicit warning") == 0);
   jv = setjmp(png_jmpbuf(png));
   if (jv == 0) {
      png_set_compression_window_bits(png, 40); /* "Only compression windows <= 32k supported by PNG" */
      png_set_filter(png, 0, PNG_ALL_FILTERS);   /* the jump is raised at the latest at the next API call */
      reached = 1;
   }
   CHECK(jv == 4 && reached == 0 && strstr(e.msg, "32k") != NULL);
   png_destroy_write_struct(&png, &info);
   printf("warning handler longjmp ok\n");
}

/* ---- progressive ------------------------------------------------------------------------------------ */
enum { P_INFO, P_ROW, P_END };

static void pinfo_cb(png_structp png, png_infop info)
{
   errlog *e = (errlog *)png_get_error_ptr(png);
   png_set_interlace_handling(png);
   png_read_update_info(png, info);
   if (e->trigger == -1) misbehave(png, e, "info boom"), (void)0;
}

static void prow_cb(png_structp png, png_bytep row, png_uint_32 n, int pass)
{
   (void)row;
   (void)n;
   (void)pass;
   misbehave(png, (errlog *)png_get_error_ptr(png), "row boom");
}

static void pend_cb(png_structp png, png_infop info)
{
   (void)info;
   misbehave(png, (errlog *)png_get_error_ptr(png), "end boom");
}

static void pinfo_boom_cb(png_structp png, png_infop info)
{
   (void)info;
   misbehave(png, (errlog *)png_get_error_ptr(png), "info boom");
}

static int try_progressive(membuf *f, errlog *e, int which, size_t chunk)
{
   png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, e, err_fn, warn_fn);
   png_infop info = png_create_info_struct(png);
   size_t pos = 0;
   int jv;
   CHECK(png && info);
   jv = setjmp(png_jmpbuf(png));
   if (jv == 0) {
      png_set_progressive_read_fn(png, e, which == P_INFO ? pinfo_boom_cb : pinfo_cb, which == P_ROW ? prow_cb : NULL,
          which == P_END ? pend_cb : NULL);
      while (pos < f->len) {
         size_t n = f->len - pos < chunk ? f->len - pos : chunk;
         png_process_data(png, info, f->data + pos, n);
         pos += n;
      }
   }
   png_destroy_read_struct(&png, &info, NULL);
   return jv;
}

static void test_progressive_errors(void)
{
   static const int modes[] = {M_PNG_ERROR, M_PNG_LONGJMP, M_DIRECT_LONGJMP};
   membuf f;
   int which, mi, rep, il, count = 0;
   size_t chunk;
   errlog e;
   memset(&f, 0, sizeof f);
   for (il = 0; il < 2; il++) {
      mb_free(&f);
      write_file(&f, il, 1);
      for (which = P_INFO; which <= P_END; which++)
         for (mi = 0; mi < 3; mi++)
            for (rep = 0; rep < 4; rep++)
               for (chunk = 1; chunk <= 4096; chunk *= 64) {
                  int jv;
                  memset(&e, 0, sizeof e);
                  e.mode = modes[mi];
                  e.trigger = which == P_ROW ? 1 + rep * 5 : 1;
                  e.jump_value = 20 + mi;
                  jv = try_progressive(&f, &e, which, chunk);
                  CHECK(e.calls >= e.trigger);
                  if (mi == 0) CHECK(jv == 1 && e.errors == 1);
                  else CHECK(jv == e.jump_value);
                  count++;
               }
   }
   /* truncated progressive data is not an error (the application just stops feeding); then it is destroyed */
   memset(&e, 0, sizeof e);
   e.trigger = 1000000;
   {
      membuf t = f;
      t.len = f.len / 2;
      CHECK(try_progressive(&t, &e, P_END, 17) == 0);
   }
   CHECK(try_progressive(&f, &e, P_END, 4096) == 0);
   mb_free(&f);
   printf("progressive callbacks that raise errors: %d scenarios ok\n", count);
}

/* ---- the default handlers: png_error with no handler installed prints and longjmps ------------------- */
static void test_default_handlers(void)
{
   png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   png_infop info = png_create_info_struct(png);
   membuf empty;
   int jv, i;
   memset(&empty, 0, sizeof empty);
   for (i = 0; i < 3; i++) {
      jv = setjmp(png_jmpbuf(png));
      if (jv == 0) {
         png_set_read_fn(png, &empty, mb_read);
         png_read_info(png, info);
      }
      CHECK(jv == 1);
   }
   png_destroy_read_struct(&png, &info, NULL);
   printf("default error handler ok\n");
}

int main(void)
{
   test_truncated_and_corrupt();
   test_read_callbacks();
   test_write_failures();
   test_warning_longjmp();
   test_progressive_errors();
   test_default_handlers();
   printf("errors: PASS\n");
   return 0;
}
