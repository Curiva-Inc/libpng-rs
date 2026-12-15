/* set -> get round trips of every png_set_* (pngset.c) chunk/limit setter, including the failing paths: the output
 * (values, warning and error texts, jump markers) is compared byte for byte between the original C libpng and the
 * Rust port by tests/capi_set.rs.  Each section runs against a write struct and a read struct. */
#include <png.h>
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static png_structp png;
static png_infop info;
static int rd;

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

static void begin(const char *name, int read)
{
   rd = read;
   printf("== %s (%s)\n", name, read ? "read" : "write");
   png = read ? png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, on_error, on_warn)
              : png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, on_error, on_warn);
   info = png_create_info_struct(png);
}

static void end(void)
{
   if (rd)
      png_destroy_read_struct(&png, &info, NULL);
   else
      png_destroy_write_struct(&png, &info);
}

#define TRY(S) do { if (setjmp(png_jmpbuf(png)) == 0) { S; } else printf("  [jumped]\n"); } while (0)

static void valid(const char *l)
{
   printf("  %s: valid=%08x\n", l, (unsigned)png_get_valid(png, info, ~0u));
}

static void hex(const unsigned char *p, size_t n)
{
   size_t i;
   for (i = 0; i < n; i++)
      printf("%02x", p[i]);
}

/* ---------------------------------------------------------------------------------------------------------- */

static void show_ihdr(void)
{
   png_uint_32 w = 77, h = 77;
   int bd = 77, ct = 77, il = 77, cm = 77, ft = 77;
   unsigned r = 0;
   TRY(r = png_get_IHDR(png, info, &w, &h, &bd, &ct, &il, &cm, &ft));
   printf("  IHDR r=%u %u x %u bd=%d ct=%d il=%d cm=%d ft=%d rowbytes=%u ch=%d\n", r, (unsigned)w, (unsigned)h, bd, ct, il,
          cm, ft, (unsigned)png_get_rowbytes(png, info), png_get_channels(png, info));
}

