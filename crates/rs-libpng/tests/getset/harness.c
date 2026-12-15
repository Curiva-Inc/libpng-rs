/* Differential harness for get.rs / set.rs / mem.rs / rio.rs: runs scripted scenarios against the original libpng
 * (compiled from oracle/libpng + oracle/zlib, prebuilt config) and prints a trace.  tests/getset_diff.rs runs the same
 * scenarios against the Rust port and compares the traces line by line. */
#include "pngpriv.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>
#include <stdint.h>

static size_t g_limit = (size_t)-1;

static png_voidp my_malloc(png_structp p, png_alloc_size_t size)
{
   (void)p;
   if (size > g_limit) return NULL;
   return malloc(size ? size : 1);
}
static void my_free(png_structp p, png_voidp ptr) { (void)p; free(ptr); }

static void err_fn(png_structp p, png_const_charp m)
{
   printf("E: %s\n", m);
   png_longjmp(p, 1);
}
static void warn_fn(png_structp p, png_const_charp m)
{
   (void)p;
   printf("W: %s\n", m);
}

static void ps(const char *label, const void *s, size_t n)
{
   size_t k;
   const unsigned char *u = (const unsigned char *)s;
   printf("%s=\"", label);
   for (k = 0; k < n; ++k)
   {
      if (u[k] >= 32 && u[k] < 127 && u[k] != '"' && u[k] != '\\') putchar(u[k]);
      else printf("\\x%02x", u[k]);
   }
   printf("\"\n");
}
static void pcs(const char *label, const char *s)
{
   if (s == NULL) printf("%s=NULL\n", label); else ps(label, s, strlen(s));
}
static void dbl(const char *label, double d)
{
   uint64_t u; memcpy(&u, &d, 8);
   printf("%s=%016llx\n", label, (unsigned long long)u);
}
static void flt(const char *label, float f)
{
   uint32_t u; memcpy(&u, &f, 4);
   printf("%s=%08x\n", label, u);
}

