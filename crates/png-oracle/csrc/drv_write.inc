/* ---- write sessions ---- */
static uint8_t **make_rows(const DWriteCase *c, size_t *bufsz_out)
{
   uint32_t i;
   size_t bufsz = c->row_stride + 64;
   uint8_t **rows = (uint8_t **)malloc((size_t)(c->height ? c->height : 1) * sizeof *rows);
   for (i = 0; i < c->height; ++i) {
      size_t off = (size_t)i * c->row_stride, avail = off < c->pix_len ? c->pix_len - off : 0;
      rows[i] = (uint8_t *)calloc(bufsz, 1);
      memcpy(rows[i], c->pix + off, avail < c->row_stride ? avail : c->row_stride);
   }
   *bufsz_out = bufsz;
   return rows;
}

static void run_row_ops(S *s, const DWriteCase *c, unsigned long prev, unsigned long now)
{
   size_t k;
   for (k = 0; k < c->row_ops.n; ++k) {
      const DOp *op = &c->row_ops.ops[k];
      if ((unsigned long)op->i[0] > prev && (unsigned long)op->i[0] <= now) apply_op(s, s->png, s->info, op);
   }
}

static void write_body(S *s, const DWriteCase *c)
{
   png_structp png = s->png;
   png_infop info = s->info;
   uint8_t **rows = NULL;
   size_t bufsz = 0;
   uint32_t i;
   unsigned long counter = 0;
   png_set_write_fn(png, s, on_write, on_flush);
   apply_ops(s, png, info, c->png_ops);
   if (!(c->flags & WF_NO_IHDR))
      png_set_IHDR(png, info, c->width, c->height, c->bit_depth, c->color_type, c->interlace, c->compression, c->filter);
   apply_ops(s, png, info, c->info_ops);
   rows = make_rows(c, &bufsz);
   s->cs = rows;   /* freed by write_cleanup */
   if (c->mode == WM_PNG) {
      png_set_rows(png, info, rows);
      png_write_png(png, info, (int)c->arg, NULL);
      TP("END\n");
      return;
   }
   png_write_info(png, info);
   TP("INFO out=%zu\n", s->out.len);
   apply_ops(s, png, info, c->after_ops);
   if (c->mode == WM_IMAGE) {
      png_write_image(png, rows);
      counter = (unsigned long)c->height * (unsigned long)s->passes;
   } else {
      int pass;
      unsigned long group = (c->mode == WM_ROWS_BULK && c->arg > 0) ? (unsigned long)c->arg : 1;
      for (pass = 0; pass < s->passes; ++pass) {
         for (i = 0; i < c->height;) {
            unsigned long n = (c->height - i < group) ? c->height - i : group, prev = counter;
            if (c->mode == WM_ROWS_BULK) png_write_rows(png, rows + i, (png_uint_32)n);
            else png_write_row(png, rows[i]);
            i += (uint32_t)n;
            counter += n;
            run_row_ops(s, c, prev, counter);
         }
      }
   }
   TP("ROWS %lu out=%zu\n", counter, s->out.len);
   if (!(c->flags & WF_NO_END)) {
      if (!(c->flags & WF_END_NULL) && !(c->flags & WF_INFO_AS_END)) {
         size_t k;
         for (k = 0; k < c->end_ops.n; ++k) apply_op(s, png, s->end_info, &c->end_ops.ops[k]);
      }
      png_write_end(png, (c->flags & WF_END_NULL) ? NULL : (c->flags & WF_INFO_AS_END) ? info : s->end_info);
      TP("END\n");
   }
}

uint8_t *DRV_FN(write)(const DWriteCase *c, size_t *tracelen, uint8_t **bytes, size_t *byteslen)
{
   S *s = (S *)calloc(1, sizeof *s);
   s->is_write = 1;
   s->passes = 1;
   s->verbose = (c->flags & WF_VERBOSE) != 0;
   s->png = png_create_write_struct_2(PNG_LIBPNG_VER_STRING, s, on_error, on_warning, NULL, drv_zalloc, drv_zfree);
   s->info = png_create_info_struct(s->png);
   s->end_info = png_create_info_struct(s->png);
   if (setjmp(png_jmpbuf(s->png)) == 0) {
      write_body(s, c);
      TP("DONE\n");
   } else {
      TP("ABORT\n");
   }
   TP("OUT len=%zu hash=%016llx\n", s->out.len, (unsigned long long)fnv((const uint8_t *)s->out.p, s->out.len));
   if (s->cs) {
      uint8_t **rows = (uint8_t **)s->cs;
      uint32_t i;
      for (i = 0; i < c->height; ++i) free(rows[i]);
      free(rows);
   }
   png_destroy_info_struct(s->png, &s->end_info);
   png_destroy_write_struct(&s->png, &s->info);
   *byteslen = s->out.len;
   if (!s->out.p) { s->out.p = (char *)malloc(1); s->out.p[0] = 0; }
   *bytes = (uint8_t *)s->out.p;
   {
      uint8_t *r = finish_trace(s, tracelen);
      free(s);
      return r;
   }
}
