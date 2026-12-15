/* ---- op execution (shared by read and write sessions) ---- */
static DBlob blob_of(const DOp *op, int k)
{
   DBlob none = { NULL, 0 };
   return (k < op->nblobs) ? op->blobs[k] : none;
}

static char *cstr_of(DBlob b)
{
   char *s = (char *)malloc(b.n + 1);
   if (b.n) memcpy(s, b.p, b.n);
   s[b.n] = 0;
   return s;
}

/* png_chunk of 4 bytes name (padded with zeros if shorter) */
static void name4(DBlob b, png_byte out[5])
{
   size_t i;
   for (i = 0; i < 4; ++i) out[i] = (i < b.n) ? b.p[i] : 0;
   out[4] = 0;
}

static unsigned le16(const uint8_t *p) { return (unsigned)p[0] | ((unsigned)p[1] << 8); }
static int32_t le32s(const uint8_t *p)
{
   return (int32_t)((uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24));
}
static double lef64(const uint8_t *p)
{
   uint64_t u = 0; double d; int k;
   for (k = 7; k >= 0; --k) u = (u << 8) | p[k];
   memcpy(&d, &u, 8);
   return d;
}

static void user_transform_cb(png_structp png, png_row_infop ri, png_bytep row)
{
   S *s = (S *)png_get_user_transform_ptr(png);
   TP("UT row=%u pass=%d w=%u rb=%zu ct=%d bd=%d ch=%d pd=%d\n", (unsigned)png_get_current_row_number(png),
      (int)png_get_current_pass_number(png), (unsigned)ri->width, ri->rowbytes, (int)ri->color_type,
      (int)ri->bit_depth, (int)ri->channels, (int)ri->pixel_depth);
   if (s->ut_mode == 1) {
      size_t i;
      for (i = 0; i < ri->rowbytes; ++i) row[i] ^= (png_byte)s->ut_xor;
   }
}

static void read_status_cb(png_structp png, png_uint_32 row, int pass)
{
   S *s = (S *)png_get_io_ptr(png);
   TP("S %u %d\n", (unsigned)row, pass);
}

static void write_status_cb(png_structp png, png_uint_32 row, int pass)
{
   S *s = (S *)png_get_io_ptr(png);
   TP("WS %u %d\n", (unsigned)row, pass);
}

static int user_chunk_cb(png_structp png, png_unknown_chunkp c)
{
   S *s = (S *)png_get_user_chunk_ptr(png);
   TP("UC \"");
   besc(&s->t, c->name, strlen((const char *)c->name));
   TP("\" size=%zu loc=%d hash=%016llx ret=%d\n", c->size, (int)c->location,
      (unsigned long long)fnv(c->data, c->size), s->uc_ret);
   return s->uc_ret;
}

static png_color_16 color16_of(const DOp *op, int o)
{
   png_color_16 c;
   memset(&c, 0, sizeof c);
   c.index = (png_byte)op->i[o + 0];
   c.red = (png_uint_16)op->i[o + 1];
   c.green = (png_uint_16)op->i[o + 2];
   c.blue = (png_uint_16)op->i[o + 3];
   c.gray = (png_uint_16)op->i[o + 4];
   return c;
}