static void t_ihdr(int read)
{
   begin("IHDR", read);
   TRY(png_set_IHDR(png, info, 10, 20, 8, PNG_COLOR_TYPE_RGB_ALPHA, PNG_INTERLACE_ADAM7, 0, 0));
   show_ihdr();
   TRY(png_set_IHDR(png, info, 0, 20, 8, 2, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 0, 8, 2, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 5, 3, 2, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 5, 16, 3, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 5, 8, 5, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 5, 8, 2, 2, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 5, 8, 2, 0, 1, 0));
   TRY(png_set_IHDR(png, info, 5, 5, 8, 2, 0, 0, 1));
   TRY(png_set_IHDR(png, info, 0x80000000u, 5, 8, 2, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 0x7fffffffu, 0x7fffffffu, 16, 6, 0, 0, 0));
   show_ihdr();
   printf("  limits %u %u cache %u malloc %lu\n", (unsigned)png_get_user_width_max(png), (unsigned)png_get_user_height_max(png),
          (unsigned)png_get_chunk_cache_max(png), (unsigned long)png_get_chunk_malloc_max(png));
   png_set_user_limits(png, 8, 9);
   printf("  limits %u %u\n", (unsigned)png_get_user_width_max(png), (unsigned)png_get_user_height_max(png));
   TRY(png_set_IHDR(png, info, 10, 5, 8, 0, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 5, 10, 8, 0, 0, 0, 0));
   TRY(png_set_IHDR(png, info, 8, 9, 1, 0, 0, 0, 0));
   show_ihdr();
   png_set_user_limits(png, 0, 0);
   TRY(png_set_IHDR(png, info, 1, 1, 8, 4, 0, 0, 0));
   show_ihdr();
   png_set_chunk_cache_max(png, 3);
   png_set_chunk_malloc_max(png, 1234);
   printf("  cache %u malloc %lu\n", (unsigned)png_get_chunk_cache_max(png), (unsigned long)png_get_chunk_malloc_max(png));
   png_set_chunk_malloc_max(png, 0);
   printf("  malloc(0) %lu\n", (unsigned long)png_get_chunk_malloc_max(png));
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void show_plte(void)
{
   png_colorp pal = NULL;
   int n = -1, i;
   unsigned r = png_get_PLTE(png, info, &pal, &n);
   printf("  PLTE r=%u n=%d:", r, n);
   for (i = 0; r && i < n; i++)
      printf(" %02x%02x%02x", pal[i].red, pal[i].green, pal[i].blue);
   printf("\n");
}

static void show_trns(void)
{
   png_bytep a = NULL;
   png_color_16p c = NULL;
   int n = -1, i;
   unsigned r = png_get_tRNS(png, info, &a, &n, &c);
   printf("  tRNS r=%u n=%d a=%s", r, n, a ? "set" : "null");
   for (i = 0; a && i < n; i++)
      printf(" %02x", a[i]);
   if (c)
      printf(" color idx=%u r=%u g=%u b=%u gray=%u", c->index, c->red, c->green, c->blue, c->gray);
   printf("\n");
}

static void show_hist(void)
{
   png_uint_16p h = NULL;
   unsigned r = png_get_hIST(png, info, &h);
   int i;
   printf("  hIST r=%u:", r);
   for (i = 0; r && i < 6; i++)
      printf(" %u", h[i]);
   printf("\n");
}

static void t_palette(int read)
{
   png_color pal[300];
   png_byte alpha[300];
   png_color_16 tc;
   png_uint_16 hist[300];
   png_colorp got;
   int i, n;
   for (i = 0; i < 300; i++)
   {
      pal[i].red = (png_byte)i;
      pal[i].green = (png_byte)(i * 3);
      pal[i].blue = (png_byte)(255 - i);
      alpha[i] = (png_byte)(i * 7);
      hist[i] = (png_uint_16)(1000 + i);
   }
   begin("PLTE tRNS hIST", read);
   /* before IHDR: color_type 0, bit_depth 0 */
   TRY(png_set_PLTE(png, info, pal, 4));
   show_plte();
   TRY(png_set_IHDR(png, info, 4, 4, 2, PNG_COLOR_TYPE_PALETTE, 0, 0, 0));
   TRY(png_set_hIST(png, info, hist)); /* no palette yet */
   TRY(png_set_PLTE(png, info, pal, 5));
   TRY(png_set_PLTE(png, info, pal, -1));
   TRY(png_set_PLTE(png, info, pal, 0));
   TRY(png_set_PLTE(png, info, NULL, 2));
   valid("after failures");
   TRY(png_set_PLTE(png, info, pal, 4));
   show_plte();
   TRY(png_set_hIST(png, info, hist));
   show_hist();
   TRY(png_set_hIST(png, info, NULL));
   /* tRNS on a palette image */
   TRY(png_set_tRNS(png, info, alpha, 3, NULL));
   show_trns();
   TRY(png_set_tRNS(png, info, alpha, 300, NULL));
   show_trns();
   TRY(png_set_tRNS(png, info, alpha, 0, NULL));
   show_trns();
   TRY(png_set_tRNS(png, info, NULL, 0, NULL));
   show_trns();
   memset(&tc, 0, sizeof tc);
   tc.index = 2;
   tc.gray = 9;
   TRY(png_set_tRNS(png, info, alpha, 2, &tc));
   show_trns();
   /* aliasing: the pointers handed out by the getters go straight back in */
   {
      png_bytep ga = NULL;
      int gn = 0;
      png_color_16p gc = NULL;
      png_get_tRNS(png, info, &ga, &gn, &gc);
      TRY(png_set_tRNS(png, info, ga, gn, gc));
      show_trns();
      png_get_PLTE(png, info, &got, &n);
      TRY(png_set_PLTE(png, info, got, n));
      show_plte();
   }
   /* RGB image: palette is a suggestion, larger allowed */
   TRY(png_set_IHDR(png, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0));
   TRY(png_set_PLTE(png, info, pal, 256));
   show_plte();
   TRY(png_set_PLTE(png, info, pal, 257));
   TRY(png_set_PLTE(png, info, pal, 3));
   show_plte();
   /* gray + tRNS colour, in and out of range */
   TRY(png_set_IHDR(png, info, 4, 4, 4, PNG_COLOR_TYPE_GRAY, 0, 0, 0));
   tc.gray = 15;
   TRY(png_set_tRNS(png, info, NULL, 0, &tc));
   show_trns();
   tc.gray = 16;
   TRY(png_set_tRNS(png, info, NULL, 0, &tc));
   show_trns();
   TRY(png_set_IHDR(png, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0));
   tc.red = 300;
   tc.green = 1;
   tc.blue = 2;
   TRY(png_set_tRNS(png, info, alpha, 5, &tc));
   show_trns();
   TRY(png_set_IHDR(png, info, 4, 4, 16, PNG_COLOR_TYPE_RGB, 0, 0, 0));
   TRY(png_set_tRNS(png, info, NULL, 7, &tc));
   show_trns();
   /* MNG: empty PLTE */
   printf("  mng=%u\n", (unsigned)png_permit_mng_features(png, PNG_FLAG_MNG_EMPTY_PLTE | PNG_FLAG_MNG_FILTER_64 | 0x100));
   TRY(png_set_IHDR(png, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0));
   TRY(png_set_PLTE(png, info, pal, 0));
   show_plte();
   printf("  mng=%u\n", (unsigned)png_permit_mng_features(png, 0));
   TRY(png_set_PLTE(png, info, pal, 0));
   printf("  mng(null png)=%u\n", (unsigned)png_permit_mng_features(NULL, 5));
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void t_simple(int read)
{
   png_color_16 bg, *gbg;
   png_color_8 sb, *gsb;
   png_time tm, *gtm;
   double d[10];
   png_fixed_point f[10];
   png_byte exif[8] = {'M', 'M', 0, '*', 1, 2, 3, 4}, *gexif;
   png_uint_32 nexif;
   png_uint_32 rx, ry;
   int unit;
   png_int_32 ox, oy;
   png_byte cp, tf, mc, fr;
   int i;
   double dcll, dfall, a[12];
   png_fixed_point fa[12];
   png_uint_32 ucll, ufall, umax, umin;

   begin("simple chunks", read);
   TRY(png_set_IHDR(png, info, 8, 8, 8, 2, 0, 0, 0));
   /* bKGD */
   memset(&bg, 0, sizeof bg);
   bg.index = 1;
   bg.red = 2;
   bg.green = 3;
   bg.blue = 4;
   bg.gray = 5;
   TRY(png_set_bKGD(png, info, &bg));
   TRY(png_set_bKGD(png, info, NULL));
   TRY(png_set_bKGD(NULL, info, &bg));
   TRY(png_set_bKGD(png, NULL, &bg));
   gbg = NULL;
   printf("  bKGD r=%u", png_get_bKGD(png, info, &gbg));
   printf(" %u %u %u %u %u\n", gbg->index, gbg->red, gbg->green, gbg->blue, gbg->gray);
   /* cHRM family */
   TRY(png_set_cHRM_fixed(png, info, 31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000));
   png_get_cHRM_fixed(png, info, &f[0], &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7]);
   printf("  cHRM_fixed %d %d %d %d %d %d %d %d\n", f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7]);
   TRY(png_set_cHRM(png, info, 0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06));
   png_get_cHRM(png, info, &d[0], &d[1], &d[2], &d[3], &d[4], &d[5], &d[6], &d[7]);
   printf("  cHRM %.5f %.5f %.5f %.5f %.5f %.5f %.5f %.5f\n", d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]);
   TRY(png_set_cHRM(png, info, 1e10, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06));
   TRY(png_set_cHRM(png, info, 0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, -1e12));
   TRY(png_set_cHRM_XYZ_fixed(png, info, 0, 0, 0, 0, 0, 0, 0, 0, 0));
   TRY(png_set_cHRM_XYZ_fixed(png, info, 41239, 21264, 1933, 35758, 71517, 11919, 18048, 7219, 95053));
   png_get_cHRM_XYZ_fixed(png, info, &fa[0], &fa[1], &fa[2], &fa[3], &fa[4], &fa[5], &fa[6], &fa[7], &fa[8]);
   printf("  cHRM_XYZ_fixed %d %d %d %d %d %d %d %d %d\n", fa[0], fa[1], fa[2], fa[3], fa[4], fa[5], fa[6], fa[7], fa[8]);
   png_get_cHRM_fixed(png, info, &f[0], &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7]);
   printf("  cHRM_fixed %d %d %d %d %d %d %d %d\n", f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7]);
   TRY(png_set_cHRM_XYZ(png, info, 0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505));
   png_get_cHRM_XYZ(png, info, &a[0], &a[1], &a[2], &a[3], &a[4], &a[5], &a[6], &a[7], &a[8]);
   printf("  cHRM_XYZ %.5f %.5f %.5f %.5f %.5f %.5f %.5f %.5f %.5f\n", a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8]);
   TRY(png_set_cHRM_XYZ(png, info, 0, 0, 0, 0, 0, 0, 0, 0, 1e300));
   /* cICP */
   TRY(png_set_cICP(png, info, 1, 13, 0, 1));
   printf("  cICP r=%u", png_get_cICP(png, info, &cp, &tf, &mc, &fr));
   printf(" %u %u %u %u\n", cp, tf, mc, fr);
   TRY(png_set_cICP(png, info, 9, 16, 3, 0));
   printf("  cICP r=%u", png_get_cICP(png, info, &cp, &tf, &mc, &fr));
   printf(" %u %u %u %u\n", cp, tf, mc, fr);
   /* cLLI */
   TRY(png_set_cLLI_fixed(png, info, 10000000, 5000000));
   png_get_cLLI_fixed(png, info, &ucll, &ufall);
   printf("  cLLI_fixed %u %u\n", (unsigned)ucll, (unsigned)ufall);
   TRY(png_set_cLLI_fixed(png, info, 0x80000000u, 1));
   TRY(png_set_cLLI_fixed(png, info, 1, 0xffffffffu));
   TRY(png_set_cLLI(png, info, 1000.5, 400.25));
   png_get_cLLI(png, info, &dcll, &dfall);
   printf("  cLLI %.4f %.4f\n", dcll, dfall);
   TRY(png_set_cLLI(png, info, 1e12, 1));
   TRY(png_set_cLLI(png, info, 1, -3));
   /* mDCV */
   TRY(png_set_mDCV_fixed(png, info, 31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000, 10000000, 50));
   png_get_mDCV_fixed(png, info, &f[0], &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7], &umax, &umin);
   printf("  mDCV_fixed %d %d %d %d %d %d %d %d %u %u\n", f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7], (unsigned)umax,
          (unsigned)umin);
   TRY(png_set_mDCV_fixed(png, info, 80000, 32900, 64000, 33000, 30000, 60000, 15000, 6000, 10000000, 50));
   TRY(png_set_mDCV_fixed(png, info, 31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000, 0x80000000u, 50));
   TRY(png_set_mDCV_fixed(png, info, -1, -1, 64000, 33000, 30000, 60000, 15000, 6000, 1, 0x80000000u));
   TRY(png_set_mDCV(png, info, 0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 1000.0, 0.0001));
   png_get_mDCV(png, info, &d[0], &d[1], &d[2], &d[3], &d[4], &d[5], &d[6], &d[7], &d[8], &d[9]);
   printf("  mDCV %.5f %.5f %.5f %.5f %.5f %.5f %.5f %.5f %.4f %.4f\n", d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7], d[8],
          d[9]);
   TRY(png_set_mDCV(png, info, 7.0, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 1000.0, 0.0001));
   TRY(png_set_mDCV(png, info, 0.3, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 1e12, 0.0001));
   /* eXIf */
   TRY(png_set_eXIf(png, info, exif));
   TRY(png_set_eXIf(NULL, info, exif));
   TRY(png_set_eXIf_1(png, info, 8, exif));
   gexif = NULL;
   nexif = 0;
   printf("  eXIf_1 r=%u", png_get_eXIf_1(png, info, &nexif, &gexif));
   printf(" n=%u: ", (unsigned)nexif);
   hex(gexif, nexif);
   printf("\n");
   TRY(png_set_eXIf_1(png, info, nexif, gexif)); /* aliasing */
   printf("  eXIf_1 r=%u n=%u\n", png_get_eXIf_1(png, info, &nexif, &gexif), (unsigned)nexif);
   TRY(png_set_eXIf_1(png, info, 4, NULL));
   TRY(png_set_eXIf_1(png, info, 0, exif));
   printf("  eXIf_1 r=%u n=%u\n", png_get_eXIf_1(png, info, &nexif, &gexif), (unsigned)nexif);
   /* gAMA */
   TRY(png_set_gAMA_fixed(png, info, 45455));
   png_get_gAMA_fixed(png, info, &f[0]);
   printf("  gAMA_fixed %d\n", f[0]);
   TRY(png_set_gAMA(png, info, 0.45455));
   png_get_gAMA(png, info, &d[0]);
   printf("  gAMA %.5f\n", d[0]);
   TRY(png_set_gAMA(png, info, 1e12));
   TRY(png_set_gAMA(png, info, -1e12));
   TRY(png_set_gAMA_fixed(png, info, -5));
   png_get_gAMA_fixed(png, info, &f[0]);
   printf("  gAMA_fixed %d\n", f[0]);
   /* oFFs, pHYs */
   TRY(png_set_oFFs(png, info, -5, 700, PNG_OFFSET_MICROMETER));
   printf("  oFFs r=%u", png_get_oFFs(png, info, &ox, &oy, &unit));
   printf(" %d %d %d\n", (int)ox, (int)oy, unit);
   TRY(png_set_oFFs(png, info, 1, 2, 9));
   printf("  oFFs r=%u", png_get_oFFs(png, info, &ox, &oy, &unit));
   printf(" %d %d %d\n", (int)ox, (int)oy, unit);
   TRY(png_set_pHYs(png, info, 2835, 5670, PNG_RESOLUTION_METER));
   printf("  pHYs r=%u", png_get_pHYs(png, info, &rx, &ry, &unit));
   printf(" %u %u %d dpi=%u\n", (unsigned)rx, (unsigned)ry, unit, (unsigned)png_get_pixels_per_inch(png, info));
   TRY(png_set_pHYs(png, info, 0, 1, 7));
   printf("  pHYs r=%u", png_get_pHYs(png, info, &rx, &ry, &unit));
   printf(" %u %u %d\n", (unsigned)rx, (unsigned)ry, unit);
   /* sBIT */
   memset(&sb, 0, sizeof sb);
   sb.red = 5;
   sb.green = 6;
   sb.blue = 7;
   sb.gray = 8;
   sb.alpha = 9;
   TRY(png_set_sBIT(png, info, &sb));
   TRY(png_set_sBIT(png, info, NULL));
   gsb = NULL;
   printf("  sBIT r=%u", png_get_sBIT(png, info, &gsb));
   printf(" %u %u %u %u %u\n", gsb->red, gsb->green, gsb->blue, gsb->gray, gsb->alpha);
   /* sRGB */
   TRY(png_set_sRGB(png, info, PNG_sRGB_INTENT_PERCEPTUAL));
   printf("  sRGB r=%u", png_get_sRGB(png, info, &i));
   printf(" %d\n", i);
   TRY(png_set_sRGB(png, info, 9));
   printf("  sRGB r=%u", png_get_sRGB(png, info, &i));
   printf(" %d\n", i);
   TRY(png_set_sRGB_gAMA_and_cHRM(png, info, PNG_sRGB_INTENT_RELATIVE));
   png_get_gAMA_fixed(png, info, &f[0]);
   png_get_cHRM_fixed(png, info, &f[1], &f[2], &f[3], &f[4], &f[5], &f[6], &f[7], &f[8]);
   png_get_sRGB(png, info, &i);
   printf("  sRGB+gAMA+cHRM %d: %d | %d %d %d %d %d %d %d %d\n", i, f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7], f[8]);
   /* tIME */
   tm.year = 2026;
   tm.month = 12;
   tm.day = 15;
   tm.hour = 23;
   tm.minute = 59;
   tm.second = 60;
   TRY(png_set_tIME(png, info, &tm));
   gtm = NULL;
   printf("  tIME r=%u", png_get_tIME(png, info, &gtm));
   printf(" %u-%u-%u %u:%u:%u\n", gtm->year, gtm->month, gtm->day, gtm->hour, gtm->minute, gtm->second);
   {
      static const png_time bad[] = {{2026, 0, 1, 0, 0, 0}, {2026, 13, 1, 0, 0, 0}, {2026, 1, 0, 0, 0, 0}, {2026, 1, 32, 0, 0, 0},
                                     {2026, 1, 1, 24, 0, 0}, {2026, 1, 1, 0, 60, 0}, {2026, 1, 1, 0, 0, 61}};
      for (i = 0; i < (int)(sizeof bad / sizeof bad[0]); i++)
      {
         tm = bad[i];
         TRY(png_set_tIME(png, info, &tm));
      }
      TRY(png_set_tIME(png, info, NULL));
   }
   {
      char buf[29];
      tm.year = 1999;
      tm.month = 2;
      tm.day = 3;
      tm.hour = 4;
      tm.minute = 5;
      tm.second = 6;
      printf("  rfc1123 %s\n", png_convert_to_rfc1123(png, &tm));
      printf("  rfc1123b r=%d %s\n", png_convert_to_rfc1123_buffer(buf, &tm), buf);
   }
   /* invalid() */
   valid("before invalid");
   png_set_invalid(png, info, PNG_INFO_cHRM | PNG_INFO_tIME);
   valid("after invalid");
   png_set_invalid(png, info, 0);
   png_set_invalid(NULL, info, ~0);
   png_set_invalid(png, NULL, ~0);
   valid("after no-ops");
   png_set_invalid(png, info, ~0);
   valid("all invalid");
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void show_iccp(void)
{
   png_charp name = NULL;
   int ct = -1;
   png_bytep prof = NULL;
   png_uint_32 len = 0;
   unsigned r = png_get_iCCP(png, info, &name, &ct, &prof, &len);
   printf("  iCCP r=%u name=%s ct=%d len=%u:", r, r ? name : "-", ct, (unsigned)len);
   if (r)
      hex(prof, len > 8 ? 8 : len);
   printf("\n");
}

