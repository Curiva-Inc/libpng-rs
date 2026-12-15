/* ---- simplified API sessions ---- */
static int32_t stride_for(int mode, const png_image *im)
{
   int32_t tight = (int32_t)PNG_IMAGE_ROW_STRIDE(*im);
   switch (mode) {
   case 1: return tight;
   case 2: return -tight;
   case 3: return tight + 7;
   default: return 0;
   }
}

static void image_line(Buf *t, const char *tag, const png_image *im)
{
   bprintf(t, "%s v=%u w=%u h=%u fmt=%x flags=%x cmap=%u woe=%u msg=", tag, (unsigned)im->version, (unsigned)im->width,
           (unsigned)im->height, (unsigned)im->format, (unsigned)im->flags, (unsigned)im->colormap_entries,
           (unsigned)im->warning_or_error);
   besc(t, (const uint8_t *)im->message, strnlen(im->message, sizeof im->message));
   bputs(t, "\n");
}

uint8_t *DRV_FN(sread)(const DSimpleRead *c, size_t *outlen)
{
   S *s = (S *)calloc(1, sizeof *s);
   int round, rounds = c->two_pass ? 2 : 1;
   png_image image;
   memset(&image, 0, sizeof image);
   s->verbose = c->verbose;
   for (round = 0; round < rounds; ++round) {
      const char *pre = round ? "SR2" : "SR";
      int ret;
      FILE *fp = NULL;
      image.version = c->version_bad ? 0 : PNG_IMAGE_VERSION;
      if (c->source == 1) {
         fp = fmemopen((void *)c->data, c->len ? c->len : 1, "rb");
         if (c->len == 0) { fclose(fp); fp = fopen("/dev/null", "rb"); }
         ret = png_image_begin_read_from_stdio(&image, fp);
      } else
         ret = png_image_begin_read_from_memory(&image, c->data, c->len);
      TP("%s begin ret=%d\n", pre, ret);
      image_line(&s->t, "SR info", &image);
      if (ret) {
         uint32_t fmt = c->format == 0xFFFFFFFFU ? image.format : c->format;
         png_color bg, *bgp = NULL;
         int32_t stride;
         size_t bufsz, guard = 64, tight, cm_size = 0;
         uint8_t *buf, *cmap = NULL;
         if (c->bg_mode) { bg.red = c->bg[0]; bg.green = c->bg[1]; bg.blue = c->bg[2]; bgp = &bg; }
         image.format = fmt;
         if (c->set_flags != 0xFFFFFFFFU) image.flags = c->set_flags;
         stride = stride_for(c->stride_mode, &image);
         tight = (size_t)PNG_IMAGE_BUFFER_SIZE(image, (stride < 0 ? -stride : stride == 0 ? (int32_t)PNG_IMAGE_ROW_STRIDE(image) : stride));
         bufsz = tight;
         buf = (uint8_t *)malloc(bufsz + guard);
         memset(buf, 0xaa, bufsz + guard);
         if ((fmt & PNG_FORMAT_FLAG_COLORMAP) && !c->no_colormap) {
            cm_size = (size_t)PNG_IMAGE_COLORMAP_SIZE(image);
            cmap = (uint8_t *)malloc(cm_size + guard);
            memset(cmap, 0xaa, cm_size + guard);
         }
         ret = png_image_finish_read(&image, bgp, buf, stride, cmap);
         TP("%s finish ret=%d\n", pre, ret);
         image_line(&s->t, "SR info", &image);
         {
            unsigned h = image.height, i;
            size_t rowb = (size_t)PNG_IMAGE_PIXEL_COMPONENT_SIZE(fmt) * (size_t)(stride < 0 ? -stride : stride == 0 ? (int32_t)PNG_IMAGE_ROW_STRIDE(image) : stride);
            TP("SR buf size=%zu rowbytes=%zu hash=%016llx guard=%016llx\n", bufsz, rowb, (unsigned long long)fnv(buf, bufsz),
               (unsigned long long)fnv(buf + bufsz, guard));
            for (i = 0; ret && rowb && i < h; ++i) row_line(s, "simg", i, buf + (size_t)i * rowb, rowb);
            if (cmap) TP("SR cmap size=%zu hash=%016llx guard=%016llx\n", cm_size, (unsigned long long)fnv(cmap, cm_size),
                         (unsigned long long)fnv(cmap + cm_size, guard));
         }
         free(buf); free(cmap);
      }
      png_image_free(&image);
      if (fp) fclose(fp);
      TP("SR freed opaque=%d\n", image.opaque != NULL);
      /* re-use of the png_image: keep only what a caller would keep */
      { png_uint_32 w = image.width, h = image.height; (void)w; (void)h; }
      memset(&image, 0, sizeof image);
   }
   {
      uint8_t *r = finish_trace(s, outlen);
      free(s);
      return r;
   }
}