static void dump(png_structp p, png_infop i)
{
   int k;
   printf("valid=%08x free_me=%08x\n", i->valid, i->free_me);
   printf("ihdr %u %u bd=%d ct=%d il=%d cm=%d ft=%d ch=%d pd=%d rb=%zu\n", i->width, i->height, i->bit_depth,
      i->color_type, i->interlace_type, i->compression_type, i->filter_type, i->channels, i->pixel_depth, i->rowbytes);
   printf("plte n=%d png_n=%d info_null=%d png_null=%d\n", i->num_palette, p->num_palette, i->palette == NULL,
      p->palette == NULL);
   for (k = 0; i->palette != NULL && k < i->num_palette; ++k)
      printf(" i[%d]=%02x%02x%02x\n", k, i->palette[k].red, i->palette[k].green, i->palette[k].blue);
   for (k = 0; p->palette != NULL && k < p->num_palette; ++k)
      printf(" p[%d]=%02x%02x%02x\n", k, p->palette[k].red, p->palette[k].green, p->palette[k].blue);
   if (i->palette != NULL)
   {
      unsigned sum = 0; for (k = 0; k < 256; ++k) sum += i->palette[k].red + i->palette[k].green + i->palette[k].blue;
      printf(" i.sum=%u\n", sum);
   }
   printf("trans n=%d info_alpha=%d png_alpha=%d color=%d,%d,%d,%d,%d\n", i->num_trans, i->trans_alpha != NULL,
      p->trans_alpha != NULL, i->trans_color.index, i->trans_color.red, i->trans_color.green, i->trans_color.blue,
      i->trans_color.gray);
   if (i->trans_alpha != NULL)
   {
      unsigned sum = 0; for (k = 0; k < 256; ++k) sum += i->trans_alpha[k];
      printf(" i.alpha0..3=%02x%02x%02x%02x sum=%u\n", i->trans_alpha[0], i->trans_alpha[1], i->trans_alpha[2],
         i->trans_alpha[3], sum);
   }
   if (p->trans_alpha != NULL)
   {
      unsigned sum = 0; for (k = 0; k < 256; ++k) sum += p->trans_alpha[k];
      printf(" p.alpha0..3=%02x%02x%02x%02x sum=%u\n", p->trans_alpha[0], p->trans_alpha[1], p->trans_alpha[2],
         p->trans_alpha[3], sum);
   }
   printf("hist null=%d", i->hist == NULL);
   for (k = 0; i->hist != NULL && k < i->num_palette; ++k) printf(" %u", i->hist[k]);
   printf("\n");
   printf("bkgd %d,%d,%d,%d,%d sbit %d,%d,%d,%d,%d\n", i->background.index, i->background.red, i->background.green,
      i->background.blue, i->background.gray, i->sig_bit.red, i->sig_bit.green, i->sig_bit.blue, i->sig_bit.gray,
      i->sig_bit.alpha);
   printf("text n=%d max=%d null=%d\n", i->num_text, i->max_text, i->text == NULL);
   for (k = 0; k < i->num_text; ++k)
   {
      png_text *t = &i->text[k];
      printf(" [%d] comp=%d tl=%zu il=%zu\n", k, t->compression, t->text_length, t->itxt_length);
      pcs("  key", t->key); pcs("  lang", t->lang); pcs("  lang_key", t->lang_key); pcs("  text", t->text);
   }
   printf("splt n=%d\n", i->splt_palettes_num);
   for (k = 0; k < i->splt_palettes_num; ++k)
   {
      png_sPLT_t *s = &i->splt_palettes[k]; int j;
      pcs(" name", s->name);
      printf(" depth=%d nentries=%d\n", s->depth, (int)s->nentries);
      for (j = 0; j < s->nentries; ++j)
         printf("  e %u %u %u %u %u\n", s->entries[j].red, s->entries[j].green, s->entries[j].blue,
            s->entries[j].alpha, s->entries[j].frequency);
   }
   printf("unknown n=%d\n", i->unknown_chunks_num);
   for (k = 0; k < i->unknown_chunks_num; ++k)
   {
      png_unknown_chunk *u = &i->unknown_chunks[k];
      ps(" name", u->name, 5);
      printf(" size=%zu loc=%d\n", u->size, u->location);
      ps(" data", u->data, u->size);
   }
   printf("pcal purpose="); pcs("", i->pcal_purpose);
   printf(" x0=%d x1=%d type=%d nparams=%d\n", i->pcal_X0, i->pcal_X1, i->pcal_type, i->pcal_nparams);
   pcs(" units", i->pcal_units);
   for (k = 0; i->pcal_params != NULL && k < i->pcal_nparams; ++k) pcs(" param", i->pcal_params[k]);
   printf("scal unit=%d\n", i->scal_unit); pcs(" w", i->scal_s_width); pcs(" h", i->scal_s_height);
   printf("phys %u %u %d offs %d %d %d\n", i->x_pixels_per_unit, i->y_pixels_per_unit, i->phys_unit_type, i->x_offset,
      i->y_offset, i->offset_unit_type);
   printf("time %d %d %d %d %d %d\n", i->mod_time.year, i->mod_time.month, i->mod_time.day, i->mod_time.hour,
      i->mod_time.minute, i->mod_time.second);
   printf("srgb=%d gamma=%d chrm=%d,%d,%d,%d,%d,%d,%d,%d\n", i->rendering_intent, i->gamma, i->cHRM.redx, i->cHRM.redy,
      i->cHRM.greenx, i->cHRM.greeny, i->cHRM.bluex, i->cHRM.bluey, i->cHRM.whitex, i->cHRM.whitey);
   printf("cicp %d %d %d %d clli %u %u\n", i->cicp_colour_primaries, i->cicp_transfer_function,
      i->cicp_matrix_coefficients, i->cicp_video_full_range_flag, i->maxCLL, i->maxFALL);
   printf("mdcv %u %u %u %u %u %u %u %u %u %u\n", i->mastering_red_x, i->mastering_red_y, i->mastering_green_x,
      i->mastering_green_y, i->mastering_blue_x, i->mastering_blue_y, i->mastering_white_x, i->mastering_white_y,
      i->mastering_maxDL, i->mastering_minDL);
   printf("exif n=%u null=%d\n", i->num_exif, i->exif == NULL);
   if (i->exif != NULL) ps(" exif", i->exif, i->num_exif);
   printf("iccp proflen=%u\n", i->iccp_proflen);
   pcs(" iccp_name", i->iccp_name);
   if (i->iccp_profile != NULL) ps(" iccp_profile", i->iccp_profile, i->iccp_proflen);
   printf("rows null=%d\n", i->row_pointers == NULL);
   printf("png: chunks=%u default=%d", p->num_chunk_list, p->unknown_default);
   for (k = 0; (unsigned)k < p->num_chunk_list; ++k)
      printf(" %c%c%c%c:%d", p->chunk_list[5*k], p->chunk_list[5*k+1], p->chunk_list[5*k+2], p->chunk_list[5*k+3],
         p->chunk_list[5*k+4]);
   printf("\n");
   printf("png: mng=%u benign_flags=%u uw=%u uh=%u cache=%u malloc_max=%zu pmax=%d idat_read=%zu zbuf=%zu\n",
      p->mng_features_permitted,
      p->flags & (PNG_FLAG_BENIGN_ERRORS_WARN | PNG_FLAG_APP_WARNINGS_WARN | PNG_FLAG_APP_ERRORS_WARN),
      p->user_width_max, p->user_height_max, p->user_chunk_cache_max, (size_t)p->user_chunk_malloc_max,
      p->num_palette_max, (size_t)p->IDAT_read_size, (size_t)p->zbuffer_size);
}