static void t_iccp(int read)
{
   unsigned char prof[100];
   int i;
   for (i = 0; i < 100; i++)
      prof[i] = (unsigned char)(i + 1);
   prof[0] = prof[1] = prof[2] = 0; /* ICC header: profile size (png_get_iCCP reports proflen from it) */
   prof[3] = 100;
   begin("iCCP", read);
   TRY(png_set_iCCP(png, info, "profile", 0, prof, 100));
   show_iccp();
   { /* aliasing */
      png_charp n;
      int c;
      png_bytep p;
      png_uint_32 l;
      png_get_iCCP(png, info, &n, &c, &p, &l);
      TRY(png_set_iCCP(png, info, n, c, p, l));
      show_iccp();
   }
   TRY(png_set_iCCP(png, info, "other", 0, prof, 10));
   show_iccp();
   TRY(png_set_iCCP(png, info, "bad", 1, prof, 10));
   show_iccp();
   TRY(png_set_iCCP(png, info, NULL, 0, prof, 10));
   TRY(png_set_iCCP(png, info, "x", 0, NULL, 10));
   TRY(png_set_iCCP(png, info, "", 0, prof, 8));
   show_iccp();
   png_set_benign_errors(png, 1);
   TRY(png_set_iCCP(png, info, "benign", 3, prof, 9));
   show_iccp();
   png_set_benign_errors(png, 0);
   png_set_chunk_malloc_max(png, 50);
   TRY(png_set_iCCP(png, info, "big", 0, prof, 100));
   show_iccp();
   png_set_benign_errors(png, 1);
   TRY(png_set_iCCP(png, info, "big", 0, prof, 100));
   show_iccp();
   TRY(png_set_iCCP(png, info, "ok", 0, prof, 50));
   show_iccp();
   TRY(png_set_eXIf_1(png, info, 100, prof));
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void show_text(const char *l)
{
   png_textp t = NULL;
   int n = -1, i;
   int r = png_get_text(png, info, &t, &n);
   printf("  text %s r=%d n=%d\n", l, r, n);
   for (i = 0; i < r; i++)
      printf("   [%d] comp=%d key=%s text=%s len=%lu ilen=%lu lang=%s lkey=%s\n", i, t[i].compression, t[i].key ? t[i].key : "(null)",
             t[i].text ? t[i].text : "(null)", (unsigned long)t[i].text_length, (unsigned long)t[i].itxt_length,
             t[i].lang ? t[i].lang : "(null)", t[i].lang_key ? t[i].lang_key : "(null)");
}

static void t_text(int read)
{
   png_text t[5];
   char longkey[100];
   int i;
   begin("text", read);
   memset(t, 0, sizeof t);
   t[0].compression = PNG_TEXT_COMPRESSION_NONE;
   t[0].key = "Title";
   t[0].text = "Hello";
   t[1].compression = PNG_TEXT_COMPRESSION_zTXt;
   t[1].key = "Comment";
   t[1].text = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";
   t[2].compression = PNG_ITXT_COMPRESSION_NONE;
   t[2].key = "Author";
   t[2].text = "Jose \xc3\xa9";
   t[2].lang = "en";
   t[2].lang_key = "Verfasser";
   t[3].compression = PNG_TEXT_COMPRESSION_NONE;
   t[3].key = NULL; /* skipped */
   t[3].text = "skipped";
   t[4].compression = PNG_ITXT_COMPRESSION_zTXt;
   t[4].key = "Description";
   t[4].text = "";
   t[4].lang = "de";
   t[4].lang_key = NULL;
   TRY(png_set_text(png, info, t, 5));
   show_text("first");
   valid("text");
   /* append */
   t[0].key = "Second";
   t[0].text = NULL;
   TRY(png_set_text(png, info, t, 1));
   show_text("append");
   /* aliasing: set what get returned */
   {
      png_textp g;
      int n;
      png_get_text(png, info, &g, &n);
      TRY(png_set_text(png, info, g, n));
      show_text("alias");
   }
   /* invalid compression values, length checks */
   t[0].compression = 7;
   t[0].key = "BadComp";
   t[0].text = "abc";
   TRY(png_set_text(png, info, t, 1));
   t[0].compression = -4;
   TRY(png_set_text(png, info, t, 1));
   t[0].compression = PNG_TEXT_COMPRESSION_NONE_WR;
   TRY(png_set_text(png, info, t, 1));
   t[0].compression = PNG_TEXT_COMPRESSION_zTXt_WR;
   TRY(png_set_text(png, info, t, 1));
   t[0].compression = PNG_ITXT_COMPRESSION_NONE;
   t[0].lang = "x";
   t[0].lang_key = "y";
   TRY(png_set_text(png, info, t, 1));
   show_text("compressions");
   for (i = 0; i < 99; i++)
      longkey[i] = (char)('a' + i % 26);
   longkey[99] = 0;
   t[0].compression = 0;
   t[0].key = longkey;
   t[0].lang = NULL;
   t[0].lang_key = NULL;
   TRY(png_set_text(png, info, t, 1));
   t[0].key = "";
   TRY(png_set_text(png, info, t, 1));
   TRY(png_set_text(png, info, t, 0));
   TRY(png_set_text(png, info, t, -1));
   TRY(png_set_text(png, info, NULL, 3));
   TRY(png_set_text(NULL, info, t, 1));
   TRY(png_set_text(png, NULL, t, 1));
   show_text("end");
   png_set_chunk_malloc_max(png, 20);
   t[0].key = "Limited";
   t[0].text = "0123456789012345678901234567890123456789";
   t[0].compression = PNG_TEXT_COMPRESSION_NONE;
   TRY(png_set_text(png, info, t, 1));
   show_text("limited");
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void show_splt(void)
{
   png_sPLT_tp s = NULL;
   int n = png_get_sPLT(png, info, &s), i, j;
   printf("  sPLT n=%d\n", n);
   for (i = 0; i < n; i++)
   {
      printf("   [%d] %s depth=%d nentries=%d:", i, s[i].name, s[i].depth, (int)s[i].nentries);
      for (j = 0; j < s[i].nentries; j++)
         printf(" (%u,%u,%u,%u,%u)", s[i].entries[j].red, s[i].entries[j].green, s[i].entries[j].blue, s[i].entries[j].alpha,
                s[i].entries[j].frequency);
      printf("\n");
   }
}

static void t_splt(int read)
{
   png_sPLT_entry e[3] = {{1, 2, 3, 4, 5}, {6, 7, 8, 9, 10}, {65535, 0, 65535, 0, 65535}};
   png_sPLT_entry e1[1] = {{11, 12, 13, 14, 15}};
   png_sPLT_t s[3];
   begin("sPLT", read);
   memset(s, 0, sizeof s);
   s[0].name = "first";
   s[0].depth = 8;
   s[0].entries = e;
   s[0].nentries = 3;
   s[1].name = "second";
   s[1].depth = 16;
   s[1].entries = e1;
   s[1].nentries = 1;
   TRY(png_set_sPLT(png, info, s, 2));
   show_splt();
   valid("sPLT");
   TRY(png_set_sPLT(png, info, s, 2));
   show_splt();
   s[2].name = NULL;
   s[2].entries = e;
   s[2].nentries = 3;
   TRY(png_set_sPLT(png, info, &s[2], 1));
   show_splt();
   png_set_benign_errors(png, 1);
   TRY(png_set_sPLT(png, info, &s[2], 1));
   s[2].name = "third";
   s[2].entries = NULL;
   TRY(png_set_sPLT(png, info, &s[2], 1));
   show_splt();
   s[2].entries = e;
   s[2].nentries = 0;
   TRY(png_set_sPLT(png, info, &s[2], 1));
   s[2].nentries = -2;
   TRY(png_set_sPLT(png, info, &s[2], 1));
   show_splt();
   TRY(png_set_sPLT(png, info, s, 0));
   TRY(png_set_sPLT(png, info, s, -1));
   TRY(png_set_sPLT(png, info, NULL, 1));
   TRY(png_set_sPLT(NULL, info, s, 1));
   TRY(png_set_sPLT(png, NULL, s, 1));
   { /* aliasing */
      png_sPLT_tp g;
      int n = png_get_sPLT(png, info, &g);
      TRY(png_set_sPLT(png, info, g, n));
      show_splt();
   }
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void show_unknown(void)
{
   png_unknown_chunkp u = NULL;
   int n = png_get_unknown_chunks(png, info, &u), i;
   printf("  unknown n=%d\n", n);
   for (i = 0; i < n; i++)
   {
      printf("   [%d] %s size=%lu loc=%u data=", i, u[i].name, (unsigned long)u[i].size, u[i].location);
      hex(u[i].data, u[i].size);
      printf("\n");
   }
}

static void t_unknown(int read)
{
   png_byte d1[3] = {1, 2, 3}, d2[1] = {9};
   png_unknown_chunk u[3];
   begin("unknown chunks", read);
   memset(u, 0, sizeof u);
   memcpy(u[0].name, "prVt", 5);
   u[0].data = d1;
   u[0].size = 3;
   u[0].location = PNG_HAVE_IHDR;
   memcpy(u[1].name, "pRiV", 5);
   u[1].data = NULL;
   u[1].size = 0;
   u[1].location = PNG_AFTER_IDAT;
   memcpy(u[2].name, "puBl", 5);
   u[2].data = d2;
   u[2].size = 1;
   u[2].location = PNG_HAVE_IHDR | PNG_HAVE_PLTE; /* two bits: top-most wins */
   TRY(png_set_unknown_chunks(png, info, u, 3));
   show_unknown();
   valid("unknown");
   u[0].location = 0;
   TRY(png_set_unknown_chunks(png, info, u, 1));
   show_unknown();
   u[0].location = 0x7f;
   TRY(png_set_unknown_chunks(png, info, u, 1));
   show_unknown();
   TRY(png_set_unknown_chunks(png, info, u, 0));
   TRY(png_set_unknown_chunks(png, info, NULL, 2));
   TRY(png_set_unknown_chunks(NULL, info, u, 2));
   TRY(png_set_unknown_chunks(png, NULL, u, 2));
   TRY(png_set_unknown_chunk_location(png, info, 0, PNG_HAVE_PLTE));
   TRY(png_set_unknown_chunk_location(png, info, 1, PNG_HAVE_IHDR));
   TRY(png_set_unknown_chunk_location(png, info, 2, 0));
   TRY(png_set_unknown_chunk_location(png, info, 2, 0x04 /* PNG_HAVE_IDAT, private */));
   TRY(png_set_unknown_chunk_location(png, info, 3, PNG_AFTER_IDAT));
   TRY(png_set_unknown_chunk_location(png, info, -1, PNG_AFTER_IDAT));
   TRY(png_set_unknown_chunk_location(png, info, 0, PNG_HAVE_PLTE | PNG_AFTER_IDAT));
   TRY(png_set_unknown_chunk_location(NULL, info, 0, PNG_AFTER_IDAT));
   show_unknown();
   { /* aliasing */
      png_unknown_chunkp g;
      int n = png_get_unknown_chunks(png, info, &g);
      TRY(png_set_unknown_chunks(png, info, g, n));
      show_unknown();
   }
   end();
}

static void show_keep(const char *names)
{
   const char *p;
   printf("  handle:");
   for (p = names; *p; p += 5)
      printf(" %s=%d", p, png_handle_as_unknown(png, (png_const_bytep)p));
   printf("\n");
}

static void t_keep(int read)
{
   static const char names[] = "prVt\0pRiV\0tEXt\0IDAT\0bKGD\0xxxx\0";
   begin("keep unknown chunks", read);
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_ALWAYS, (png_const_bytep) "prVt\0pRiV\0", 2));
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_NEVER, (png_const_bytep) "prVt\0", 1));
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_IF_SAFE, NULL, 0));
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_AS_DEFAULT, (png_const_bytep) "prVt\0pRiV\0", 2));
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_ALWAYS, NULL, -1));
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_AS_DEFAULT, (png_const_bytep) "tEXt\0", 1));
   show_keep(names);
   TRY(png_set_keep_unknown_chunks(png, 9, (png_const_bytep) "prVt\0", 1));
   TRY(png_set_keep_unknown_chunks(png, -1, (png_const_bytep) "prVt\0", 1));
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_ALWAYS, NULL, 3));
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_ALWAYS, (png_const_bytep) "prVt\0", 0x7fffffff));
   TRY(png_set_keep_unknown_chunks(NULL, PNG_HANDLE_CHUNK_ALWAYS, (png_const_bytep) "prVt\0", 1));
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_NEVER, (png_const_bytep) "ab\0\0\0", 1));
   show_keep(names);
   printf("  handle NULL name=%d NULL png=%d\n", png_handle_as_unknown(png, NULL), png_handle_as_unknown(NULL, (png_const_bytep) "prVt"));
   png_set_benign_errors(png, 1);
   TRY(png_set_keep_unknown_chunks(png, 9, (png_const_bytep) "prVt\0", 1));
   TRY(png_set_keep_unknown_chunks(png, PNG_HANDLE_CHUNK_ALWAYS, NULL, 3));
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void t_scal_pcal(int read)
{
   int unit;
   double w, h;
   png_fixed_point fw, fh;
   png_charp sw, sh;
   png_charp purpose, units, *params;
   png_int_32 x0, x1;
   int type, np, i;
   const char *p3[3] = {"1.5", "-2e3", "0.0"};
   const char *pbad[2] = {"1.5", "abc"};
   const char *pnull[2] = {"1.5", NULL};

   begin("sCAL pCAL", read);
   TRY(png_set_sCAL(png, info, PNG_SCALE_METER, 0.5, 1.25));
   w = h = -1;
   printf("  sCAL r=%u", png_get_sCAL(png, info, &unit, &w, &h));
   printf(" unit=%d %.6f %.6f\n", unit, w, h);
   png_get_sCAL_s(png, info, &unit, &sw, &sh);
   printf("  sCAL_s %d %s %s\n", unit, sw, sh);
   TRY(png_set_sCAL_fixed(png, info, PNG_SCALE_RADIAN, 12345, 67890));
   TRY(png_get_sCAL_fixed(png, info, &unit, &fw, &fh));
   printf("  sCAL_fixed %d %d %d\n", unit, fw, fh);
   png_get_sCAL_s(png, info, &unit, &sw, &sh);
   printf("  sCAL_s %d %s %s\n", unit, sw, sh);
   TRY(png_set_sCAL(png, info, 0, 1, 1));
   TRY(png_set_sCAL(png, info, 3, 1, 1));
   TRY(png_set_sCAL(png, info, 1, 0, 1));
   TRY(png_set_sCAL(png, info, 1, 1, -1));
   TRY(png_set_sCAL(png, info, 1, 1e300, 1));
   TRY(png_set_sCAL(png, info, 1, 1e-30, 1e-30));
   png_get_sCAL_s(png, info, &unit, &sw, &sh);
   printf("  sCAL_s %d %s %s\n", unit, sw, sh);
   TRY(png_set_sCAL_fixed(png, info, 1, 0, 5));
   TRY(png_set_sCAL_fixed(png, info, 1, 5, -5));
   TRY(png_set_sCAL_fixed(png, info, 0, 5, 5));
   TRY(png_set_sCAL_fixed(png, info, 1, 2147483647, 1));
   png_get_sCAL_s(png, info, &unit, &sw, &sh);
   printf("  sCAL_s %d %s %s\n", unit, sw, sh);
   TRY(png_set_sCAL_s(png, info, 2, "1.5e10", "0.25"));
   png_get_sCAL_s(png, info, &unit, &sw, &sh);
   printf("  sCAL_s %d %s %s\n", unit, sw, sh);
   TRY(png_set_sCAL_s(png, info, 2, "abc", "0.25"));
   TRY(png_set_sCAL_s(png, info, 2, "1", "-1"));
   TRY(png_set_sCAL_s(png, info, 2, "-1", "1"));
   TRY(png_set_sCAL_s(png, info, 2, "", "1"));
   TRY(png_set_sCAL_s(png, info, 2, "1", ""));
   TRY(png_set_sCAL_s(png, info, 2, NULL, "1"));
   TRY(png_set_sCAL_s(png, info, 2, "1", NULL));
   TRY(png_set_sCAL_s(png, info, 0, "1", "1"));
   TRY(png_set_sCAL_s(png, info, 3, "1", "1"));
   TRY(png_set_sCAL_s(png, info, 1, "1.", ".5"));
   TRY(png_set_sCAL_s(png, info, 1, "0x10", "1"));
   TRY(png_set_sCAL_s(png, info, 1, "1e", "1"));
   TRY(png_set_sCAL_s(png, info, 1, "123456789012345678901234567890123456789012345678901234567890", "1"));
   png_get_sCAL_s(png, info, &unit, &sw, &sh);
   printf("  sCAL_s %d %s %s\n", unit, sw, sh);
   printf("  sCAL r=%u", png_get_sCAL(png, info, &unit, &w, &h));
   printf(" unit=%d %.6g %.6g\n", unit, w, h);
   valid("sCAL");

   /* pCAL */
   TRY(png_set_pCAL(png, info, "Depth", 0, 1000, PNG_EQUATION_LINEAR, 2, "m", (png_charpp)p3));
   printf("  pCAL r=%u", png_get_pCAL(png, info, &purpose, &x0, &x1, &type, &np, &units, &params));
   printf(" %s %d %d type=%d n=%d %s:", purpose, (int)x0, (int)x1, type, np, units);
   for (i = 0; i < np; i++)
      printf(" %s", params[i]);
   printf(" end=%s\n", params[np] ? "nonnull" : "null");
   TRY(png_set_pCAL(png, info, "Zero", -1, 1, PNG_EQUATION_BASE_E, 0, "", NULL));
   printf("  pCAL r=%u", png_get_pCAL(png, info, &purpose, &x0, &x1, &type, &np, &units, &params));
   printf(" %s %d %d type=%d n=%d [%s]\n", purpose, (int)x0, (int)x1, type, np, units);
   TRY(png_set_pCAL(png, info, "T", 0, 1, 4, 0, "u", NULL));
   TRY(png_set_pCAL(png, info, "T", 0, 1, -1, 0, "u", NULL));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 0, 256, "u", (png_charpp)p3));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 0, -1, "u", (png_charpp)p3));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 0, 2, "u", (png_charpp)pbad));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 0, 2, "u", (png_charpp)pnull));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 0, 3, "u", NULL));
   TRY(png_set_pCAL(png, info, NULL, 0, 1, 0, 0, "u", NULL));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 0, 0, NULL, NULL));
   TRY(png_set_pCAL(NULL, info, "T", 0, 1, 0, 0, "u", NULL));
   TRY(png_set_pCAL(png, NULL, "T", 0, 1, 0, 0, "u", NULL));
   TRY(png_set_pCAL(png, info, "T", 0, 1, 7, 300, "u", NULL));
   TRY(png_set_pCAL(png, info, "Three", 5, 9, PNG_EQUATION_HYPERBOLIC, 3, "kg", (png_charpp)p3));
   printf("  pCAL r=%u", png_get_pCAL(png, info, &purpose, &x0, &x1, &type, &np, &units, &params));
   printf(" %s %d %d type=%d n=%d %s:", purpose, (int)x0, (int)x1, type, np, units);
   for (i = 0; i < np; i++)
      printf(" %s", params[i]);
   printf("\n");
   valid("pCAL");
   { /* aliasing */
      png_charp pu, un, *pp;
      png_int_32 a0, a1;
      int ty, n;
      png_get_pCAL(png, info, &pu, &a0, &a1, &ty, &n, &un, &pp);
      TRY(png_set_pCAL(png, info, pu, a0, a1, ty, n, un, pp));
      printf("  pCAL r=%u", png_get_pCAL(png, info, &purpose, &x0, &x1, &type, &np, &units, &params));
      printf(" %s %d %d type=%d n=%d %s:", purpose, (int)x0, (int)x1, type, np, units);
      for (i = 0; i < np; i++)
         printf(" %s", params[i]);
      printf("\n");
   }
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void t_rows(int read)
{
   png_bytep rows[4], other[4], *got;
   png_byte buf[4][8];
   int i;
   begin("rows", read);
   for (i = 0; i < 4; i++)
   {
      memset(buf[i], i, 8);
      rows[i] = buf[i];
   }
   TRY(png_set_IHDR(png, info, 8, 4, 8, PNG_COLOR_TYPE_GRAY, 0, 0, 0));
   printf("  rows initially %s\n", png_get_rows(png, info) ? "set" : "null");
   png_set_rows(png, info, rows);
   valid("rows set");
   got = png_get_rows(png, info);
   printf("  same=%d row2[0]=%d\n", got == rows, got ? got[2][0] : -1);
   png_set_rows(png, info, rows);
   png_set_rows(png, info, NULL);
   valid("rows NULL");
   printf("  rows %s\n", png_get_rows(png, info) ? "set" : "null");
   png_set_rows(png, info, rows);
   png_set_rows(NULL, info, rows);
   png_set_rows(png, NULL, rows);
   png_free_data(png, info, PNG_FREE_ROWS, 0);
   valid("freed (not owned)");
   /* library-owned rows through png_data_freer */
   for (i = 0; i < 4; i++)
   {
      other[i] = png_malloc(png, 8);
      memset(other[i], 0x40 + i, 8);
   }
   {
      png_bytepp tbl = png_malloc(png, 4 * sizeof(png_bytep));
      memcpy(tbl, other, sizeof other);
      png_set_rows(png, info, tbl);
      png_data_freer(png, info, PNG_DESTROY_WILL_FREE_DATA, PNG_FREE_ROWS);
      valid("owned rows");
      png_set_rows(png, info, rows); /* frees the owned table */
      valid("replaced");
      printf("  rows same=%d\n", png_get_rows(png, info) == rows);
      png_data_freer(png, info, PNG_USER_WILL_FREE_DATA, PNG_FREE_ROWS); /* rows[] is stack memory */
   }
   for (i = 0; i < 4; i++)
   {
      other[i] = png_malloc(png, 8);
      memset(other[i], 0x50 + i, 8);
   }
   {
      png_bytepp tbl = png_malloc(png, 4 * sizeof(png_bytep));
      memcpy(tbl, other, sizeof other);
      png_set_rows(png, info, tbl);
      png_data_freer(png, info, PNG_DESTROY_WILL_FREE_DATA, PNG_FREE_ROWS);
      printf("  owned again same=%d\n", png_get_rows(png, info) == tbl);
      /* freed by png_destroy_*: rows + table */
   }
   end();
}

