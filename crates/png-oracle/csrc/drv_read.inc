/* ---- read sessions ---- */
static const unsigned ADAM7_XSTART[7] = { 0, 4, 0, 2, 0, 1, 0 };
static const unsigned ADAM7_YSTART[7] = { 0, 0, 4, 0, 2, 0, 1 };
static const unsigned ADAM7_XINC[7] = { 8, 8, 4, 4, 2, 2, 1 };
static const unsigned ADAM7_YINC[7] = { 8, 8, 8, 4, 4, 2, 2 };

static unsigned adam7_pass_rows(unsigned w, unsigned h, int pass)
{
   unsigned rows = (h + ADAM7_YINC[pass] - 1 - ADAM7_YSTART[pass]) / ADAM7_YINC[pass];
   unsigned cols = (w + ADAM7_XINC[pass] - 1 - ADAM7_XSTART[pass]) / ADAM7_XINC[pass];
   return cols > 0 ? rows : 0;
}

static size_t adam7_pass_rowbytes(unsigned w, int pass, unsigned pixel_depth)
{
   unsigned cols = (w + ADAM7_XINC[pass] - 1 - ADAM7_XSTART[pass]) / ADAM7_XINC[pass];
   return ((size_t)pixel_depth * cols + 7) >> 3;
}

/* Buffer size for one output row: generous, libpng may write more than rowbytes when update_info was skipped. */
static size_t row_bufsize(size_t rb, unsigned w)
{
   size_t big = (size_t)w * 8 + 64;
   return (rb > big ? rb : big) + 64;
}

static void pad_check(S *s, unsigned long idx, const uint8_t *row, size_t rb, size_t bufsz)
{
   size_t k;
   for (k = rb; k < bufsz; ++k)
      if (row[k] != 0xaa) { TP("PAD %lu %016llx\n", idx, (unsigned long long)fnv(row + rb, bufsz - rb)); return; }
}

static void read_rows_loop(S *s, const DReadCase *c, png_infop info)
{
   png_structp png = s->png;
   unsigned w = png_get_image_width(png, info), h = png_get_image_height(png, info);
   int il = png_get_interlace_type(png, info);
   size_t rb = png_get_rowbytes(png, info);
   size_t bufsz = row_bufsize(rb, w);
   unsigned long total = 0, i;
   int variant = (int)c->arg;
   uint8_t *row = (uint8_t *)tcalloc(s, bufsz), *dsp = (uint8_t *)tcalloc(s, bufsz);
   if (s->handled) total = (unsigned long)h * (unsigned long)s->passes;
   else if (il == PNG_INTERLACE_ADAM7) { int p; for (p = 0; p < 7; ++p) total += adam7_pass_rows(w, h, p); }
   else total = h;
   TP("L total=%lu rb=%zu\n", total, rb);
   if (variant == RV_IMAGE) {
      unsigned long n = h;   /* png_read_image takes `height` row buffers and loops over the passes itself */
      uint8_t **rows;
      unsigned long k;
      rows = (uint8_t **)tmalloc(s, (n ? n : 1) * sizeof *rows);
      for (k = 0; k < n; ++k) { rows[k] = (uint8_t *)tmalloc(s, bufsz); memset(rows[k], 0xaa, bufsz); }
      png_read_image(png, rows);
      for (k = 0; k < n && k < h; ++k) { row_line(s, "img", k, rows[k], rb); pad_check(s, k, rows[k], rb, bufsz); }
   } else if (variant == RV_ROWS) {
      unsigned long batch = (unsigned long)(c->arg2 & 0xffff), k;
      int with_dsp = (c->arg2 & 0x10000) != 0;
      uint8_t **rows, **dsps;
      if (batch == 0) batch = 1;
      rows = (uint8_t **)tmalloc(s, batch * sizeof *rows);
      dsps = (uint8_t **)tmalloc(s, batch * sizeof *dsps);
      for (k = 0; k < batch; ++k) { rows[k] = (uint8_t *)tcalloc(s, bufsz); dsps[k] = (uint8_t *)tcalloc(s, bufsz); }
      for (i = 0; i < total; i += batch) {
         unsigned long n = total - i < batch ? total - i : batch;
         for (k = 0; k < n; ++k) { memset(rows[k], 0xaa, bufsz); memset(dsps[k], 0x55, bufsz); }
         png_read_rows(png, rows, with_dsp ? dsps : NULL, (png_uint_32)n);
         for (k = 0; k < n; ++k) {
            row_line(s, "row", i + k, rows[k], rb);
            pad_check(s, i + k, rows[k], rb, bufsz);
            if (with_dsp) row_line(s, "dsp", i + k, dsps[k], rb);
         }
      }
   } else {
      for (i = 0; i < total; ++i) {
         memset(row, 0xaa, bufsz);
         memset(dsp, 0x55, bufsz);
         switch (variant) {
         case RV_ROW: png_read_row(png, row, NULL); break;
         case RV_ROW_DISPLAY: png_read_row(png, row, dsp); break;
         case RV_DISPLAY_ONLY: png_read_row(png, NULL, dsp); break;
         default: png_read_row(png, NULL, NULL); break;
         }
         if (variant == RV_ROW || variant == RV_ROW_DISPLAY) { row_line(s, "row", i, row, rb); pad_check(s, i, row, rb, bufsz); }
         if (variant == RV_ROW_DISPLAY || variant == RV_DISPLAY_ONLY) { row_line(s, "dsp", i, dsp, rb); }
      }
   }
   TP("P row=%u pass=%d\n", (unsigned)png_get_current_row_number(png), (int)png_get_current_pass_number(png));
}

