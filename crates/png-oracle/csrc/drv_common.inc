/* ---- transcript buffer ---- */
typedef struct { char *p; size_t len, cap; } Buf;

static void bput(Buf *b, const void *src, size_t n)
{
   if (b->len + n + 1 > b->cap) {
      size_t nc = b->cap ? b->cap : 4096;
      while (nc < b->len + n + 1) nc *= 2;
      b->p = (char *)realloc(b->p, nc);
      b->cap = nc;
   }
   if (n) memcpy(b->p + b->len, src, n);
   b->len += n;
   b->p[b->len] = 0;
}

static void bputs(Buf *b, const char *s) { bput(b, s, strlen(s)); }

static void bprintf(Buf *b, const char *fmt, ...)
{
   char tmp[1024];
   va_list ap;
   int n;
   va_start(ap, fmt);
   n = vsnprintf(tmp, sizeof tmp, fmt, ap);
   va_end(ap);
   if (n < 0) return;
   if ((size_t)n < sizeof tmp) { bput(b, tmp, (size_t)n); return; }
   {
      char *big = (char *)malloc((size_t)n + 1);
      va_start(ap, fmt);
      vsnprintf(big, (size_t)n + 1, fmt, ap);
      va_end(ap);
      bput(b, big, (size_t)n);
      free(big);
   }
}

/* Printable ASCII except '\\' and '"' verbatim, everything else \xNN. */
static void besc(Buf *b, const uint8_t *s, size_t n)
{
   size_t i;
   for (i = 0; i < n; ++i) {
      uint8_t c = s[i];
      if (c >= 0x20 && c <= 0x7e && c != '\\' && c != '"') bput(b, &c, 1);
      else bprintf(b, "\\x%02x", c);
   }
}

static void bhex(Buf *b, const uint8_t *s, size_t n)
{
   size_t i;
   for (i = 0; i < n; ++i) bprintf(b, "%02x", s[i]);
}

static uint64_t fnv(const uint8_t *p, size_t n)
{
   uint64_t h = 1469598103934665603ULL;
   size_t i;
   for (i = 0; i < n; ++i) { h ^= p[i]; h *= 1099511628211ULL; }
   return h;
}

static uint64_t dbits(double d) { uint64_t u; memcpy(&u, &d, 8); return u; }

/* ---- session ---- */
typedef struct S {
   Buf t;                       /* transcript */
   png_structp png;
   png_infop info, end_info;
   const uint8_t *data; size_t len, pos;   /* memory source */
   int verbose;
   int is_write;
   /* user callbacks configured by ops */
   int uc_ret;                  /* user chunk callback return value */
   int ut_mode, ut_xor;         /* user transform */
   int passes;                  /* png_set_interlace_handling() result (1 if not called) */
   int handled;                 /* png_set_interlace_handling() was called */
   int start_image;             /* png_start_read_image instead of png_read_update_info */
   /* write */
   Buf out;
   /* progressive / image buffers */
   const void *cs;              /* the case being run */
   uint8_t *img; size_t img_rb; uint32_t img_h;
   int img_ok;
   size_t row_rb;               /* rowbytes after png_read_update_info */
   uint32_t row_w; int row_pdepth;
   unsigned long nrows;
   int prog_rows_null;
   int info_cb_seen;
   /* buffers allocated by the driver for libpng (row buffers); freed in finish_trace even when an error longjmp'ed
    * out of the code that allocated them (they used to leak, tens of MB per session for large mutated IHDRs) */
   void **trk; size_t ntrk, ctrk;
} S;

static void *trk_add(S *s, void *p)
{
   if (s->ntrk == s->ctrk) {
      s->ctrk = s->ctrk ? s->ctrk * 2 : 64;
      s->trk = (void **)realloc(s->trk, s->ctrk * sizeof *s->trk);
   }
   s->trk[s->ntrk++] = p;
   return p;
}
static void *tmalloc(S *s, size_t n) { return trk_add(s, malloc(n ? n : 1)); }
static void *tcalloc(S *s, size_t n) { return trk_add(s, calloc(1, n ? n : 1)); }
static void trk_free(S *s)
{
   size_t i;
   for (i = 0; i < s->ntrk; ++i) free(s->trk[i]);
   free(s->trk);
   s->trk = NULL; s->ntrk = s->ctrk = 0;
}

#define TP(...) bprintf(&s->t, __VA_ARGS__)

static void on_error(png_structp png, png_const_charp msg)
{
   S *s = (S *)png_get_error_ptr(png);
   bputs(&s->t, "E ");
   besc(&s->t, (const uint8_t *)msg, strlen(msg));
   bputs(&s->t, "\n");
   png_longjmp(png, 1);
}

static void on_warning(png_structp png, png_const_charp msg)
{
   S *s = (S *)png_get_error_ptr(png);
   bputs(&s->t, "W ");
   besc(&s->t, (const uint8_t *)msg, strlen(msg));
   bputs(&s->t, "\n");
}

static void on_read(png_structp png, png_bytep buf, size_t n)
{
   S *s = (S *)png_get_io_ptr(png);
   if (n > s->len - s->pos) png_error(png, "Read Error");
   memcpy(buf, s->data + s->pos, n);
   s->pos += n;
}

static void on_write(png_structp png, png_bytep buf, size_t n)
{
   S *s = (S *)png_get_io_ptr(png);
   bput(&s->out, buf, n);
}

static void on_flush(png_structp png)
{
   S *s = (S *)png_get_io_ptr(png);
   TP("FLUSH out=%zu\n", s->out.len);
}

/* Finish a session: hand the transcript to the caller. */
/* libpng's own allocations (png_read_png row buffers, progressive row buffers, ...) are uninitialised, and
 * png_combine_row keeps the destination's padding bits of a partial last byte, so the original's output would depend on
 * the malloc state (undefined behaviour in the reference, not a behaviour to port). Zeroing allocations make the
 * reference deterministic; the Rust port allocates zero-filled buffers. Used by every session of the driver. */
static png_voidp drv_zalloc(png_structp png, png_alloc_size_t n)
{
   (void)png;
   return calloc(1, n ? (size_t)n : 1);
}
static void drv_zfree(png_structp png, png_voidp p)
{
   (void)png;
   free(p);
}

static uint8_t *finish_trace(S *s, size_t *outlen)
{
   *outlen = s->t.len;
   trk_free(s);
   if (!s->t.p) { s->t.p = (char *)malloc(1); s->t.p[0] = 0; }
   return (uint8_t *)s->t.p;
}

static void row_line(S *s, const char *tag, unsigned long idx, const uint8_t *row, size_t n)
{
   TP("R %s %lu %016llx", tag, idx, (unsigned long long)fnv(row, n));
   if (s->verbose) { TP(" "); bhex(&s->t, row, n); }
   TP("\n");
}
