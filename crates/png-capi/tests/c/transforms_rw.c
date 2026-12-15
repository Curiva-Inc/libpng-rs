/* Effect of the transform setters and of the chunk setters on real reads and writes: every transform
 * configuration is applied to a set of hand-made PNG files (transforms_rw_images.h) and the resulting pixels /
 * row layout / messages are printed; the info set through png_set_* is written to memory and printed as hex, then
 * read back.  Compared byte for byte with the original C libpng by tests/capi_set.rs. */
#include <png.h>
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "transforms_rw_images.h"

static void PNGCBAPI on_error(png_structp p, png_const_charp m)
{
   printf("  ERROR: %s\n", m);
   png_longjmp(p, 1);
}

static void PNGCBAPI on_warn(png_structp p, png_const_charp m)
{
   (void)p;
   printf("  WARN: %s\n", m);
}

typedef struct
{
   const unsigned char *data;
   size_t size, pos;
} membuf;

static void PNGCBAPI mem_read(png_structp p, png_bytep out, size_t n)
{
   membuf *m = (membuf *)png_get_io_ptr(p);
   if (m->pos + n > m->size)
      png_error(p, "mem_read: end of data");
   memcpy(out, m->data + m->pos, n);
   m->pos += n;
}

typedef struct
{
   unsigned char *data;
   size_t size, cap;
} outbuf;

static void PNGCBAPI mem_write(png_structp p, png_bytep in, size_t n)
{
   outbuf *o = (outbuf *)png_get_io_ptr(p);
   if (o->size + n > o->cap)
   {
      o->cap = (o->size + n) * 2;
      o->data = realloc(o->data, o->cap);
   }
   memcpy(o->data + o->size, in, n);
   o->size += n;
}

static void PNGCBAPI mem_flush(png_structp p)
{
   (void)p;
}

static void hex(const unsigned char *p, size_t n)
{
   size_t i;
   for (i = 0; i < n; i++)
      printf("%02x", p[i]);
}

/* ---------------------------------------------------------------------------------------------- read configs */

static const png_color pal8[8] = {{0, 0, 0}, {255, 0, 0}, {0, 255, 0}, {0, 0, 255}, {255, 255, 0}, {0, 255, 255}, {255, 0, 255}, {255, 255, 255}};
static png_color qpal[8];
static png_uint_16 qhist[8] = {1, 2, 3, 4, 5, 6, 7, 8};
static const png_color_16 bgcol = {0, 0x2222, 0x6666, 0xaaaa, 0x6666};
static const png_color_8 trueb = {3, 3, 3, 3, 3};

static void PNGCBAPI user_tr(png_structp p, png_row_infop ri, png_bytep row)
{
   png_uint_32 i;
   (void)p;
   for (i = 0; i < ri->rowbytes; i++)
      row[i] = (png_byte)(row[i] ^ 0x5a);
}