/* ---------------------------------------------------------------------------------------------------------- */

static void t_limits_misc(int read)
{
   int i;
   png_color pal[256];
   png_time tm;
   begin("limits and misc", read);
   printf("  option(-1)=%d option(1)=%d option(2)=%d option(3)=%d option(99)=%d\n", png_set_option(png, -1, 1), png_set_option(png, 1, 1),
          png_set_option(png, 2, 1), png_set_option(png, 3, 1), png_set_option(png, 99, 1));
   for (i = 0; i < 20; i++)
      printf(" %d:%d", i, png_set_option(png, i, i & 4 ? 0 : 1));
   for (i = 0; i < 20; i++)
      printf(" %d:%d", i, png_set_option(png, i, 0));
   printf("\n  option(NULL)=%d\n", png_set_option(NULL, 2, 1));
   /* compression buffer size */
   printf("  bufsize=%lu\n", (unsigned long)png_get_compression_buffer_size(png));
   TRY(png_set_compression_buffer_size(png, 0));
   TRY(png_set_compression_buffer_size(png, 0x80000000u));
   TRY(png_set_compression_buffer_size(png, 3));
   printf("  bufsize=%lu\n", (unsigned long)png_get_compression_buffer_size(png));
   TRY(png_set_compression_buffer_size(png, 6));
   printf("  bufsize=%lu\n", (unsigned long)png_get_compression_buffer_size(png));
   TRY(png_set_compression_buffer_size(png, 12345));
   printf("  bufsize=%lu\n", (unsigned long)png_get_compression_buffer_size(png));
   TRY(png_set_compression_buffer_size(png, 0x7fffffff));
   printf("  bufsize=%lu\n", (unsigned long)png_get_compression_buffer_size(png));
   TRY(png_set_compression_buffer_size(NULL, 100));
   /* compression parameters */
   TRY(png_set_compression_level(png, 9));
   TRY(png_set_compression_mem_level(png, 8));
   TRY(png_set_compression_strategy(png, 2));
   TRY(png_set_compression_window_bits(png, 16));
   TRY(png_set_compression_window_bits(png, 7));
   TRY(png_set_compression_window_bits(png, 12));
   TRY(png_set_compression_method(png, 8));
   TRY(png_set_compression_method(png, 7));
   TRY(png_set_text_compression_level(png, 1));
   TRY(png_set_text_compression_mem_level(png, 9));
   TRY(png_set_text_compression_strategy(png, 3));
   TRY(png_set_text_compression_window_bits(png, 99));
   TRY(png_set_text_compression_window_bits(png, 0));
   TRY(png_set_text_compression_window_bits(png, 10));
   TRY(png_set_text_compression_method(png, 0));
   TRY(png_set_text_compression_method(png, 8));
   png_set_compression_level(NULL, 1);
   png_set_text_compression_method(NULL, 1);
   /* invalid-index checking, benign errors */
   png_set_check_for_invalid_index(png, 1);
   printf("  palette_max=%d\n", png_get_palette_max(png, info));
   png_set_check_for_invalid_index(png, 0);
   printf("  palette_max=%d\n", png_get_palette_max(png, info));
   png_set_check_for_invalid_index(png, -5);
   printf("  palette_max=%d\n", png_get_palette_max(png, info));
   png_set_user_limits(NULL, 1, 1);
   png_set_chunk_cache_max(NULL, 1);
   png_set_chunk_malloc_max(NULL, 1);
   /* helpers */
   memset(pal, 0xAA, sizeof pal);
   png_build_grayscale_palette(1, pal);
   printf("  gray1: %02x %02x %02x\n", pal[0].red, pal[1].green, pal[2].blue);
   png_build_grayscale_palette(2, pal);
   printf("  gray2: %02x %02x %02x %02x %02x\n", pal[0].red, pal[1].red, pal[2].red, pal[3].red, pal[4].red);
   png_build_grayscale_palette(4, pal);
   printf("  gray4: %02x %02x %02x\n", pal[1].red, pal[15].red, pal[16].red);
   png_build_grayscale_palette(8, pal);
   printf("  gray8: %02x %02x %02x\n", pal[1].red, pal[128].green, pal[255].blue);
   png_build_grayscale_palette(3, pal);
   png_build_grayscale_palette(8, NULL);
   {
      struct tm t;
      time_t when = 1700000000;
      memset(&t, 0, sizeof t);
      t.tm_year = 99;
      t.tm_mon = 11;
      t.tm_mday = 31;
      t.tm_hour = 23;
      t.tm_min = 59;
      t.tm_sec = 58;
      png_convert_from_struct_tm(&tm, &t);
      printf("  tm: %u-%u-%u %u:%u:%u\n", tm.year, tm.month, tm.day, tm.hour, tm.minute, tm.second);
      png_convert_from_time_t(&tm, when);
      printf("  time_t: %u-%u-%u %u:%u:%u\n", tm.year, tm.month, tm.day, tm.hour, tm.minute, tm.second);
      png_convert_from_time_t(&tm, 0);
      printf("  time_t: %u-%u-%u %u:%u:%u\n", tm.year, tm.month, tm.day, tm.hour, tm.minute, tm.second);
   }
   end();
}

