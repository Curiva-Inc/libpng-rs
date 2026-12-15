/* ---- info dump: every getter of png.h that reports chunk data (format documented in docs/difftest.md) ---- */
static void dump_str(S *s, const uint8_t *p, size_t n)
{
   if (p == NULL) { TP("~"); return; }
   TP("\"");
   besc(&s->t, p, n);
   TP("\"");
}

#define FP(x) ((unsigned long long)dbits(x))

static void dump_info(S *s, png_infop info, const char *tag)
{
   png_structp png = s->png;
   png_uint_32 w = 0, h = 0, r;
   int bd = 0, ct = 0, il = 0, cm = 0, ft = 0;
   if (strcmp(tag, "endinfo") != 0) {   /* end_info never gets an IHDR: png_get_IHDR would only complain */
      r = png_get_IHDR(png, info, &w, &h, &bd, &ct, &il, &cm, &ft);
      TP("I %s IHDR ret=%u %u %u bd=%d ct=%d il=%d cm=%d ft=%d\n", tag, (unsigned)r, (unsigned)w, (unsigned)h, bd, ct, il,
         cm, ft);
      TP("I %s chan=%d rowbytes=%zu valid=%x\n", tag, (int)png_get_channels(png, info), png_get_rowbytes(png, info),
         (unsigned)png_get_valid(png, info, 0xffffffffU));
   } else {
      TP("I %s valid=%x\n", tag, (unsigned)png_get_valid(png, info, 0xffffffffU));
   }
   {
      png_fixed_point g = 0, a[9];
      double d = 0, da[9];
      png_uint_32 rf, rd;
      int k;
      rf = png_get_gAMA_fixed(png, info, &g);
      rd = png_get_gAMA(png, info, &d);
      TP("I %s gAMA %u", tag, (unsigned)((rf) != 0));
      if (rf) TP(" %d", (int)g);
      TP(" | %u", (unsigned)((rd) != 0));
      if (rd) TP(" %016llx", FP(d));
      TP("\n");
      {
         int intent = 0;
         rf = png_get_sRGB(png, info, &intent);
         TP("I %s sRGB %u", tag, (unsigned)((rf) != 0));
         if (rf) TP(" %d", intent);
         TP("\n");
      }
      {
         png_fixed_point v[8];
         double dv[8];
         rf = png_get_cHRM_fixed(png, info, &v[0], &v[1], &v[2], &v[3], &v[4], &v[5], &v[6], &v[7]);
         rd = png_get_cHRM(png, info, &dv[0], &dv[1], &dv[2], &dv[3], &dv[4], &dv[5], &dv[6], &dv[7]);
         TP("I %s cHRM %u", tag, (unsigned)((rf) != 0));
         if (rf) for (k = 0; k < 8; ++k) TP(" %d", (int)v[k]);
         TP(" | %u", (unsigned)((rd) != 0));
         if (rd) for (k = 0; k < 8; ++k) TP(" %016llx", FP(dv[k]));
         TP("\n");
      }
      rf = png_get_cHRM_XYZ_fixed(png, info, &a[0], &a[1], &a[2], &a[3], &a[4], &a[5], &a[6], &a[7], &a[8]);
      rd = png_get_cHRM_XYZ(png, info, &da[0], &da[1], &da[2], &da[3], &da[4], &da[5], &da[6], &da[7], &da[8]);
      TP("I %s cHRM_XYZ %u", tag, (unsigned)((rf) != 0));
      if (rf) for (k = 0; k < 9; ++k) TP(" %d", (int)a[k]);
      TP(" | %u", (unsigned)((rd) != 0));
      if (rd) for (k = 0; k < 9; ++k) TP(" %016llx", FP(da[k]));
      TP("\n");
   }
   {
      png_charp name = NULL; int comp = 0; png_bytep prof = NULL; png_uint_32 plen = 0;
      r = png_get_iCCP(png, info, &name, &comp, &prof, &plen);
      TP("I %s iCCP %u", tag, (unsigned)((r) != 0));
      if (r) {
         TP(" "); dump_str(s, (const uint8_t *)name, name ? strlen(name) : 0);
         TP(" comp=%d len=%u hash=%016llx", comp, (unsigned)plen, (unsigned long long)fnv(prof, plen));
      }
      TP("\n");
   }
   {
      png_color_8p sb = NULL;
      r = png_get_sBIT(png, info, &sb);
      TP("I %s sBIT %u", tag, (unsigned)((r) != 0));
      if (r && sb) TP(" %d %d %d %d %d", sb->red, sb->green, sb->blue, sb->gray, sb->alpha);
      TP("\n");
   }
   {
      png_textp tx = NULL; int nt = 0, k;
      png_uint_32 tr = png_get_text(png, info, &tx, &nt);
      TP("I %s text %u n=%d\n", tag, (unsigned)tr, nt);
      for (k = 0; k < nt && tx; ++k) {
         size_t n = tx[k].compression > 0 ? tx[k].itxt_length : tx[k].text_length;
         TP("I %s text[%d] comp=%d key=", tag, k, tx[k].compression);
         dump_str(s, (const uint8_t *)tx[k].key, tx[k].key ? strlen(tx[k].key) : 0);
         TP(" tlen=%zu ilen=%zu lang=", tx[k].text_length, tx[k].itxt_length);
         dump_str(s, (const uint8_t *)tx[k].lang, tx[k].lang ? strlen(tx[k].lang) : 0);
         TP(" lkey=");
         dump_str(s, (const uint8_t *)tx[k].lang_key, tx[k].lang_key ? strlen(tx[k].lang_key) : 0);
         TP(" text=");
         dump_str(s, (const uint8_t *)tx[k].text, tx[k].text ? n : 0);
         TP("\n");
      }
   }
   {
      png_timep tm = NULL;
      r = png_get_tIME(png, info, &tm);
      TP("I %s tIME %u", tag, (unsigned)((r) != 0));
      if (r && tm) TP(" %u %d %d %d %d %d", (unsigned)tm->year, tm->month, tm->day, tm->hour, tm->minute, tm->second);
      TP("\n");
   }
   {
      png_colorp pal = NULL; int np = 0;
      png_uint_32 rp = png_get_PLTE(png, info, &pal, &np);
      TP("I %s PLTE %u", tag, (unsigned)((rp) != 0));
      if (rp) TP(" n=%d", np);
      /* hash of the entries r,g,b in order */
      if (rp && pal) {
         int k;
         uint8_t *flat = (uint8_t *)malloc((size_t)(np > 0 ? np : 1) * 3);
         for (k = 0; k < np; ++k) { flat[3 * k] = pal[k].red; flat[3 * k + 1] = pal[k].green; flat[3 * k + 2] = pal[k].blue; }
         TP(" ent=%016llx", (unsigned long long)fnv(flat, (size_t)np * 3));
         if (getenv("DIFFTEST_PAL")) { TP(" "); bhex(&s->t, flat, (size_t)np * 3); }   /* debugging aid */
         free(flat);
      }
      TP("\n");
      {
         png_uint_16p hist = NULL;
         r = png_get_hIST(png, info, &hist);
         TP("I %s hIST %u", tag, (unsigned)((r) != 0));
         if (r && hist) {
            int k;
            uint8_t *flat = (uint8_t *)malloc((size_t)(np > 0 ? np : 1) * 2);
            for (k = 0; k < np; ++k) { flat[2 * k] = (uint8_t)(hist[k] & 255); flat[2 * k + 1] = (uint8_t)(hist[k] >> 8); }
            TP(" n=%d hash=%016llx", np, (unsigned long long)fnv(flat, (size_t)np * 2));
            free(flat);
         }
         TP("\n");
      }
   }
   {
      png_int_32 x = 0, y = 0; int u = 0;
      r = png_get_oFFs(png, info, &x, &y, &u);
      TP("I %s oFFs %u", tag, (unsigned)((r) != 0));
      if (r) TP(" %d %d %d", (int)x, (int)y, u);
      TP("\n");
   }
   {
      png_charp purpose = NULL, units = NULL; png_charpp params = NULL;
      png_int_32 x0 = 0, x1 = 0; int type = 0, nparams = 0, k;
      r = png_get_pCAL(png, info, &purpose, &x0, &x1, &type, &nparams, &units, &params);
      TP("I %s pCAL %u", tag, (unsigned)((r) != 0));
      if (r) {
         TP(" "); dump_str(s, (const uint8_t *)purpose, purpose ? strlen(purpose) : 0);
         TP(" %d %d type=%d n=%d units=", (int)x0, (int)x1, type, nparams);
         dump_str(s, (const uint8_t *)units, units ? strlen(units) : 0);
         for (k = 0; k < nparams && params; ++k) { TP(" "); dump_str(s, (const uint8_t *)params[k], params[k] ? strlen(params[k]) : 0); }
      }
      TP("\n");
   }
   {
      int unit = 0; png_fixed_point fw = 0, fh = 0; double dw = 0, dh = 0; png_charp sw = NULL, sh = NULL;
      png_uint_32 rf = 0;
      jmp_buf saved;
      TP("I %s sCAL", tag);
      memcpy(saved, png_jmpbuf(png), sizeof saved);
      if (setjmp(png_jmpbuf(png)) == 0) {
         rf = png_get_sCAL_fixed(png, info, &unit, &fw, &fh);
         TP(" %u", (unsigned)(rf != 0));
         if (rf) TP(" %d %d %d", unit, (int)fw, (int)fh);
      } else {
         TP(" ERR");
      }
      memcpy(png_jmpbuf(png), saved, sizeof saved);
      rf = png_get_sCAL(png, info, &unit, &dw, &dh);
      TP(" | %u", (unsigned)((rf) != 0));
      if (rf) TP(" %d %016llx %016llx", unit, FP(dw), FP(dh));
      rf = png_get_sCAL_s(png, info, &unit, &sw, &sh);
      TP(" | %u", (unsigned)((rf) != 0));
      if (rf) { TP(" %d ", unit); dump_str(s, (const uint8_t *)sw, sw ? strlen(sw) : 0); TP(" "); dump_str(s, (const uint8_t *)sh, sh ? strlen(sh) : 0); }
      TP("\n");
   }
   {
      png_uint_32 rx = 0, ry = 0; int u = 0, k, xf, yf;
      r = png_get_pHYs(png, info, &rx, &ry, &u);
      TP("I %s pHYs %u", tag, (unsigned)((r) != 0));
      if (r) TP(" %u %u %d", (unsigned)rx, (unsigned)ry, u);
      r = png_get_pHYs_dpi(png, info, &rx, &ry, &u);
      TP(" | %u", (unsigned)((r) != 0));
      if (r) TP(" %u %u %d", (unsigned)rx, (unsigned)ry, u);
      TP("\n");
      TP("I %s units ppm=%u,%u,%u aspect=%d,%016llx offmic=%d,%d offpix=%d,%d ppi=%u,%u,%u\n", tag,
         (unsigned)png_get_x_pixels_per_meter(png, info), (unsigned)png_get_y_pixels_per_meter(png, info),
         (unsigned)png_get_pixels_per_meter(png, info), (int)png_get_pixel_aspect_ratio_fixed(png, info),
         FP((double)png_get_pixel_aspect_ratio(png, info)), (int)png_get_x_offset_microns(png, info),
         (int)png_get_y_offset_microns(png, info), (int)png_get_x_offset_pixels(png, info),
         (int)png_get_y_offset_pixels(png, info), (unsigned)png_get_x_pixels_per_inch(png, info),
         (unsigned)png_get_y_pixels_per_inch(png, info), (unsigned)png_get_pixels_per_inch(png, info));
      xf = (int)png_get_x_offset_inches_fixed(png, info);
      yf = (int)png_get_y_offset_inches_fixed(png, info);
      TP("I %s inches offx=%d,%016llx offy=%d,%016llx\n", tag, xf,
         FP((double)png_get_x_offset_inches(png, info)), yf,
         FP((double)png_get_y_offset_inches(png, info)));
      (void)k;
   }
   {
      png_bytep ta = NULL; int nt = 0; png_color_16p tc = NULL;
      r = png_get_tRNS(png, info, &ta, &nt, &tc);
      TP("I %s tRNS %u", tag, (unsigned)((r) != 0));
      if (r) {
         TP(" n=%d", nt);
         if (ta) TP(" alpha=%016llx", (unsigned long long)fnv(ta, (size_t)(nt > 0 ? nt : 0)));
         else TP(" alpha=~");
         if (tc) TP(" color=%d,%d,%d,%d,%d", tc->index, tc->red, tc->green, tc->blue, tc->gray);
         else TP(" color=~");
      }
      TP("\n");
   }
   {
      png_color_16p bk = NULL;
      r = png_get_bKGD(png, info, &bk);
      TP("I %s bKGD %u", tag, (unsigned)((r) != 0));
      if (r && bk) TP(" %d,%d,%d,%d,%d", bk->index, bk->red, bk->green, bk->blue, bk->gray);
      TP("\n");
   }
   {
      png_sPLT_tp sp = NULL; int n = png_get_sPLT(png, info, &sp), k;
      TP("I %s sPLT n=%d\n", tag, n);
      for (k = 0; k < n && sp; ++k) {
         int e;
         uint8_t *flat = (uint8_t *)malloc((size_t)(sp[k].nentries > 0 ? sp[k].nentries : 1) * 10);
         for (e = 0; e < sp[k].nentries; ++e) {
            png_sPLT_entryp en = &sp[k].entries[e];
            flat[10 * e] = (uint8_t)(en->red & 255); flat[10 * e + 1] = (uint8_t)(en->red >> 8);
            flat[10 * e + 2] = (uint8_t)(en->green & 255); flat[10 * e + 3] = (uint8_t)(en->green >> 8);
            flat[10 * e + 4] = (uint8_t)(en->blue & 255); flat[10 * e + 5] = (uint8_t)(en->blue >> 8);
            flat[10 * e + 6] = (uint8_t)(en->alpha & 255); flat[10 * e + 7] = (uint8_t)(en->alpha >> 8);
            flat[10 * e + 8] = (uint8_t)(en->frequency & 255); flat[10 * e + 9] = (uint8_t)(en->frequency >> 8);
         }
         TP("I %s sPLT[%d] ", tag, k);
         dump_str(s, (const uint8_t *)sp[k].name, sp[k].name ? strlen(sp[k].name) : 0);
         TP(" depth=%d n=%d hash=%016llx\n", sp[k].depth, (int)sp[k].nentries,
            (unsigned long long)fnv(flat, (size_t)(sp[k].nentries > 0 ? sp[k].nentries : 0) * 10));
         free(flat);
      }
   }
   {
      png_bytep ex = NULL; png_uint_32 ne = 0;
      r = png_get_eXIf_1(png, info, &ne, &ex);
      TP("I %s eXIf %u", tag, (unsigned)((r) != 0));
      if (r) TP(" n=%u hash=%016llx", (unsigned)ne, (unsigned long long)fnv(ex, ex ? ne : 0));
      TP("\n");
   }
   {
      png_byte c0 = 0, c1 = 0, c2 = 0, c3 = 0;
      r = png_get_cICP(png, info, &c0, &c1, &c2, &c3);
      TP("I %s cICP %u", tag, (unsigned)((r) != 0));
      if (r) TP(" %d %d %d %d", c0, c1, c2, c3);
      TP("\n");
   }
   {
      png_uint_32 a = 0, b = 0, rf; double da = 0, db_ = 0; png_uint_32 rd;
      rf = png_get_cLLI_fixed(png, info, &a, &b);
      rd = png_get_cLLI(png, info, &da, &db_);
      TP("I %s cLLI %u", tag, (unsigned)((rf) != 0));
      if (rf) TP(" %u %u", (unsigned)a, (unsigned)b);
      TP(" | %u", (unsigned)((rd) != 0));
      if (rd) TP(" %016llx %016llx", FP(da), FP(db_));
      TP("\n");
   }
   {
      png_fixed_point v[8]; png_uint_32 mx = 0, mn = 0, rf, rd; double dv[8], dmx = 0, dmn = 0; int k;
      rf = png_get_mDCV_fixed(png, info, &v[0], &v[1], &v[2], &v[3], &v[4], &v[5], &v[6], &v[7], &mx, &mn);
      rd = png_get_mDCV(png, info, &dv[0], &dv[1], &dv[2], &dv[3], &dv[4], &dv[5], &dv[6], &dv[7], &dmx, &dmn);
      TP("I %s mDCV %u", tag, (unsigned)((rf) != 0));
      if (rf) { for (k = 0; k < 8; ++k) TP(" %d", (int)v[k]); TP(" %u %u", (unsigned)mx, (unsigned)mn); }
      TP(" | %u", (unsigned)((rd) != 0));
      if (rd) { for (k = 0; k < 8; ++k) TP(" %016llx", FP(dv[k])); TP(" %016llx %016llx", FP(dmx), FP(dmn)); }
      TP("\n");
   }
   {
      png_unknown_chunkp uc = NULL; int n = png_get_unknown_chunks(png, info, &uc), k;
      TP("I %s unknown n=%d\n", tag, n);
      for (k = 0; k < n && uc; ++k) {
         TP("I %s unknown[%d] ", tag, k);
         dump_str(s, uc[k].name, strlen((const char *)uc[k].name));
         TP(" size=%zu loc=%d hash=%016llx\n", uc[k].size, (int)uc[k].location,
            (unsigned long long)fnv(uc[k].data, uc[k].size));
      }
   }
   TP("I %s misc rgb2gray=%d palmax=%d\n", tag, (int)png_get_rgb_to_gray_status(png), (int)png_get_palette_max(png, info));
}