uint8_t *DRV_FN(swrite)(const DSimpleWrite *c, size_t *tracelen, uint8_t **bytes, size_t *byteslen)
{
   S *s = (S *)calloc(1, sizeof *s);
   png_image image;
   int32_t stride;
   size_t need, cm_need, guard = 64;
   uint8_t *buf, *cmap = NULL, *mem = NULL;
   png_alloc_size_t mbytes = 0;
   int ret;
   memset(&image, 0, sizeof image);
   image.version = c->version_bad ? 0 : PNG_IMAGE_VERSION;
   image.width = c->width; image.height = c->height; image.format = c->format; image.flags = c->flags;
   image.colormap_entries = c->colormap_entries;
   stride = stride_for(c->stride_mode, &image);
   need = (size_t)PNG_IMAGE_BUFFER_SIZE(image, (stride < 0 ? -stride : stride == 0 ? (int32_t)PNG_IMAGE_ROW_STRIDE(image) : stride));
   buf = (uint8_t *)calloc(need + guard, 1);
   memcpy(buf, c->buffer, c->buffer_len < need ? c->buffer_len : need);
   cm_need = (size_t)PNG_IMAGE_SAMPLE_SIZE(image.format) * 256;
   if (c->colormap) {
      cmap = (uint8_t *)calloc(cm_need + guard, 1);
      memcpy(cmap, c->colormap, c->colormap_len < cm_need ? c->colormap_len : cm_need);
   }
   TP("SW stride=%d need=%zu\n", (int)stride, need);
   if (c->api == 1) {
      char *mbuf = NULL; size_t msz = 0;
      FILE *fp = open_memstream(&mbuf, &msz);
      ret = png_image_write_to_stdio(&image, fp, c->convert_to_8bit, buf, stride, cmap);
      fclose(fp);
      TP("SW stdio ret=%d len=%zu\n", ret, msz);
      s->out.p = mbuf; s->out.len = msz; s->out.cap = msz + 1;
   } else {
      ret = png_image_write_to_memory(&image, NULL, &mbytes, c->convert_to_8bit, buf, stride, cmap);
      TP("SW size ret=%d bytes=%zu\n", ret, (size_t)mbytes);
      image_line(&s->t, "SW info", &image);
      if (ret || c->mem_mode == 2) {
         png_alloc_size_t cap = mbytes;
         size_t acap;
         if (c->mem_mode == 1 && cap > 0) cap -= 1;
         if (c->mem_mode == 2) {
            ret = png_image_write_to_memory(&image, NULL, &cap, c->convert_to_8bit, buf, stride, cmap);
            TP("SW count ret=%d bytes=%zu\n", ret, (size_t)cap);
         } else {
            acap = (size_t)cap;
            mem = (uint8_t *)malloc(acap + guard);
            memset(mem, 0xaa, acap + guard);
            ret = png_image_write_to_memory(&image, mem, &cap, c->convert_to_8bit, buf, stride, cmap);
            TP("SW write ret=%d bytes=%zu\n", ret, (size_t)cap);
            if (ret) bput(&s->out, mem, (size_t)cap);
            TP("SW guard=%016llx\n", (unsigned long long)fnv(mem + acap, guard));
         }
      }
   }
   image_line(&s->t, "SW info", &image);
   TP("OUT len=%zu hash=%016llx\n", s->out.len, (unsigned long long)fnv((const uint8_t *)s->out.p, s->out.len));
   png_image_free(&image);
   free(buf); free(cmap); free(mem);
   *byteslen = s->out.len;
   if (!s->out.p) { s->out.p = (char *)malloc(1); s->out.p[0] = 0; }
   *bytes = (uint8_t *)s->out.p;
   {
      uint8_t *r = finish_trace(s, tracelen);
      free(s);
      return r;
   }
}
