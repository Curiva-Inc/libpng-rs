/* Differential-test harness for pngrtran.c / pngtrans.c (libpng 1.6.59, the pinned oracle).
 *
 * pngrtran.c and pngtrans.c are #included so the static png_do_* functions can be called directly; the rest of libpng
 * and zlib are linked normally.  Text protocol on stdin/stdout (see tests/rtran_diff.rs): one request per line group,
 * answered by a group of "key=value" lines ending in "END".  Built by the test, never by cargo.
 */
#include <ctype.h>
#include <math.h>
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "pngrtran.c" /* includes pngpriv.h first */
#include "pngtrans.c"

#define CAP_EXTRA 64

/* ------------------------------------------------------------------------------------------------------------- */
/* token reader                                                                                                    */
/* ------------------------------------------------------------------------------------------------------------- */
static char *tokbuf;
static size_t tokcap;

static int rd(void)
{
   int c;
   size_t n = 0;
   while ((c = getchar()) != EOF && isspace(c))
      ;
   if (c == EOF)
      return 0;
   do
   {
      if (n + 2 >= tokcap)
      {
         tokcap = tokcap ? tokcap * 2 : (1 << 16);
         tokbuf = (char *)realloc(tokbuf, tokcap);
      }
      tokbuf[n++] = (char)c;
   } while ((c = getchar()) != EOF && !isspace(c));
   tokbuf[n] = 0;
   return 1;
}
static unsigned long long U(void) { rd(); return strtoull(tokbuf, NULL, 10); }
static long long S(void) { rd(); return strtoll(tokbuf, NULL, 10); }
static double D(void) { rd(); return strtod(tokbuf, NULL); }
static int hv(int c) { return c <= '9' ? c - '0' : (c | 0x20) - 'a' + 10; }
/* decode the next token as hex into out (max bytes); returns length or -1 for "-" */
static long H(unsigned char *out, size_t max)
{
   size_t i, n;
   rd();
   if (tokbuf[0] == '-' && tokbuf[1] == 0)
      return -1;
   n = strlen(tokbuf) / 2;
   if (n > max)
   {
      fprintf(stderr, "harness: hex token too long (%zu > %zu)\n", n, max);
      exit(2);
   }
   for (i = 0; i < n; i++)
      out[i] = (unsigned char)(hv(tokbuf[2 * i]) * 16 + hv(tokbuf[2 * i + 1]));
   return (long)n;
}

/* ------------------------------------------------------------------------------------------------------------- */
/* output                                                                                                          */
/* ------------------------------------------------------------------------------------------------------------- */
static void ph(const char *name, const unsigned char *b, long n)
{
   long i;
   printf("%s=", name);
   if (n < 0 || b == NULL)
      printf("-");
   else
      for (i = 0; i < n; i++)
         printf("%02x", b[i]);
   printf("\n");
}

static char logbuf[1 << 16];
static size_t loglen;
static void logf_(const char *fmt, ...)
{
   va_list ap;
   va_start(ap, fmt);
   loglen += (size_t)vsnprintf(logbuf + loglen, sizeof logbuf - loglen, fmt, ap);
   va_end(ap);
}
static void err_fn(png_structp p, png_const_charp m)
{
   logf_("E:%s|", m);
   png_longjmp(p, 1);
}
static void warn_fn(png_structp p, png_const_charp m)
{
   (void)p;
   logf_("W:%s|", m);
}

/* ------------------------------------------------------------------------------------------------------------- */
/* state                                                                                                           */
/* ------------------------------------------------------------------------------------------------------------- */
static png_structp mk(void)
{
   png_structp p = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, err_fn, warn_fn);
   if (p == NULL)
   {
      fprintf(stderr, "harness: png_create_read_struct failed\n");
      exit(2);
   }
   return p;
}

static void rd_color16(png_color_16 *c)
{
   c->index = (png_byte)U();
   c->red = (png_uint_16)U();
   c->green = (png_uint_16)U();
   c->blue = (png_uint_16)U();
   c->gray = (png_uint_16)U();
}
static void rd_color8(png_color_8 *c)
{
   c->red = (png_byte)U();
   c->green = (png_byte)U();
   c->blue = (png_byte)U();
   c->gray = (png_byte)U();
   c->alpha = (png_byte)U();
}

static unsigned char scratch[1 << 17];