static void read_end_part(S *s, const DReadCase *c)
{
   png_structp png = s->png;
   if (!(c->flags & RF_NO_END)) {
      png_read_end(png, (c->flags & RF_END_NULL) ? NULL : (c->flags & RF_END_SAME_INFO) ? s->info : s->end_info);
      TP("END\n");
   }
   dump_info(s, s->info, "fin");
   dump_info(s, s->end_info, "endinfo");
}

static void read_body(S *s, const DReadCase *c)
{
   png_structp png = s->png;
   png_set_read_fn(png, s, on_read);
   apply_ops(s, png, s->info, c->pre);
   if (c->sig_skip > 0) {
      s->pos = (size_t)c->sig_skip < s->len ? (size_t)c->sig_skip : s->len;
      png_set_sig_bytes(png, c->sig_skip);
   }
   if (c->mode == RM_IMAGE) {
      /* libpng's own png_malloc'd rows keep their (uninitialised) padding bits: preset 0xaa-filled rows when the
       * IHDR of the data can be parsed (png_read_png then uses them as they are). */
      uint8_t **pre_rows = NULL;
      unsigned pre_h = 0;
      if (s->len >= 24 && memcmp(s->data, "\x89PNG\r\n\x1a\n", 8) == 0) {
         unsigned w = ((unsigned)s->data[16] << 24) | ((unsigned)s->data[17] << 16) | ((unsigned)s->data[18] << 8) | s->data[19];
         unsigned h = ((unsigned)s->data[20] << 24) | ((unsigned)s->data[21] << 16) | ((unsigned)s->data[22] << 8) | s->data[23];
         /* (the 64 MiB bound on the preset rows keeps a mutated IHDR such as 65536 x 65536 from allocating tens of GB) */
         if (w >= 1 && w <= 65536 && h >= 1 && h <= 65536 && (unsigned long long)h * row_bufsize(0, w) <= (64ULL << 20)) {
            unsigned k;
            size_t bs = row_bufsize(0, w);
            pre_h = h;
            pre_rows = (uint8_t **)tmalloc(s, (size_t)h * sizeof *pre_rows);
            for (k = 0; k < h; ++k) { pre_rows[k] = (uint8_t *)tmalloc(s, bs); memset(pre_rows[k], 0xaa, bs); }
            png_set_rows(png, s->info, pre_rows);
         }
      }
      s->cs = pre_rows;   /* (the row buffers are freed with the session, see trk_free) */
      (void)pre_h;
      png_read_png(png, s->info, (int)c->arg, NULL);
      dump_info(s, s->info, "png");
      {
         png_bytepp rp = png_get_rows(png, s->info);
         unsigned h = png_get_image_height(png, s->info), i;
         size_t rb = png_get_rowbytes(png, s->info);
         for (i = 0; rp != NULL && i < h; ++i) row_line(s, "png", i, rp[i], rb);
      }
      dump_info(s, s->end_info, "endinfo");
      return;
   }
   png_read_info(png, s->info);
   dump_info(s, s->info, "info");
   if (c->mode == RM_INFO) { read_end_part(s, c); return; }
   apply_ops(s, png, s->info, c->post);
   if (c->flags & RF_START_IMAGE) { png_start_read_image(png); TP("OP start_image\n"); }
   else if (!(c->flags & RF_NO_UPDATE)) png_read_update_info(png, s->info);
   if (!(c->flags & RF_NO_UPDATE)) dump_info(s, s->info, "upd");
   read_rows_loop(s, c, s->info);
   read_end_part(s, c);
}