#define CFG(name, body) static void name(png_structp p, png_infop i) { (void)i; body; }
CFG(c_none, (void)p)
CFG(c_expand, png_set_expand(p))
CFG(c_pal2rgb, png_set_palette_to_rgb(p))
CFG(c_trns2alpha, png_set_tRNS_to_alpha(p))
CFG(c_expand16, png_set_expand_16(p))
CFG(c_gray8, png_set_expand_gray_1_2_4_to_8(p))
CFG(c_strip16, png_set_strip_16(p))
CFG(c_scale16, png_set_scale_16(p))
CFG(c_stripalpha, png_set_strip_alpha(p))
CFG(c_gray2rgb, png_set_gray_to_rgb(p))
CFG(c_rgb2gray, png_set_rgb_to_gray(p, PNG_ERROR_ACTION_NONE, -1, -1))
CFG(c_rgb2gray_c, png_set_rgb_to_gray_fixed(p, PNG_ERROR_ACTION_WARN, 30000, 59000))
CFG(c_rgb2gray_err, png_set_rgb_to_gray(p, PNG_ERROR_ACTION_ERROR, 0.2126, 0.7152))
CFG(c_bgr, png_set_bgr(p))
CFG(c_swap, png_set_swap(p))
CFG(c_packing, png_set_packing(p))
CFG(c_packswap, png_set_packswap(p))
CFG(c_pack_ps, (png_set_packing(p), png_set_packswap(p)))
CFG(c_invalpha, png_set_invert_alpha(p))
CFG(c_invmono, png_set_invert_mono(p))
CFG(c_swapalpha, png_set_swap_alpha(p))
CFG(c_filler_a, (png_set_expand(p), png_set_filler(p, 0xabcd, PNG_FILLER_AFTER)))
CFG(c_filler_b, (png_set_expand(p), png_set_filler(p, 0x77, PNG_FILLER_BEFORE)))
CFG(c_addalpha, (png_set_expand(p), png_set_add_alpha(p, 0x1234, PNG_FILLER_AFTER)))
CFG(c_shift, png_set_shift(p, &trueb))
CFG(c_bg_screen, png_set_background(p, &bgcol, PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0))
CFG(c_bg_expand, png_set_background(p, &bgcol, PNG_BACKGROUND_GAMMA_FILE, 1, 1.0))
CFG(c_bg_unique, png_set_background_fixed(p, &bgcol, PNG_BACKGROUND_GAMMA_UNIQUE, 1, 45455))
CFG(c_gamma, png_set_gamma(p, 2.2, 0.45455))
CFG(c_gamma16, (png_set_expand_16(p), png_set_gamma_fixed(p, 220000, 45455)))
CFG(c_alpha_std, (png_set_expand(p), png_set_alpha_mode(p, PNG_ALPHA_STANDARD, PNG_DEFAULT_sRGB)))
CFG(c_alpha_opt, (png_set_expand(p), png_set_alpha_mode_fixed(p, PNG_ALPHA_OPTIMIZED, 100000)))
CFG(c_alpha_broken, (png_set_expand(p), png_set_alpha_mode(p, PNG_ALPHA_BROKEN, 1.0)))
CFG(c_alpha_bg, (png_set_alpha_mode(p, PNG_ALPHA_STANDARD, 2.2), png_set_background(p, &bgcol, PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0)))
CFG(c_quant_full, (memcpy(qpal, pal8, sizeof qpal), png_set_quantize(p, qpal, 8, 4, qhist, 1)))
CFG(c_quant_pal, (memcpy(qpal, pal8, sizeof qpal), png_set_quantize(p, qpal, 8, 3, qhist, 0)))
CFG(c_user, (png_set_read_user_transform_fn(p, user_tr)))
CFG(c_combo1, (png_set_expand(p), png_set_strip_16(p), png_set_gray_to_rgb(p), png_set_bgr(p), png_set_filler(p, 0xff, PNG_FILLER_AFTER)))
CFG(c_combo2, (png_set_scale_16(p), png_set_packing(p), png_set_invert_alpha(p), png_set_swap_alpha(p)))
CFG(c_combo3, (png_set_expand(p), png_set_rgb_to_gray(p, PNG_ERROR_ACTION_NONE, -1, -1), png_set_swap(p), png_set_gamma(p, 1.0, 0.5)))
CFG(c_gamma_bad, png_set_gamma(p, 1e12, 0.5))
CFG(c_alpha_mode_bad, png_set_alpha_mode(p, 42, 1.0))