/* NULL/invalid handle arguments to every setter taking them must be harmless. */
static void t_null(void)
{
   png_color_16 c16 = {0};
   png_color_8 c8 = {0};
   png_time tm = {2000, 1, 1, 0, 0, 0};
   png_color pal[2] = {{1, 2, 3}, {4, 5, 6}};
   png_byte b[4] = {1, 2, 3, 4};
   printf("== NULL arguments\n");
   png_set_bKGD(NULL, NULL, &c16);
   png_set_cHRM_fixed(NULL, NULL, 1, 2, 3, 4, 5, 6, 7, 8);
   png_set_cHRM(NULL, NULL, 1, 2, 3, 4, 5, 6, 7, 8);
   png_set_cHRM_XYZ(NULL, NULL, 1, 2, 3, 4, 5, 6, 7, 8, 9);
   png_set_cHRM_XYZ_fixed(NULL, NULL, 1, 2, 3, 4, 5, 6, 7, 8, 9);
   png_set_cICP(NULL, NULL, 1, 2, 3, 4);
   png_set_cLLI(NULL, NULL, 1, 2);
   png_set_cLLI_fixed(NULL, NULL, 1, 2);
   png_set_mDCV(NULL, NULL, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
   png_set_mDCV_fixed(NULL, NULL, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
   png_set_eXIf_1(NULL, NULL, 4, b);
   png_set_gAMA(NULL, NULL, 1);
   png_set_gAMA_fixed(NULL, NULL, 1);
   png_set_hIST(NULL, NULL, (png_uint_16p)b);
   png_set_IHDR(NULL, NULL, 1, 1, 8, 0, 0, 0, 0);
   png_set_oFFs(NULL, NULL, 1, 1, 0);
   png_set_pCAL(NULL, NULL, "a", 0, 0, 0, 0, "b", NULL);
   png_set_sCAL(NULL, NULL, 1, 1, 1);
   png_set_sCAL_fixed(NULL, NULL, 1, 1, 1);
   png_set_sCAL_s(NULL, NULL, 1, "1", "1");
   png_set_pHYs(NULL, NULL, 1, 1, 1);
   png_set_PLTE(NULL, NULL, pal, 2);
   png_set_sBIT(NULL, NULL, &c8);
   png_set_sRGB(NULL, NULL, 1);
   png_set_sRGB_gAMA_and_cHRM(NULL, NULL, 1);
   png_set_iCCP(NULL, NULL, "a", 0, b, 4);
   png_set_text(NULL, NULL, NULL, 0);
   png_set_tIME(NULL, NULL, &tm);
   png_set_tRNS(NULL, NULL, b, 4, &c16);
   png_set_sPLT(NULL, NULL, NULL, 0);
   png_set_unknown_chunks(NULL, NULL, NULL, 0);
   png_set_unknown_chunk_location(NULL, NULL, 0, 0);
   png_set_keep_unknown_chunks(NULL, 1, NULL, 0);
   png_set_rows(NULL, NULL, NULL);
   png_set_invalid(NULL, NULL, 0);
   png_set_compression_buffer_size(NULL, 8);
   png_set_user_limits(NULL, 1, 1);
   printf("  permit=%u option=%d handle=%d\n", (unsigned)png_permit_mng_features(NULL, 1), png_set_option(NULL, 2, 1),
          png_handle_as_unknown(NULL, b));
   printf("DONE-NULL\n");
}

int main(void)
{
   int r;
   for (r = 0; r < 2; r++)
   {
      t_ihdr(r);
      t_palette(r);
      t_simple(r);
      t_iccp(r);
      t_text(r);
      t_splt(r);
      t_unknown(r);
      t_keep(r);
      t_scal_pcal(r);
      t_rows(r);
      t_limits_misc(r);
   }
   t_null();
   printf("DONE\n");
   return 0;
}