/* Applies one op to png (and info / end_info for chunk setters). */
static void apply_op(S *s, png_structp png, png_infop info, const DOp *op)
{
   switch (op->code) {
   /* ---- read transforms ---- */
   case OP_EXPAND: png_set_expand(png); break;
   case OP_PALETTE_TO_RGB: png_set_palette_to_rgb(png); break;
   case OP_EXPAND_GRAY_1_2_4_TO_8: png_set_expand_gray_1_2_4_to_8(png); break;
   case OP_TRNS_TO_ALPHA: png_set_tRNS_to_alpha(png); break;
   case OP_EXPAND_16: png_set_expand_16(png); break;
   case OP_GRAY_TO_RGB: png_set_gray_to_rgb(png); break;
   case OP_STRIP_16: png_set_strip_16(png); break;
   case OP_SCALE_16: png_set_scale_16(png); break;
   case OP_STRIP_ALPHA: png_set_strip_alpha(png); break;
   case OP_BACKGROUND:
   case OP_BACKGROUND_FIXED: {
      png_color_16 c = color16_of(op, 0), *fb = NULL;
      if (op->i[7] != 0 && png_get_bKGD(png, info, &fb) != 0 && fb != NULL) c = *fb;
      if (op->code == OP_BACKGROUND)
         png_set_background(png, &c, (int)op->i[5], (int)op->i[6], op->d[0]);
      else
         png_set_background_fixed(png, &c, (int)op->i[5], (int)op->i[6], (png_fixed_point)op->i[8]);
      break;
   }
   case OP_GAMMA: {
      double file = op->d[1];
      if (op->i[0] != 0) { double g; if (png_get_gAMA(png, info, &g) != 0) file = g; }
      png_set_gamma(png, op->d[0], file);
      break;
   }
   case OP_GAMMA_FIXED: {
      png_fixed_point file = (png_fixed_point)op->i[2];
      if (op->i[0] != 0) { png_fixed_point g; if (png_get_gAMA_fixed(png, info, &g) != 0) file = g; }
      png_set_gamma_fixed(png, (png_fixed_point)op->i[1], file);
      break;
   }
   case OP_ALPHA_MODE: png_set_alpha_mode(png, (int)op->i[0], op->d[0]); break;
   case OP_ALPHA_MODE_FIXED: png_set_alpha_mode_fixed(png, (int)op->i[0], (png_fixed_point)op->i[1]); break;
   case OP_RGB_TO_GRAY: png_set_rgb_to_gray(png, (int)op->i[0], op->d[0], op->d[1]); break;
   case OP_RGB_TO_GRAY_FIXED:
      png_set_rgb_to_gray_fixed(png, (int)op->i[0], (png_fixed_point)op->i[1], (png_fixed_point)op->i[2]);
      break;
   case OP_QUANTIZE: {
      DBlob pal = blob_of(op, 0), hist = blob_of(op, 1);
      png_color *p = NULL, *fp = NULL;
      png_uint_16 *h = NULL;
      int n = 0; size_t k;
      if (pal.n >= 3) {
         n = (int)(pal.n / 3);
         p = (png_color *)malloc((size_t)n * sizeof(png_color));
         for (k = 0; k < (size_t)n; ++k) { p[k].red = pal.p[3 * k]; p[k].green = pal.p[3 * k + 1]; p[k].blue = pal.p[3 * k + 2]; }
      } else if (op->i[3] != 0) {
         int np = 0;
         if (png_get_PLTE(png, info, &fp, &np) != 0 && np > 0) {
            p = (png_color *)malloc((size_t)np * sizeof(png_color));
            memcpy(p, fp, (size_t)np * sizeof(png_color));
            n = np;
         } else {
            TP("OP quantize skipped (no PLTE)\n");
            break;
         }
      }
      if (op->i[2] != 0 && hist.n >= 2) {
         size_t nh = hist.n / 2;
         h = (png_uint_16 *)malloc(nh * sizeof(png_uint_16));
         for (k = 0; k < nh; ++k) h[k] = (png_uint_16)le16(hist.p + 2 * k);
      }
      png_set_quantize(png, p, n, (int)op->i[0], h, (int)op->i[1]);
      /* libpng keeps the palette pointer: leak it for the life of the session on purpose (freed with the process) */
      break;
   }
   case OP_SHIFT: {
      png_color_8 c, *fs = NULL;
      memset(&c, 0, sizeof c);
      c.red = (png_byte)op->i[0]; c.green = (png_byte)op->i[1]; c.blue = (png_byte)op->i[2];
      c.gray = (png_byte)op->i[3]; c.alpha = (png_byte)op->i[4];
      if (op->i[5] != 0) {
         if (png_get_sBIT(png, info, &fs) != 0 && fs != NULL) c = *fs;
         else { TP("OP shift skipped (no sBIT)\n"); break; }
      }
      png_set_shift(png, &c);
      break;
   }
   case OP_SWAP: png_set_swap(png); break;
   case OP_INVERT_MONO: png_set_invert_mono(png); break;
   case OP_BGR: png_set_bgr(png); break;
   case OP_PACKING: png_set_packing(png); break;
   case OP_PACKSWAP: png_set_packswap(png); break;
   case OP_SWAP_ALPHA: png_set_swap_alpha(png); break;
   case OP_INVERT_ALPHA: png_set_invert_alpha(png); break;
   case OP_FILLER: png_set_filler(png, (png_uint_32)op->i[0], (int)op->i[1]); break;
   case OP_ADD_ALPHA: png_set_add_alpha(png, (png_uint_32)op->i[0], (int)op->i[1]); break;
   case OP_INTERLACE_HANDLING:
      s->passes = png_set_interlace_handling(png);
      s->handled = 1;
      TP("OP passes=%d\n", s->passes);
      break;
   case OP_USER_TRANSFORM:
      s->ut_mode = (int)op->i[0];
      s->ut_xor = (int)op->i[1];
      if (s->is_write) png_set_write_user_transform_fn(png, user_transform_cb);
      else png_set_read_user_transform_fn(png, user_transform_cb);
      png_set_user_transform_info(png, s, (int)op->i[2], (int)op->i[3]);
      break;
   case OP_STATUS_FN:
      if (s->is_write) png_set_write_status_fn(png, write_status_cb);
      else png_set_read_status_fn(png, read_status_cb);
      break;
   case OP_CRC_ACTION: png_set_crc_action(png, (int)op->i[0], (int)op->i[1]); break;
   case OP_BENIGN_ERRORS: png_set_benign_errors(png, (int)op->i[0]); break;
   case OP_CHECK_INVALID_INDEX: png_set_check_for_invalid_index(png, (int)op->i[0]); break;
   case OP_USER_LIMITS: png_set_user_limits(png, (png_uint_32)op->i[0], (png_uint_32)op->i[1]); break;
   case OP_CHUNK_CACHE_MAX: png_set_chunk_cache_max(png, (png_uint_32)op->i[0]); break;
   case OP_CHUNK_MALLOC_MAX: png_set_chunk_malloc_max(png, (png_alloc_size_t)op->i[0]); break;
   case OP_KEEP_UNKNOWN: {
      DBlob l = blob_of(op, 0);
      png_set_keep_unknown_chunks(png, (int)op->i[0], l.n ? l.p : NULL, (int)(l.n / 5));
      break;
   }
   case OP_USER_CHUNK_FN:
      s->uc_ret = (int)op->i[0];
      png_set_read_user_chunk_fn(png, s, user_chunk_cb);
      break;
   case OP_SET_OPTION: {
      int r = png_set_option(png, (int)op->i[0], (int)op->i[1]);
      TP("OP set_option %d %d -> %d\n", (int)op->i[0], (int)op->i[1], r);
      break;
   }
   case OP_PERMIT_MNG: {
      png_uint_32 r = png_permit_mng_features(png, (png_uint_32)op->i[0]);
      TP("OP permit_mng %u -> %u\n", (unsigned)op->i[0], (unsigned)r);
      break;
   }
   case OP_COMPRESSION_BUFFER_SIZE: png_set_compression_buffer_size(png, (size_t)op->i[0]); break;
   case OP_SIG_BYTES: png_set_sig_bytes(png, (int)op->i[0]); break;

   /* ---- write options ---- */
   case OP_FILTER: png_set_filter(png, (int)op->i[0], (int)op->i[1]); break;
   case OP_FILTER_HEURISTICS: {
      DBlob w = blob_of(op, 0), c = blob_of(op, 1);
      int n = (int)op->i[1], k;
      double *wd = (double *)calloc((size_t)(n > 0 ? n : 1) + 1, sizeof(double));
      double *cd = (double *)calloc(8, sizeof(double));
      for (k = 0; k < n && (size_t)(k + 1) * 8 <= w.n; ++k) wd[k] = lef64(w.p + 8 * (size_t)k);
      for (k = 0; k < 6 && (size_t)(k + 1) * 8 <= c.n; ++k) cd[k] = lef64(c.p + 8 * (size_t)k);
      png_set_filter_heuristics(png, (int)op->i[0], n, w.n ? wd : NULL, c.n ? cd : NULL);
      free(wd); free(cd);
      break;
   }
   case OP_FILTER_HEURISTICS_FIXED: {
      DBlob w = blob_of(op, 0), c = blob_of(op, 1);
      int n = (int)op->i[1], k;
      png_fixed_point *wd = (png_fixed_point *)calloc((size_t)(n > 0 ? n : 1) + 1, sizeof(png_fixed_point));
      png_fixed_point *cd = (png_fixed_point *)calloc(8, sizeof(png_fixed_point));
      for (k = 0; k < n && (size_t)(k + 1) * 4 <= w.n; ++k) wd[k] = le32s(w.p + 4 * (size_t)k);
      for (k = 0; k < 6 && (size_t)(k + 1) * 4 <= c.n; ++k) cd[k] = le32s(c.p + 4 * (size_t)k);
      png_set_filter_heuristics_fixed(png, (int)op->i[0], n, w.n ? wd : NULL, c.n ? cd : NULL);
      free(wd); free(cd);
      break;
   }
   case OP_COMPRESSION_LEVEL: png_set_compression_level(png, (int)op->i[0]); break;
   case OP_COMPRESSION_MEM_LEVEL: png_set_compression_mem_level(png, (int)op->i[0]); break;
   case OP_COMPRESSION_STRATEGY: png_set_compression_strategy(png, (int)op->i[0]); break;
   case OP_COMPRESSION_WINDOW_BITS: png_set_compression_window_bits(png, (int)op->i[0]); break;
   case OP_COMPRESSION_METHOD: png_set_compression_method(png, (int)op->i[0]); break;
   case OP_TEXT_COMPRESSION_LEVEL: png_set_text_compression_level(png, (int)op->i[0]); break;
   case OP_TEXT_COMPRESSION_MEM_LEVEL: png_set_text_compression_mem_level(png, (int)op->i[0]); break;
   case OP_TEXT_COMPRESSION_STRATEGY: png_set_text_compression_strategy(png, (int)op->i[0]); break;
   case OP_TEXT_COMPRESSION_WINDOW_BITS: png_set_text_compression_window_bits(png, (int)op->i[0]); break;
   case OP_TEXT_COMPRESSION_METHOD: png_set_text_compression_method(png, (int)op->i[0]); break;
   case OP_SET_FLUSH: png_set_flush(png, (int)op->i[0]); break;
   case OP_WRITE_FLUSH: png_write_flush(png); break;
   case OP_WRITE_CHUNK: {
      png_byte nm[5];
      DBlob d = blob_of(op, 1);
      name4(blob_of(op, 0), nm);
      png_write_chunk(png, nm, d.n ? d.p : (const png_byte *)"", d.n);
      break;
   }
   case OP_WRITE_CHUNK_PIECES: {
      png_byte nm[5];
      DBlob d = blob_of(op, 1);
      size_t piece = op->i[0] > 0 ? (size_t)op->i[0] : 1, off = 0;
      name4(blob_of(op, 0), nm);
      png_write_chunk_start(png, nm, (png_uint_32)d.n);
      while (off < d.n) {
         size_t n = d.n - off < piece ? d.n - off : piece;
         png_write_chunk_data(png, d.p + off, n);
         off += n;
      }
      png_write_chunk_end(png);
      break;
   }

   /* ---- info (chunk) setters ---- */
   case OP_PLTE: {
      DBlob b = blob_of(op, 0);
      size_t n = b.n / 3, k;
      png_color *p = (png_color *)calloc(n ? n : 1, sizeof(png_color));
      for (k = 0; k < n; ++k) { p[k].red = b.p[3 * k]; p[k].green = b.p[3 * k + 1]; p[k].blue = b.p[3 * k + 2]; }
      png_set_PLTE(png, info, p, op->i[0] >= 0 ? (int)op->i[0] : (int)n);
      free(p);
      break;
   }
   case OP_TRNS: {
      DBlob b = blob_of(op, 0);
      png_color_16 c = color16_of(op, 0);
      int n = op->i[6] >= 0 ? (int)op->i[6] : (int)b.n;
      png_set_tRNS(png, info, op->i[5] ? NULL : (png_bytep)(b.n ? b.p : (const uint8_t *)""), n, op->i[7] ? NULL : &c);
      break;
   }
   case OP_BKGD: { png_color_16 c = color16_of(op, 0); png_set_bKGD(png, info, &c); break; }
   case OP_CHRM:
      png_set_cHRM(png, info, op->d[0], op->d[1], op->d[2], op->d[3], op->d[4], op->d[5], op->d[6], op->d[7]);
      break;
   case OP_CHRM_FIXED:
      png_set_cHRM_fixed(png, info, (png_fixed_point)op->i[0], (png_fixed_point)op->i[1], (png_fixed_point)op->i[2],
                         (png_fixed_point)op->i[3], (png_fixed_point)op->i[4], (png_fixed_point)op->i[5],
                         (png_fixed_point)op->i[6], (png_fixed_point)op->i[7]);
      break;
   case OP_CHRM_XYZ:
      png_set_cHRM_XYZ(png, info, op->d[0], op->d[1], op->d[2], op->d[3], op->d[4], op->d[5], op->d[6], op->d[7], op->d[8]);
      break;
   case OP_CHRM_XYZ_FIXED:
      png_set_cHRM_XYZ_fixed(png, info, (png_fixed_point)op->i[0], (png_fixed_point)op->i[1], (png_fixed_point)op->i[2],
                             (png_fixed_point)op->i[3], (png_fixed_point)op->i[4], (png_fixed_point)op->i[5],
                             (png_fixed_point)op->i[6], (png_fixed_point)op->i[7], (png_fixed_point)op->i[8]);
      break;
   case OP_GAMA: png_set_gAMA(png, info, op->d[0]); break;
   case OP_GAMA_FIXED: png_set_gAMA_fixed(png, info, (png_fixed_point)op->i[0]); break;
   case OP_SRGB: png_set_sRGB(png, info, (int)op->i[0]); break;
   case OP_SRGB_GAMA_CHRM: png_set_sRGB_gAMA_and_cHRM(png, info, (int)op->i[0]); break;
   case OP_ICCP: {
      char *name = cstr_of(blob_of(op, 0));
      DBlob p = blob_of(op, 1);
      png_set_iCCP(png, info, name, (int)op->i[0], p.n ? p.p : (const png_byte *)"", (png_uint_32)p.n);
      free(name);
      break;
   }
   case OP_SBIT: {
      png_color_8 c;
      memset(&c, 0, sizeof c);
      c.red = (png_byte)op->i[0]; c.green = (png_byte)op->i[1]; c.blue = (png_byte)op->i[2];
      c.gray = (png_byte)op->i[3]; c.alpha = (png_byte)op->i[4];
      png_set_sBIT(png, info, &c);
      break;
   }
   case OP_SPLT: {
      png_sPLT_t sp;
      DBlob e = blob_of(op, 1);
      size_t n = e.n / 10, k;
      png_sPLT_entry *en = (png_sPLT_entry *)calloc(n ? n : 1, sizeof(png_sPLT_entry));
      char *name = cstr_of(blob_of(op, 0));
      for (k = 0; k < n; ++k) {
         en[k].red = (png_uint_16)le16(e.p + 10 * k); en[k].green = (png_uint_16)le16(e.p + 10 * k + 2);
         en[k].blue = (png_uint_16)le16(e.p + 10 * k + 4); en[k].alpha = (png_uint_16)le16(e.p + 10 * k + 6);
         en[k].frequency = (png_uint_16)le16(e.p + 10 * k + 8);
      }
      memset(&sp, 0, sizeof sp);
      sp.name = name; sp.depth = (png_byte)op->i[0]; sp.entries = en; sp.nentries = (png_int_32)n;
      png_set_sPLT(png, info, &sp, 1);
      free(en); free(name);
      break;
   }
   case OP_TEXT: {
      png_text t;
      DBlob key = blob_of(op, 0), txt = blob_of(op, 1), lang = blob_of(op, 2), lk = blob_of(op, 3);
      char *k = cstr_of(key), *x = cstr_of(txt), *l = cstr_of(lang), *lkk = cstr_of(lk);
      memset(&t, 0, sizeof t);
      t.compression = (int)op->i[0];
      t.key = k;
      t.text = (op->i[1] & 1) ? NULL : x;
      t.text_length = (op->i[3] >= 0) ? (size_t)op->i[3] : txt.n;
      t.itxt_length = (op->i[3] >= 0) ? (size_t)op->i[3] : txt.n;
      t.lang = (op->i[1] & 2) ? NULL : l;
      t.lang_key = (op->i[1] & 4) ? NULL : lkk;
      png_set_text(png, info, &t, 1);
      free(k); free(x); free(l); free(lkk);
      break;
   }
   case OP_TEXT_DIRECT_NULL: png_set_text(png, info, NULL, (int)op->i[0]); break;
   case OP_TIME: {
      png_time t;
      t.year = (png_uint_16)op->i[0]; t.month = (png_byte)op->i[1]; t.day = (png_byte)op->i[2];
      t.hour = (png_byte)op->i[3]; t.minute = (png_byte)op->i[4]; t.second = (png_byte)op->i[5];
      png_set_tIME(png, info, &t);
      break;
   }
   case OP_HIST: {
      DBlob b = blob_of(op, 0);
      size_t n = b.n / 2, k;
      png_uint_16 *h = (png_uint_16 *)calloc(256 > n ? 256 : n, sizeof(png_uint_16));
      for (k = 0; k < n; ++k) h[k] = (png_uint_16)le16(b.p + 2 * k);
      png_set_hIST(png, info, h);
      free(h);
      break;
   }
   case OP_OFFS: png_set_oFFs(png, info, (png_int_32)op->i[0], (png_int_32)op->i[1], (int)op->i[2]); break;
   case OP_PCAL: {
      char *purpose = cstr_of(blob_of(op, 0)), *units = cstr_of(blob_of(op, 1));
      int np = (int)op->i[3], k;
      char **params = (char **)calloc((size_t)(np > 0 ? np : 1) + 1, sizeof(char *));
      for (k = 0; k < np; ++k) params[k] = cstr_of(blob_of(op, 2 + k));
      png_set_pCAL(png, info, purpose, (png_int_32)op->i[0], (png_int_32)op->i[1], (int)op->i[2], np, units,
                   np > 0 ? params : NULL);
      for (k = 0; k < np; ++k) free(params[k]);
      free(params); free(purpose); free(units);
      break;
   }
   case OP_SCAL: png_set_sCAL(png, info, (int)op->i[0], op->d[0], op->d[1]); break;
   case OP_SCAL_S: {
      char *w = cstr_of(blob_of(op, 0)), *h = cstr_of(blob_of(op, 1));
      png_set_sCAL_s(png, info, (int)op->i[0], w, h);
      free(w); free(h);
      break;
   }
   case OP_SCAL_FIXED:
      png_set_sCAL_fixed(png, info, (int)op->i[0], (png_fixed_point)op->i[1], (png_fixed_point)op->i[2]);
      break;
   case OP_PHYS: png_set_pHYs(png, info, (png_uint_32)op->i[0], (png_uint_32)op->i[1], (int)op->i[2]); break;
   case OP_CICP:
      png_set_cICP(png, info, (png_byte)op->i[0], (png_byte)op->i[1], (png_byte)op->i[2], (png_byte)op->i[3]);
      break;
   case OP_CLLI: png_set_cLLI(png, info, op->d[0], op->d[1]); break;
   case OP_CLLI_FIXED: png_set_cLLI_fixed(png, info, (png_uint_32)op->i[0], (png_uint_32)op->i[1]); break;
   case OP_MDCV:
      png_set_mDCV(png, info, op->d[0], op->d[1], op->d[2], op->d[3], op->d[4], op->d[5], op->d[6], op->d[7], op->d[8],
                   op->d[9]);
      break;
   case OP_MDCV_FIXED:
      png_set_mDCV_fixed(png, info, (png_fixed_point)op->i[0], (png_fixed_point)op->i[1], (png_fixed_point)op->i[2],
                         (png_fixed_point)op->i[3], (png_fixed_point)op->i[4], (png_fixed_point)op->i[5],
                         (png_fixed_point)op->i[6], (png_fixed_point)op->i[7], (png_uint_32)op->i[8],
                         (png_uint_32)op->i[9]);
      break;
   case OP_EXIF: {
      DBlob b = blob_of(op, 0);
      png_set_eXIf_1(png, info, op->i[0] >= 0 ? (png_uint_32)op->i[0] : (png_uint_32)b.n,
                     (png_bytep)(b.n ? b.p : (const uint8_t *)""));
      break;
   }
   case OP_EXIF_OLD: png_set_eXIf(png, info, (png_bytep)(const uint8_t *)""); break;
   case OP_UNKNOWN: {
      png_unknown_chunk u;
      DBlob d = blob_of(op, 1);
      memset(&u, 0, sizeof u);
      name4(blob_of(op, 0), u.name);
      u.data = (png_byte *)(d.n ? d.p : (const uint8_t *)"");
      u.size = d.n;
      u.location = (png_byte)op->i[0];
      png_set_unknown_chunks(png, info, &u, 1);
      break;
   }
   case OP_UNKNOWN_LOCATION: png_set_unknown_chunk_location(png, info, (int)op->i[0], (int)op->i[1]); break;
   case OP_INVALID: png_set_invalid(png, info, (int)op->i[0]); break;
   default: TP("OP unknown code %d\n", (int)op->code); break;
   }
}

static void apply_ops(S *s, png_structp png, png_infop info, DOps ops)
{
   size_t k;
   for (k = 0; k < ops.n; ++k) apply_op(s, png, info, &ops.ops[k]);
}