static const struct { const char *name; void (*fn)(png_structp, png_infop); } cfgs[] = {
   {"none", c_none}, {"expand", c_expand}, {"palette_to_rgb", c_pal2rgb}, {"tRNS_to_alpha", c_trns2alpha}, {"expand_16", c_expand16},
   {"expand_gray_1_2_4_to_8", c_gray8}, {"strip_16", c_strip16}, {"scale_16", c_scale16}, {"strip_alpha", c_stripalpha},
   {"gray_to_rgb", c_gray2rgb}, {"rgb_to_gray", c_rgb2gray}, {"rgb_to_gray coeff", c_rgb2gray_c}, {"rgb_to_gray err", c_rgb2gray_err},
   {"bgr", c_bgr}, {"swap", c_swap}, {"packing", c_packing}, {"packswap", c_packswap}, {"packing+packswap", c_pack_ps},
   {"invert_alpha", c_invalpha}, {"invert_mono", c_invmono}, {"swap_alpha", c_swapalpha}, {"filler after", c_filler_a},
   {"filler before", c_filler_b}, {"add_alpha", c_addalpha}, {"shift", c_shift}, {"background screen", c_bg_screen},
   {"background expand", c_bg_expand}, {"background unique", c_bg_unique}, {"gamma", c_gamma}, {"gamma 16", c_gamma16},
   {"alpha_mode standard", c_alpha_std}, {"alpha_mode optimized", c_alpha_opt}, {"alpha_mode broken", c_alpha_broken},
   {"alpha_mode+background", c_alpha_bg}, {"quantize full", c_quant_full}, {"quantize palette", c_quant_pal}, {"user transform", c_user},
   {"combo1", c_combo1}, {"combo2", c_combo2}, {"combo3", c_combo3}, {"gamma bad", c_gamma_bad}, {"alpha_mode bad", c_alpha_mode_bad},
};

static png_structp rpng;
static png_infop rinfo;

static void read_one(const char *iname, const unsigned char *data, unsigned size, const char *cname, void (*fn)(png_structp, png_infop))
{
   membuf m;
   png_bytep *rows = NULL;
   png_uint_32 w, h, y;
   int bd, ct, il, passes;
   volatile int stage = 0;
   size_t rb = 0;
   m.data = data;
   m.size = size;
   m.pos = 0;
   printf("-- %s / %s\n", iname, cname);
   rpng = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, on_error, on_warn);
   rinfo = png_create_info_struct(rpng);
   if (setjmp(png_jmpbuf(rpng)))
   {
      printf("  [jumped at stage %d]\n", stage);
      if (rows)
      {
         for (y = 0; y < 8; y++)
            free(rows[y]);
         free(rows);
      }
      png_destroy_read_struct(&rpng, &rinfo, NULL);
      return;
   }
   png_set_read_fn(rpng, &m, mem_read);
   png_read_info(rpng, rinfo);
   stage = 1;
   png_get_IHDR(rpng, rinfo, &w, &h, &bd, &ct, &il, NULL, NULL);
   fn(rpng, rinfo);
   stage = 2;
   passes = png_set_interlace_handling(rpng);
   png_read_update_info(rpng, rinfo);
   stage = 3;
   rb = png_get_rowbytes(rpng, rinfo);
   printf("  in %ux%u bd=%d ct=%d il=%d -> bd=%d ct=%d ch=%d rowbytes=%lu passes=%d\n", (unsigned)w, (unsigned)h, bd, ct, il,
          png_get_bit_depth(rpng, rinfo), png_get_color_type(rpng, rinfo), png_get_channels(rpng, rinfo), (unsigned long)rb, passes);
   rows = calloc(8, sizeof(png_bytep));
   for (y = 0; y < h && y < 8; y++)
   {
      rows[y] = calloc(1, rb + 16);
      memset(rows[y], 0xee, rb);
   }
   png_read_image(rpng, rows);
   stage = 4;
   png_read_end(rpng, rinfo);
   for (y = 0; y < h && y < 8; y++)
   {
      printf("  row %u: ", (unsigned)y);
      hex(rows[y], rb);
      printf("\n");
   }
   for (y = 0; y < 8; y++)
      free(rows[y]);
   free(rows);
   rows = NULL;
   printf("  rgb_to_gray_status=%d\n", png_get_rgb_to_gray_status(rpng));
   png_destroy_read_struct(&rpng, &rinfo, NULL);
}