static png_bytep rd_table8(png_structp p, size_t n)
{
   long len = H(scratch, sizeof scratch);
   png_bytep t;
   if (len < 0)
      return NULL;
   t = (png_bytep)png_calloc(p, n);
   memcpy(t, scratch, (size_t)len < n ? (size_t)len : n);
   return t;
}
static png_uint_16pp rd_table16(png_structp p, int shift)
{
   long len = H(scratch, sizeof scratch);
   int rows = 1 << (8 - shift), r, i;
   png_uint_16pp t;
   if (len < 0)
      return NULL;
   t = (png_uint_16pp)png_calloc(p, (png_alloc_size_t)rows * sizeof(png_uint_16p));
   for (r = 0; r < rows; r++)
   {
      t[r] = (png_uint_16p)png_calloc(p, 256 * sizeof(png_uint_16));
      for (i = 0; i < 256; i++)
         t[r][i] = (png_uint_16)(scratch[(r * 256 + i) * 2] | (scratch[(r * 256 + i) * 2 + 1] << 8));
   }
   return t;
}

/* Reads the state tokens written by rtran_diff.rs::write_state(). */
static void apply_state(png_structp p)
{
   long len;
   int gshift;
   p->width = (png_uint_32)U();
   p->iwidth = p->width;
   p->bit_depth = (png_byte)U();
   p->color_type = (png_byte)U();
   p->interlaced = (png_byte)U();
   p->transformations = (png_uint_32)U();
   p->flags = (png_uint_32)U();
   p->mode = (png_uint_32)U();
   p->num_palette = (png_uint_16)U();
   p->num_trans = (png_uint_16)U();
   len = H(scratch, sizeof scratch);
   if (len >= 0)
   {
      p->palette = (png_colorp)png_calloc(p, 256 * 3);
      memcpy(p->palette, scratch, (size_t)len);
   }
   len = H(scratch, sizeof scratch);
   if (len >= 0)
   {
      p->trans_alpha = (png_bytep)png_calloc(p, 256);
      memcpy(p->trans_alpha, scratch, (size_t)len);
   }
   rd_color16(&p->trans_color);
   rd_color16(&p->background);
   rd_color16(&p->background_1);
   p->background_gamma = (png_fixed_point)S();
   p->background_gamma_type = (png_byte)U();
   p->screen_gamma = (png_fixed_point)S();
   p->file_gamma = (png_fixed_point)S();
   p->chunk_gamma = (png_fixed_point)S();
   p->default_gamma = (png_fixed_point)S();
   p->rgb_to_gray_red_coeff = (png_uint_16)U();
   p->rgb_to_gray_green_coeff = (png_uint_16)U();
   p->rgb_to_gray_coefficients_set = (png_byte)U();
   rd_color8(&p->sig_bit);
   rd_color8(&p->shift);
   p->filler = (png_uint_16)U();
   p->num_palette_max = (int)S();
   p->user_transform_depth = (png_byte)U();
   p->user_transform_channels = (png_byte)U();
   p->gamma_shift = gshift = (int)S();
   p->gamma_table = rd_table8(p, 256);
   p->gamma_to_1 = rd_table8(p, 256);
   p->gamma_from_1 = rd_table8(p, 256);
   p->gamma_16_table = rd_table16(p, gshift);
   p->gamma_16_to_1 = rd_table16(p, gshift);
   p->gamma_16_from_1 = rd_table16(p, gshift);
   p->palette_lookup = rd_table8(p, 32768);
   p->quantize_index = rd_table8(p, 256);
}

static void dump_table8(const char *name, png_const_bytep t, size_t n)
{
   ph(name, t, t ? (long)n : -1);
}
static void dump_table16(const char *name, png_const_uint_16pp t, int shift)
{
   int rows = 1 << (8 - shift), r, i;
   if (t == NULL)
   {
      printf("%s=-\n", name);
      return;
   }
   printf("%s=", name);
   for (r = 0; r < rows; r++)
      for (i = 0; i < 256; i++)
         printf("%04x", t[r][i]);
   printf("\n");
}
static void dump_c16(const char *name, const png_color_16 *c)
{
   printf("%s=%u,%u,%u,%u,%u\n", name, c->index, c->red, c->green, c->blue, c->gray);
}