/* ---- progressive ---- */
static void prog_info_cb(png_structp png, png_infop info)
{
   S *s = (S *)png_get_progressive_ptr(png);
   const DReadCase *c = (const DReadCase *)s->cs;   /* stashed by prog_body */
   unsigned w, h;
   TP("PI\n");
   s->info_cb_seen = 1;
   dump_info(s, info, "info");
   apply_ops(s, png, info, c->post);
   if (c->flags & RF_START_IMAGE) { png_start_read_image(png); TP("OP start_image\n"); }
   else png_read_update_info(png, info);
   dump_info(s, info, "upd");
   w = png_get_image_width(png, info);
   h = png_get_image_height(png, info);
   s->row_rb = png_get_rowbytes(png, info);
   s->row_w = w;
   s->row_pdepth = (int)png_get_channels(png, info) * (int)png_get_bit_depth(png, info);
   s->img_rb = row_bufsize(s->row_rb, w);
   s->img_h = h;
   s->img = (uint8_t *)malloc((size_t)(h ? h : 1) * s->img_rb);
   memset(s->img, 0xaa, (size_t)(h ? h : 1) * s->img_rb);
}

static void prog_row_cb(png_structp png, png_bytep new_row, png_uint_32 row_num, int pass)
{
   S *s = (S *)png_get_progressive_ptr(png);
   TP("PR row=%u pass=%d ", (unsigned)row_num, pass);
   if (new_row == NULL) TP("null\n");
   else {
      size_t n = s->row_rb;
      if (!s->handled && s->img && png_get_interlace_type(png, s->info) == PNG_INTERLACE_ADAM7 && pass >= 0 && pass < 7)
         n = adam7_pass_rowbytes(s->row_w, pass, (unsigned)s->row_pdepth);
      if (n > s->row_rb) n = s->row_rb;
      TP("%016llx", (unsigned long long)fnv(new_row, n));
      if (s->verbose) { TP(" "); bhex(&s->t, new_row, n); }
      TP("\n");
      if (s->img && !s->prog_rows_null && row_num < s->img_h)
         png_progressive_combine_row(png, s->img + (size_t)row_num * s->img_rb, new_row);
   }
}

static void prog_end_cb(png_structp png, png_infop info)
{
   S *s = (S *)png_get_progressive_ptr(png);
   unsigned i;
   TP("PE\n");
   if (s->img)
      for (i = 0; i < s->img_h; ++i) {
         row_line(s, "img", i, s->img + (size_t)i * s->img_rb, s->row_rb);
         pad_check(s, i, s->img + (size_t)i * s->img_rb, s->row_rb, s->img_rb);
      }
   dump_info(s, info, "end");
}

static void prog_body(S *s, const DReadCase *c)
{
   png_structp png = s->png;
   size_t chunk = c->arg > 0 ? (size_t)c->arg : s->len, pos = 0;
   s->cs = c;
   s->prog_rows_null = (c->flags & RF_PROG_ROWS_NULL) != 0;
   png_set_progressive_read_fn(png, s, prog_info_cb, prog_row_cb, prog_end_cb);
   apply_ops(s, png, s->info, c->pre);
   if (c->sig_skip > 0) {
      pos = (size_t)c->sig_skip < s->len ? (size_t)c->sig_skip : s->len;
      png_set_sig_bytes(png, c->sig_skip);
   }
   while (pos < s->len) {
      size_t n = s->len - pos < chunk ? s->len - pos : chunk;
      png_process_data(png, s->info, (png_bytep)(s->data + pos), n);
      pos += n;
   }
   TP("P fed=%zu info_cb=%d\n", pos, s->info_cb_seen);
   dump_info(s, s->info, "fin");
}

uint8_t *DRV_FN(read)(const DReadCase *c, size_t *outlen)
{
   S *s = (S *)calloc(1, sizeof *s);
   s->data = c->data; s->len = c->len;
   s->verbose = (c->flags & RF_VERBOSE) != 0;
   s->passes = 1;
   s->png = png_create_read_struct_2(PNG_LIBPNG_VER_STRING, s, on_error, on_warning, NULL, drv_zalloc, drv_zfree);
   s->info = png_create_info_struct(s->png);
   s->end_info = png_create_info_struct(s->png);
   if (setjmp(png_jmpbuf(s->png)) == 0) {
      if (c->mode == RM_PROG) prog_body(s, c); else read_body(s, c);
      TP("DONE\n");
   } else {
      TP("ABORT\n");
   }
   png_destroy_read_struct(&s->png, &s->info, &s->end_info);
   free(s->img);
   {
      uint8_t *r = finish_trace(s, outlen);
      free(s);
      return r;
   }
}