/* a transform requested after png_read_update_info */
static void late_one(void)
{
   membuf m;
   m.data = images[0].data;
   m.size = images[0].size;
   m.pos = 0;
   printf("-- late setters\n");
   rpng = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, on_error, on_warn);
   rinfo = png_create_info_struct(rpng);
   if (setjmp(png_jmpbuf(rpng)))
   {
      printf("  [jumped]\n");
      png_destroy_read_struct(&rpng, &rinfo, NULL);
      return;
   }
   png_set_read_fn(rpng, &m, mem_read);
   png_set_expand(rpng); /* before png_read_info: allowed */
   png_set_rgb_to_gray(rpng, PNG_ERROR_ACTION_NONE, -1, -1); /* needs IHDR */
   png_read_info(rpng, rinfo);
   png_set_rgb_to_gray(rpng, PNG_ERROR_ACTION_NONE, -1, -1);
   png_read_update_info(rpng, rinfo);
   png_set_benign_errors(rpng, 1);
   png_set_strip_16(rpng);
   png_set_gamma(rpng, 2.2, 0.45);
   png_set_user_transform_info(rpng, NULL, 8, 3);
   png_set_background(rpng, &bgcol, PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0);
   png_set_quantize(rpng, qpal, 8, 4, NULL, 1);
   png_set_filler(rpng, 0, PNG_FILLER_AFTER);
   png_set_shift(rpng, &trueb);
   png_set_bgr(rpng);
   printf("  interlace_handling=%d\n", png_set_interlace_handling(rpng));
   png_set_benign_errors(rpng, 0);
   png_set_swap(rpng);
   printf("  not reached\n");
   png_destroy_read_struct(&rpng, &rinfo, NULL);
}

/* ------------------------------------------------------------------------------------------------------ write */

static void show_back(const unsigned char *data, size_t size)
{
   membuf m;
   png_structp p;
   png_infop i;
   png_textp t;
   int n, k;
   png_color_16p bg;
   png_charp name;
   png_bytep prof;
   png_uint_32 plen, x, y;
   int unit, c;
   png_timep tm;
   png_sPLT_tp sp;
   png_unknown_chunkp uk;
   double d1, d2;
   m.data = data;
   m.size = size;
   m.pos = 0;
   p = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, on_error, on_warn);
   i = png_create_info_struct(p);
   if (setjmp(png_jmpbuf(p)))
   {
      printf("  [read back jumped]\n");
      png_destroy_read_struct(&p, &i, NULL);
      return;
   }
   png_set_read_fn(p, &m, mem_read);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, NULL, 0);
   png_read_info(p, i);
   printf("  back: valid=%08x %ux%u bd=%d ct=%d\n", (unsigned)png_get_valid(p, i, ~0u), (unsigned)png_get_image_width(p, i),
          (unsigned)png_get_image_height(p, i), png_get_bit_depth(p, i), png_get_color_type(p, i));
   n = png_get_text(p, i, &t, &k);
   for (c = 0; c < n; c++)
      printf("  back text[%d] comp=%d key=%s len=%lu text=%s lang=%s lkey=%s\n", c, t[c].compression, t[c].key, (unsigned long)t[c].text_length,
             t[c].text ? t[c].text : "-", t[c].lang ? t[c].lang : "-", t[c].lang_key ? t[c].lang_key : "-");
   if (png_get_bKGD(p, i, &bg))
      printf("  back bKGD %u %u %u %u\n", bg->red, bg->green, bg->blue, bg->gray);
   if (png_get_gAMA(p, i, &d1))
      printf("  back gAMA %.5f\n", d1);
   if (png_get_pHYs(p, i, &x, &y, &unit))
      printf("  back pHYs %u %u %d\n", (unsigned)x, (unsigned)y, unit);
   if (png_get_tIME(p, i, &tm))
      printf("  back tIME %u-%u-%u\n", tm->year, tm->month, tm->day);
   if (png_get_iCCP(p, i, &name, &c, &prof, &plen))
      printf("  back iCCP %s %d %u\n", name, c, (unsigned)plen);
   n = png_get_sPLT(p, i, &sp);
   for (c = 0; c < n; c++)
      printf("  back sPLT %s %d %d\n", sp[c].name, sp[c].depth, (int)sp[c].nentries);
   n = png_get_unknown_chunks(p, i, &uk);
   for (c = 0; c < n; c++)
      printf("  back unknown %s size=%lu loc=%u\n", uk[c].name, (unsigned long)uk[c].size, uk[c].location);
   if (png_get_sCAL(p, i, &unit, &d1, &d2))
      printf("  back sCAL %d %.4f %.4f\n", unit, d1, d2);
   png_destroy_read_struct(&p, &i, NULL);
}