static void dump_png(png_structp p)
{
   printf("tr=%u fl=%u mode=%u\n", (unsigned)p->transformations, (unsigned)p->flags, (unsigned)p->mode);
   printf("num_trans=%u num_palette=%u num_palette_max=%d\n", p->num_trans, p->num_palette, p->num_palette_max);
   ph("palette", (png_const_bytep)p->palette, p->palette ? 768 : -1);
   ph("trans_alpha", p->trans_alpha, p->trans_alpha ? 256 : -1);
   dump_c16("background", &p->background);
   dump_c16("background_1", &p->background_1);
   dump_c16("trans_color", &p->trans_color);
   printf("bg_gamma=%d bg_gamma_type=%u\n", (int)p->background_gamma, p->background_gamma_type);
   printf("gammas=%d,%d,%d,%d\n", (int)p->file_gamma, (int)p->screen_gamma, (int)p->chunk_gamma,
          (int)p->default_gamma);
   printf("rgb2gray=%u,%u,%u,%u\n", p->rgb_to_gray_red_coeff, p->rgb_to_gray_green_coeff,
          p->rgb_to_gray_coefficients_set, p->rgb_to_gray_status);
   dump_table8("quantize_index", p->quantize_index, 256);
   dump_table8("palette_lookup", p->palette_lookup, 32768);
   printf("gamma_shift=%d\n", p->gamma_shift);
   dump_table8("gamma_table", p->gamma_table, 256);
   dump_table8("gamma_to_1", p->gamma_to_1, 256);
   dump_table8("gamma_from_1", p->gamma_from_1, 256);
   dump_table16("gamma_16_table", p->gamma_16_table, p->gamma_shift);
   dump_table16("gamma_16_to_1", p->gamma_16_to_1, p->gamma_shift);
   dump_table16("gamma_16_from_1", p->gamma_16_from_1, p->gamma_shift);
   printf("filler=%u user=%u,%u info_rowbytes=%zu\n", p->filler, p->user_transform_depth, p->user_transform_channels,
          (size_t)p->info_rowbytes);
}

/* A user transform that XORs every byte of the row with the transform's user_transform_ptr-free constant. */
static void user_fn(png_structp p, png_row_infop ri, png_bytep row)
{
   size_t i;
   (void)p;
   for (i = 0; i < ri->rowbytes; i++)
      row[i] ^= 0x5a;
   logf_("U:%u,%zu|", ri->width, ri->rowbytes);
}

/* ------------------------------------------------------------------------------------------------------------- */
/* request handlers                                                                                                */
/* ------------------------------------------------------------------------------------------------------------- */
static unsigned char rowbuf[1 << 17];

static void rd_rowinfo(png_row_info *ri, unsigned char **rowp, size_t *rowlen)
{
   long len;
   ri->width = (png_uint_32)U();
   ri->rowbytes = (size_t)U();
   ri->color_type = (png_byte)U();
   ri->bit_depth = (png_byte)U();
   ri->channels = (png_byte)U();
   ri->pixel_depth = (png_byte)U();
   len = H(rowbuf, sizeof rowbuf);
   *rowp = rowbuf;
   *rowlen = (size_t)len;
}
static void out_row(const png_row_info *ri, const unsigned char *row, size_t rowlen)
{
   printf("ri=%u,%zu,%u,%u,%u,%u\n", ri->width, ri->rowbytes, ri->color_type, ri->bit_depth, ri->channels,
          ri->pixel_depth);
   ph("row", row, (long)rowlen);
}
static void out_log(void)
{
   logbuf[loglen] = 0;
   printf("log=%s\n", logbuf);
   loglen = 0;
}