/* Public-getter view of the state. */
static void dump_getters(png_structp p, png_infop i)
{
   png_uint_32 w, h, rx, ry; int bd, ct, il, cm, ft, ut, unit, n, k, comp, intent;
   double d[10]; png_fixed_point f[10]; png_uint_32 u32a, u32b; png_int_32 ox, oy;
   png_colorp pal; png_bytep bp; png_uint_16p hp; png_color_16p c16; png_color_8p c8; png_timep tm;
   png_textp txt; png_charp cp, cp2, cp3; png_charpp cpp; png_sPLT_tp sp; png_unknown_chunkp up; png_uint_32 pl;
   png_byte b1, b2, b3, b4; float fl; png_bytep exif; png_uint_32 nexif;

   printf("-- getters\n");
   printf("g.valid all=%08x trns=%08x gama=%08x\n", png_get_valid(p, i, 0xffffffffU), png_get_valid(p, i, PNG_INFO_tRNS),
      png_get_valid(p, i, PNG_INFO_gAMA));
   printf("g.rowbytes=%zu rows_null=%d w=%u h=%u bd=%d ct=%d ft=%d il=%d cm=%d ch=%d\n", png_get_rowbytes(p, i),
      png_get_rows(p, i) == NULL, png_get_image_width(p, i), png_get_image_height(p, i), png_get_bit_depth(p, i),
      png_get_color_type(p, i), png_get_filter_type(p, i), png_get_interlace_type(p, i), png_get_compression_type(p, i),
      png_get_channels(p, i));
   printf("g.ppm x=%u y=%u both=%u ppi x=%u y=%u both=%u\n", png_get_x_pixels_per_meter(p, i),
      png_get_y_pixels_per_meter(p, i), png_get_pixels_per_meter(p, i), png_get_x_pixels_per_inch(p, i),
      png_get_y_pixels_per_inch(p, i), png_get_pixels_per_inch(p, i));
   flt("g.aspect", png_get_pixel_aspect_ratio(p, i));
   printf("g.aspect_fixed=%d\n", png_get_pixel_aspect_ratio_fixed(p, i));
   printf("g.off micro=%d,%d pixels=%d,%d\n", png_get_x_offset_microns(p, i), png_get_y_offset_microns(p, i),
      png_get_x_offset_pixels(p, i), png_get_y_offset_pixels(p, i));
   flt("g.off_in_x", png_get_x_offset_inches(p, i)); flt("g.off_in_y", png_get_y_offset_inches(p, i));
   { png_fixed_point fx = png_get_x_offset_inches_fixed(p, i); png_fixed_point fy = png_get_y_offset_inches_fixed(p, i);
     printf("g.off_in_fixed=%d,%d\n", fx, fy); }
   rx = ry = 0; ut = -1;
   n = (int)png_get_pHYs(p, i, &rx, &ry, &ut); printf("g.pHYs=%d %u %u %d\n", n, rx, ry, ut);
   rx = ry = 0; ut = -1;
   n = (int)png_get_pHYs_dpi(p, i, &rx, &ry, &ut); printf("g.pHYs_dpi=%d %u %u %d\n", n, rx, ry, ut);
   n = (int)png_get_oFFs(p, i, &ox, &oy, &ut); printf("g.oFFs=%d %d %d %d\n", n, n ? ox : 0, n ? oy : 0, n ? ut : 0);
   n = (int)png_get_gAMA_fixed(p, i, &f[0]); printf("g.gAMA_fixed=%d %d\n", n, n ? f[0] : 0);
   n = (int)png_get_gAMA(p, i, &d[0]); printf("g.gAMA=%d\n", n); if (n) dbl(" v", d[0]);
   n = (int)png_get_cHRM_fixed(p, i, &f[0], &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7]);
   printf("g.cHRM_fixed=%d", n); if (n) for (k = 0; k < 8; ++k) printf(" %d", f[k]); printf("\n");
   n = (int)png_get_cHRM(p, i, &d[0], &d[1], &d[2], &d[3], &d[4], &d[5], &d[6], &d[7]);
   printf("g.cHRM=%d\n", n); if (n) for (k = 0; k < 8; ++k) dbl(" v", d[k]);
   n = (int)png_get_cHRM_XYZ_fixed(p, i, &f[0], &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7], &f[8]);
   printf("g.cHRM_XYZ_fixed=%d", n); if (n) for (k = 0; k < 9; ++k) printf(" %d", f[k]); printf("\n");
   n = (int)png_get_cHRM_XYZ(p, i, &d[0], &d[1], &d[2], &d[3], &d[4], &d[5], &d[6], &d[7], &d[8]);
   printf("g.cHRM_XYZ=%d\n", n); if (n) for (k = 0; k < 9; ++k) dbl(" v", d[k]);
   intent = -1; n = (int)png_get_sRGB(p, i, &intent); printf("g.sRGB=%d %d\n", n, intent);
   cp = NULL; bp = NULL; pl = 0; comp = -1;
   n = (int)png_get_iCCP(p, i, &cp, &comp, &bp, &pl);
   printf("g.iCCP=%d proflen=%u comp=%d\n", n, n ? pl : 0, comp); if (n) pcs(" name", cp);
   n = png_get_sPLT(p, i, &sp); printf("g.sPLT=%d\n", n);
   n = (int)png_get_cICP(p, i, &b1, &b2, &b3, &b4); printf("g.cICP=%d %d %d %d %d\n", n, n ? b1 : 0, n ? b2 : 0, n ? b3 : 0, n ? b4 : 0);
   n = (int)png_get_cLLI_fixed(p, i, &u32a, &u32b); printf("g.cLLI_fixed=%d %u %u\n", n, n ? u32a : 0, n ? u32b : 0);
   n = (int)png_get_cLLI(p, i, &d[0], &d[1]); printf("g.cLLI=%d\n", n); if (n) { dbl(" a", d[0]); dbl(" b", d[1]); }
   n = (int)png_get_mDCV_fixed(p, i, &f[0], &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7], &u32a, &u32b);
   printf("g.mDCV_fixed=%d", n); if (n) { for (k = 0; k < 8; ++k) printf(" %d", f[k]); printf(" %u %u", u32a, u32b); } printf("\n");
   n = (int)png_get_mDCV(p, i, &d[0], &d[1], &d[2], &d[3], &d[4], &d[5], &d[6], &d[7], &d[8], &d[9]);
   printf("g.mDCV=%d\n", n); if (n) for (k = 0; k < 10; ++k) dbl(" v", d[k]);
   exif = NULL; nexif = 0; n = (int)png_get_eXIf_1(p, i, &nexif, &exif); printf("g.eXIf_1=%d %u\n", n, n ? nexif : 0);
   hp = NULL; n = (int)png_get_hIST(p, i, &hp); printf("g.hIST=%d\n", n);
   if (n) for (k = 0; k < i->num_palette; ++k) printf(" %u", hp[k]); if (n) printf("\n");
   n = (int)png_get_pCAL(p, i, &cp, &ox, &oy, &k, &comp, &cp2, &cpp);
   printf("g.pCAL=%d\n", n); if (n) { printf(" %d %d %d %d\n", ox, oy, k, comp); pcs(" purpose", cp); pcs(" units", cp2); }
   n = (int)png_get_sCAL_s(p, i, &unit, &cp, &cp2); printf("g.sCAL_s=%d %d\n", n, n ? unit : 0); if (n) { pcs(" w", cp); pcs(" h", cp2); }
   n = (int)png_get_sCAL(p, i, &unit, &d[0], &d[1]); printf("g.sCAL=%d %d\n", n, n ? unit : 0); if (n) { dbl(" w", d[0]); dbl(" h", d[1]); }
   n = (int)png_get_sCAL_fixed(p, i, &unit, &f[0], &f[1]); printf("g.sCAL_fixed=%d %d %d %d\n", n, n ? unit : 0, n ? f[0] : 0, n ? f[1] : 0);
   pal = NULL; n = (int)png_get_PLTE(p, i, &pal, &comp); printf("g.PLTE=%d %d\n", n, n ? comp : 0);
   c8 = NULL; n = (int)png_get_sBIT(p, i, &c8); printf("g.sBIT=%d\n", n);
   c16 = NULL; n = (int)png_get_bKGD(p, i, &c16); printf("g.bKGD=%d\n", n);
   tm = NULL; n = (int)png_get_tIME(p, i, &tm); printf("g.tIME=%d\n", n);
   bp = NULL; c16 = NULL; comp = -1; n = (int)png_get_tRNS(p, i, &bp, &comp, &c16);
   printf("g.tRNS=%d num=%d alpha_null=%d color_null=%d\n", n, comp, bp == NULL, c16 == NULL);
   txt = NULL; comp = -1; n = png_get_text(p, i, &txt, &comp); printf("g.text=%d num=%d\n", n, comp);
   n = png_get_unknown_chunks(p, i, &up); printf("g.unknown=%d\n", n);
   printf("g.limits uw=%u uh=%u cache=%u malloc=%zu\n", png_get_user_width_max(p), png_get_user_height_max(p),
      png_get_chunk_cache_max(p), (size_t)png_get_chunk_malloc_max(p));
   printf("g.cbs=%zu io_state=%u io_chunk=%u palette_max=%d rgb2gray=%d\n", png_get_compression_buffer_size(p),
      png_get_io_state(p), png_get_io_chunk_type(p), png_get_palette_max(p, i), png_get_rgb_to_gray_status(p));
   (void)w; (void)h; (void)bd; (void)ct; (void)il; (void)cm; (void)ft; (void)fl; (void)cpp; (void)cp3;
   w = h = 0; bd = ct = il = cm = ft = -1;
   n = (int)png_get_IHDR(p, i, &w, &h, &bd, &ct, &il, &cm, &ft); printf("g.IHDR=%d %u %u %d %d %d %d %d\n", n, w, h, bd, ct, il, cm, ft);
}