static void write_one(const char *name, int variant)
{
   png_structp p;
   png_infop i;
   outbuf o = {NULL, 0, 0};
   png_byte pix[4][20];
   png_bytep rows[4];
   int y, x;
   png_color pal[4] = {{1, 2, 3}, {40, 50, 60}, {70, 80, 90}, {250, 251, 252}};
   png_byte alpha[2] = {10, 20};
   png_color_16 bg = {0, 1, 2, 3, 1};
   png_color_8 sb = {5, 5, 5, 5, 5};
   png_time tm = {2026, 12, 15, 1, 2, 3};
   png_text tx[3];
   png_uint_16 hist[4] = {9, 8, 7, 6};
   png_sPLT_entry se[2] = {{1, 2, 3, 4, 5}, {6, 7, 8, 9, 10}};
   png_sPLT_t spl;
   png_unknown_chunk uk;
   png_byte ukd[3] = {7, 8, 9};
   unsigned char icc[132];
   int ct = PNG_COLOR_TYPE_RGB_ALPHA, bd = 8, il = PNG_INTERLACE_NONE;
   printf("-- write %s\n", name);
   for (y = 0; y < 4; y++)
   {
      for (x = 0; x < 20; x++)
         pix[y][x] = (png_byte)(x * 13 + y * 29 + (x * y));
      rows[y] = pix[y];
   }
   p = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, on_error, on_warn);
   i = png_create_info_struct(p);
   if (setjmp(png_jmpbuf(p)))
   {
      printf("  [write jumped]\n");
      png_destroy_write_struct(&p, &i);
      free(o.data);
      return;
   }
   png_set_write_fn(p, &o, mem_write, mem_flush);
   png_set_compression_level(p, 6);
   png_set_filter(p, 0, PNG_FILTER_NONE);
   switch (variant)
   {
      case 1: ct = PNG_COLOR_TYPE_RGB; break;
      case 2: ct = PNG_COLOR_TYPE_PALETTE; bd = 2; break;
      case 3: ct = PNG_COLOR_TYPE_GRAY; bd = 4; break;
      case 4: ct = PNG_COLOR_TYPE_GRAY_ALPHA; bd = 16; il = PNG_INTERLACE_ADAM7; break;
      case 5: ct = PNG_COLOR_TYPE_RGB_ALPHA; break;
      case 6: ct = PNG_COLOR_TYPE_GRAY; bd = 8; break;
      default: break;
   }
   png_set_IHDR(p, i, 5, 4, bd, ct, il, 0, 0);
   if (ct == PNG_COLOR_TYPE_PALETTE)
   {
      png_set_PLTE(p, i, pal, 4);
      png_set_tRNS(p, i, alpha, 2, NULL);
      png_set_hIST(p, i, hist);
   }
   png_set_bKGD(p, i, &bg);
   png_set_sBIT(p, i, &sb);
   png_set_gAMA(p, i, 0.45455);
   png_set_cHRM(p, i, 0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06);
   png_set_pHYs(p, i, 2835, 2835, PNG_RESOLUTION_METER);
   png_set_oFFs(p, i, 3, -4, PNG_OFFSET_PIXEL);
   png_set_tIME(p, i, &tm);
   png_set_sCAL(p, i, PNG_SCALE_METER, 0.5, 2.25);
   {
      const char *pp[2] = {"1.0", "2.5"};
      png_set_pCAL(p, i, "cal", 0, 100, PNG_EQUATION_LINEAR, 2, "mm", (png_charpp)pp);
   }
   memset(tx, 0, sizeof tx);
   tx[0].compression = PNG_TEXT_COMPRESSION_NONE;
   tx[0].key = "Title";
   tx[0].text = "plain text";
   tx[1].compression = PNG_TEXT_COMPRESSION_zTXt;
   tx[1].key = "Comment";
   tx[1].text = "compressed compressed compressed compressed";
   tx[2].compression = PNG_ITXT_COMPRESSION_zTXt;
   tx[2].key = "Author";
   tx[2].text = "utf8 \xc3\xa9 text";
   tx[2].lang = "fr";
   tx[2].lang_key = "Auteur";
   png_set_text(p, i, tx, 3);
   memset(icc, 0, sizeof icc);
   icc[3] = 132;
   memcpy(icc + 12, "mntr", 4);
   memcpy(icc + 16, "RGB ", 4);
   memcpy(icc + 20, "XYZ ", 4);
   icc[8] = 2;
   memcpy(icc + 36, "acsp", 4);
   png_set_iCCP(p, i, "icc name", PNG_COMPRESSION_TYPE_BASE, icc, sizeof icc);
   spl.name = "splt";
   spl.depth = 8;
   spl.entries = se;
   spl.nentries = 2;
   png_set_sPLT(p, i, &spl, 1);
   memcpy(uk.name, "prVt", 5);
   uk.data = ukd;
   uk.size = 3;
   uk.location = PNG_HAVE_IHDR;
   png_set_unknown_chunks(p, i, &uk, 1);
   png_set_unknown_chunk_location(p, i, 0, PNG_AFTER_IDAT);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, NULL, 0);
   if (variant == 1)
   {
      /* RGB with a filler byte stripped, bgr */
      png_set_filler(p, 0, PNG_FILLER_AFTER);
      png_set_bgr(p);
   }
   else if (variant == 2)
   {
      png_set_packing(p);
      png_set_packswap(p);
      for (y = 0; y < 4; y++)
         for (x = 0; x < 20; x++)
            pix[y][x] &= 3;
   }
   else if (variant == 3)
   {
      png_set_shift(p, &sb);
      png_set_invert_mono(p);
      for (y = 0; y < 4; y++)
         for (x = 0; x < 20; x++)
            pix[y][x] &= 0xf;
   }
   else if (variant == 4)
   {
      png_set_swap(p);
      png_set_invert_alpha(p);
      png_set_interlace_handling(p);
   }
   else if (variant == 5)
   {
      png_set_swap_alpha(p);
      png_set_invert_alpha(p);
      png_set_user_transform_info(p, NULL, 8, 4);
      png_set_write_user_transform_fn(p, user_tr);
   }
   else if (variant == 6)
   {
      png_set_filler(p, 0xff, PNG_FILLER_BEFORE);
   }
   png_write_info(p, i);
   if (variant == 4)
   {
      int passes = png_set_interlace_handling(p), pass;
      for (pass = 0; pass < passes; pass++)
         png_write_rows(p, rows, 4);
   }
   else
      png_write_image(p, rows);
   png_write_end(p, i);
   printf("  size=%lu\n  ", (unsigned long)o.size);
   hex(o.data, o.size);
   printf("\n");
   show_back(o.data, o.size);
   png_destroy_write_struct(&p, &i);
   free(o.data);
}

int main(void)
{
   unsigned a, c;
   for (a = 0; a < sizeof images / sizeof images[0]; a++)
      for (c = 0; c < sizeof cfgs / sizeof cfgs[0]; c++)
         read_one(images[a].name, images[a].data, images[a].size, cfgs[c].name, cfgs[c].fn);
   late_one();
   for (a = 0; a <= 6; a++)
   {
      char nm[32];
      sprintf(nm, "variant %u", a);
      write_one(nm, (int)a);
   }
   printf("DONE\n");
   return 0;
}