static void op_rowfn(const char *op)
{
   png_row_info ri;
   unsigned char *row;
   size_t rowlen;
   png_structp p = NULL;
   int ret = 0;
   int pstate = 0;

   /* ops with a png_struct state first read the state */
   if (!strcmp(op, "rgb_to_gray") || !strcmp(op, "compose") || !strcmp(op, "gamma") || !strcmp(op, "encode_alpha") ||
       !strcmp(op, "expand_palette") || !strcmp(op, "check_palette_indexes"))
   {
      p = mk();
      apply_state(p);
      pstate = 1;
   }
   rd_rowinfo(&ri, &row, &rowlen);

   if (!strcmp(op, "unpack"))
      png_do_unpack(&ri, row);
   else if (!strcmp(op, "unshift"))
   {
      png_color_8 sb;
      rd_color8(&sb);
      png_do_unshift(&ri, row, &sb);
   }
   else if (!strcmp(op, "scale_16_to_8"))
      png_do_scale_16_to_8(&ri, row);
   else if (!strcmp(op, "chop"))
      png_do_chop(&ri, row);
   else if (!strcmp(op, "swap_alpha"))
      png_do_read_swap_alpha(&ri, row);
   else if (!strcmp(op, "invert_alpha"))
      png_do_read_invert_alpha(&ri, row);
   else if (!strcmp(op, "filler"))
   {
      png_uint_32 filler = (png_uint_32)U();
      png_uint_32 flags = (png_uint_32)U();
      png_do_read_filler(&ri, row, filler, flags);
   }
   else if (!strcmp(op, "gray_to_rgb"))
      png_do_gray_to_rgb(&ri, row);
   else if (!strcmp(op, "rgb_to_gray"))
      ret = png_do_rgb_to_gray(p, &ri, row);
   else if (!strcmp(op, "compose"))
      png_do_compose(&ri, row, p);
   else if (!strcmp(op, "gamma"))
      png_do_gamma(&ri, row, p);
   else if (!strcmp(op, "encode_alpha"))
      png_do_encode_alpha(&ri, row, p);
   else if (!strcmp(op, "expand_palette"))
      png_do_expand_palette(p, &ri, row, p->palette, p->trans_alpha, p->num_trans);
   else if (!strcmp(op, "expand"))
   {
      png_color_16 tc;
      int have = (int)U();
      rd_color16(&tc);
      png_do_expand(&ri, row, have ? &tc : NULL);
   }
   else if (!strcmp(op, "expand_16"))
      png_do_expand_16(&ri, row);
   else if (!strcmp(op, "quantize"))
   {
      static unsigned char pl[32768], ql[256];
      long a = H(pl, sizeof pl), b = H(ql, sizeof ql);
      png_do_quantize(&ri, row, a < 0 ? NULL : pl, b < 0 ? NULL : ql);
   }
   else if (!strcmp(op, "invert"))
      png_do_invert(&ri, row);
   else if (!strcmp(op, "swap"))
      png_do_swap(&ri, row);
   else if (!strcmp(op, "packswap"))
      png_do_packswap(&ri, row);
   else if (!strcmp(op, "strip_channel"))
   {
      int at_start = (int)S();
      png_do_strip_channel(&ri, row, at_start);
   }
   else if (!strcmp(op, "bgr"))
      png_do_bgr(&ri, row);
   else if (!strcmp(op, "check_palette_indexes"))
   {
      /* png_ptr->row_buf points at the filter byte; the row token is the whole row_buf */
      p->big_row_buf = (png_bytep)png_malloc(p, rowlen + 64);
      memcpy(p->big_row_buf, row, rowlen);
      p->row_buf = p->big_row_buf;
      png_do_check_palette_indexes(p, &ri);
      printf("num_palette_max=%d\n", p->num_palette_max);
   }
   else
   {
      fprintf(stderr, "harness: unknown rowfn op %s\n", op);
      exit(2);
   }

   out_row(&ri, row, rowlen);
   printf("ret=%d\n", ret);
   out_log();
   if (pstate)
   {
      /* png_read_destroy frees what apply_state allocated */
      png_destroy_read_struct(&p, NULL, NULL);
   }
}

/* Builds the gamma tables like png_init_read_transformations would and dumps them. */
static void op_build_gamma(void)
{
   png_structp p = mk();
   int bit_depth = (int)U();
   int rc;
   apply_state(p);
   p->bit_depth = (png_byte)bit_depth;
   if (setjmp(png_jmpbuf(p)) == 0)
      png_build_gamma_table(p, bit_depth);
   dump_png(p);
   out_log();
   (void)rc;
   png_destroy_read_struct(&p, NULL, NULL);
}