typedef void (*scen_fn)(png_structp, png_infop);

static void run(const char *name, int is_read, size_t limit, scen_fn f)
{
   png_structp p;
   png_infop info;
   volatile int jumped = 0;
   printf("== %s%s limit=%zu\n", name, is_read ? " (read)" : "", limit);
   g_limit = (size_t)-1;
   if (is_read)
      p = png_create_read_struct_2(PNG_LIBPNG_VER_STRING, NULL, err_fn, warn_fn, NULL, my_malloc, my_free);
   else
      p = png_create_write_struct_2(PNG_LIBPNG_VER_STRING, NULL, err_fn, warn_fn, NULL, my_malloc, my_free);
   info = png_create_info_struct(p);
   g_limit = limit;
   if (setjmp(png_jmpbuf(p)))
   {
      jumped = 1;
      printf("JUMP\n");
   }
   else
      f(p, info);
   (void)jumped;
   g_limit = (size_t)-1;
   dump(p, info);
   if (setjmp(png_jmpbuf(p)) == 0)
      dump_getters(p, info);
   else
      printf("JUMP in getters\n");
   if (is_read) png_destroy_read_struct(&p, &info, NULL); else png_destroy_write_struct(&p, &info);
}

#include "scenarios.inc"

int main(void)
{
#include "runlist.inc"
   return 0;
}