/* setter script */
static void apply_script(png_structp p)
{
   volatile long n = (long)U(), i;
   for (i = 0; i < n; i++)
   {
      rd();
      if (setjmp(png_jmpbuf(p)) != 0)
      {
         /* the error function already logged the message; skip the rest of this entry's tokens (the tokens were
          * read before the call, see below) */
         continue;
      }
      if (!strcmp(tokbuf, "expand")) png_set_expand(p);
      else if (!strcmp(tokbuf, "expand_gray_1_2_4_to_8")) png_set_expand_gray_1_2_4_to_8(p);
      else if (!strcmp(tokbuf, "palette_to_rgb")) png_set_palette_to_rgb(p);
      else if (!strcmp(tokbuf, "tRNS_to_alpha")) png_set_tRNS_to_alpha(p);
      else if (!strcmp(tokbuf, "expand_16")) png_set_expand_16(p);
      else if (!strcmp(tokbuf, "scale_16")) png_set_scale_16(p);
      else if (!strcmp(tokbuf, "strip_16")) png_set_strip_16(p);
      else if (!strcmp(tokbuf, "strip_alpha")) png_set_strip_alpha(p);
      else if (!strcmp(tokbuf, "gray_to_rgb")) png_set_gray_to_rgb(p);
      else if (!strcmp(tokbuf, "packing")) png_set_packing(p);
      else if (!strcmp(tokbuf, "packswap")) png_set_packswap(p);
      else if (!strcmp(tokbuf, "swap")) png_set_swap(p);
      else if (!strcmp(tokbuf, "swap_alpha")) png_set_swap_alpha(p);
      else if (!strcmp(tokbuf, "invert_alpha")) png_set_invert_alpha(p);
      else if (!strcmp(tokbuf, "invert_mono")) png_set_invert_mono(p);
      else if (!strcmp(tokbuf, "bgr")) png_set_bgr(p);
      else if (!strcmp(tokbuf, "interlace_handling")) logf_("ih=%d|", png_set_interlace_handling(p));
      else if (!strcmp(tokbuf, "crc_action"))
      {
         int a = (int)S(), b = (int)S();
         png_set_crc_action(p, a, b);
      }
      else if (!strcmp(tokbuf, "background_fixed"))
      {
         png_color_16 c;
         int have, code, need, g;
         have = (int)U();
         rd_color16(&c);
         code = (int)S();
         need = (int)S();
         g = (int)S();
         png_set_background_fixed(p, have ? &c : NULL, code, need, g);
      }
      else if (!strcmp(tokbuf, "background"))
      {
         png_color_16 c;
         int have, code, need;
         double g;
         have = (int)U();
         rd_color16(&c);
         code = (int)S();
         need = (int)S();
         g = D();
         png_set_background(p, have ? &c : NULL, code, need, g);
      }
      else if (!strcmp(tokbuf, "alpha_mode_fixed"))
      {
         int m = (int)S(), g = (int)S();
         png_set_alpha_mode_fixed(p, m, g);
      }
      else if (!strcmp(tokbuf, "alpha_mode"))
      {
         int m = (int)S();
         double g = D();
         png_set_alpha_mode(p, m, g);
      }
      else if (!strcmp(tokbuf, "gamma_fixed"))
      {
         int s = (int)S(), f = (int)S();
         png_set_gamma_fixed(p, s, f);
      }
      else if (!strcmp(tokbuf, "gamma"))
      {
         double s = D(), f = D();
         png_set_gamma(p, s, f);
      }
      else if (!strcmp(tokbuf, "rgb_to_gray_fixed"))
      {
         int a = (int)S(), r = (int)S(), g = (int)S();
         png_set_rgb_to_gray_fixed(p, a, r, g);
      }
      else if (!strcmp(tokbuf, "rgb_to_gray"))
      {
         int a = (int)S();
         double r = D(), g = D();
         png_set_rgb_to_gray(p, a, r, g);
      }
      else if (!strcmp(tokbuf, "shift"))
      {
         png_color_8 sb;
         int have = (int)U();
         rd_color8(&sb);
         png_set_shift(p, have ? &sb : NULL);
      }
      else if (!strcmp(tokbuf, "filler"))
      {
         png_uint_32 f = (png_uint_32)U();
         int loc = (int)S();
         png_set_filler(p, f, loc);
      }
      else if (!strcmp(tokbuf, "add_alpha"))
      {
         png_uint_32 f = (png_uint_32)U();
         int loc = (int)S();
         png_set_add_alpha(p, f, loc);
      }
      else if (!strcmp(tokbuf, "user_transform_info"))
      {
         int d = (int)S(), c = (int)S();
         png_set_user_transform_info(p, NULL, d, c);
      }
      else if (!strcmp(tokbuf, "read_user_transform"))
      {
         png_set_read_user_transform_fn(p, user_fn);
      }
      else if (!strcmp(tokbuf, "quantize"))
      {
         static png_color pal[256];
         static png_uint_16 hist[256];
         unsigned char buf[768];
         long l;
         int np, maxc, full, have_hist, k;
         np = (int)S();
         maxc = (int)S();
         full = (int)S();
         have_hist = (int)U();
         l = H(buf, sizeof buf);
         for (k = 0; k < 256; k++)
         {
            pal[k].red = pal[k].green = pal[k].blue = 0;
            hist[k] = 0;
         }
         if (l > 0)
            memcpy(pal, buf, (size_t)l);
         l = H(buf, sizeof buf);
         for (k = 0; k < l / 2; k++)
            hist[k] = (png_uint_16)(buf[2 * k] | (buf[2 * k + 1] << 8));
         png_set_quantize(p, pal, np, maxc, have_hist ? hist : NULL, full);
         /* the (possibly modified) caller palette is part of the result */
         {
            int nn = np < 0 ? 0 : (np > 256 ? 256 : np), q;
            logf_("Q:");
            for (q = 0; q < nn * 3; q++)
               logf_("%02x", ((unsigned char *)pal)[q]);
            logf_("|");
         }
      }
      else
      {
         fprintf(stderr, "harness: unknown setter %s\n", tokbuf);
         exit(2);
      }
   }
}

static void op_scenario(void)
{
   png_structp p = mk();
   png_infop info = png_create_info_struct(p);
   long nrows, len;
   volatile long r;
   int rc_init = 0;
   long have_info_pal;
   png_row_info ri0;
   size_t cap;

   apply_state(p);
   cap = (size_t)U();

   /* info mirrors the png_struct after IHDR/PLTE/tRNS were read */
   info->width = p->width;
   info->height = 1;
   info->bit_depth = p->bit_depth;
   info->color_type = p->color_type;
   info->interlace_type = p->interlaced;
   info->num_trans = p->num_trans;
   have_info_pal = (long)U();
   if (have_info_pal)
   {
      info->palette = (png_colorp)png_calloc(p, 256 * 3);
      info->free_me |= PNG_FREE_PLTE;
      info->num_palette = p->num_palette;
      if (p->palette)
         memcpy(info->palette, p->palette, 768);
   }
   info->gamma = (png_fixed_point)S();
   info->channels = (png_byte)U();
   info->pixel_depth = (png_byte)U();

   apply_script(p);

   if (setjmp(png_jmpbuf(p)) == 0)
      png_init_read_transformations(p);
   else
      rc_init = 1;
   if (setjmp(png_jmpbuf(p)) == 0)
      png_read_transform_info(p, info);
   else
      rc_init |= 2;
   printf("rc_init=%d\n", rc_init);
   dump_png(p);
   printf("info=%u,%u,%u,%u,%u,%u,%zu,%u,%d,%u\n", info->width, info->height, info->bit_depth, info->color_type,
          info->channels, info->pixel_depth, (size_t)info->rowbytes, info->num_trans, (int)info->gamma,
          info->interlace_type);
   dump_c16("info_background", &info->background);
   ph("info_palette", (png_const_bytep)info->palette, info->palette ? 768 : -1);
   out_log();

   /* rows */
   p->big_row_buf = (png_bytep)png_calloc(p, cap + 32 + CAP_EXTRA);
   p->row_buf = p->big_row_buf + 31;
   p->flags |= PNG_FLAG_ROW_INIT;
   ri0.width = (png_uint_32)U();
   ri0.rowbytes = (size_t)U();
   ri0.color_type = (png_byte)U();
   ri0.bit_depth = (png_byte)U();
   ri0.channels = (png_byte)U();
   ri0.pixel_depth = (png_byte)U();
   nrows = (long)U();
   for (r = 0; r < nrows; r++)
   {
      png_row_info ri = ri0;
      len = H(scratch, sizeof scratch);
      memset(p->row_buf, 0, cap + CAP_EXTRA + 1);
      memcpy(p->row_buf + 1, scratch, (size_t)len);
      if (setjmp(png_jmpbuf(p)) == 0)
         png_do_read_transformations(p, &ri);
      printf("ri=%u,%zu,%u,%u,%u,%u\n", ri.width, ri.rowbytes, ri.color_type, ri.bit_depth, ri.channels,
             ri.pixel_depth);
      ph("row", p->row_buf + 1, len);
      printf("num_palette_max=%d rgb2gray_status=%u\n", p->num_palette_max, p->rgb_to_gray_status);
      out_log();
   }
   png_destroy_read_struct(&p, &info, NULL);
}

int main(void)
{
   (void)setvbuf(stdout, NULL, _IOFBF, 1 << 20);
   while (rd())
   {
      char op[64];
      strncpy(op, tokbuf, sizeof op - 1);
      op[sizeof op - 1] = 0;
      if (!strcmp(op, "quit"))
         break;
      if (!strcmp(op, "build_gamma"))
         op_build_gamma();
      else if (!strcmp(op, "scenario"))
         op_scenario();
      else
         op_rowfn(op);
      printf("END\n");
      fflush(stdout);
   }
   return 0;
}
