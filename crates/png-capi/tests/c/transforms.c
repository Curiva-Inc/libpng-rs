/* The transform setters (pngrtran.c / pngtrans.c / pngwtran.c exports) called in every state they can be called
 * in without reading or writing pixel data: return values, warning / error texts, in-place palette updates of
 * png_set_quantize, user transform info.  Output is compared byte for byte with the original C libpng by
 * tests/capi_set.rs. */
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

static int dummy_marker;

static void PNGCBAPI user_tr(png_structp p, png_row_infop ri, png_bytep row)
{
   (void)p; (void)ri; (void)row;
}

static void t_common(int read)
{
   begin("expand/strip/gray", read);
   TRY(png_set_expand(png));
   TRY(png_set_expand_16(png));
   TRY(png_set_palette_to_rgb(png));
   TRY(png_set_expand_gray_1_2_4_to_8(png));
   TRY(png_set_tRNS_to_alpha(png));
   TRY(png_set_strip_16(png));
   TRY(png_set_scale_16(png));
   TRY(png_set_strip_alpha(png));
   TRY(png_set_gray_to_rgb(png));
   TRY(png_set_bgr(png));
   TRY(png_set_swap(png));
   TRY(png_set_packing(png));
   TRY(png_set_packswap(png));
   TRY(png_set_swap_alpha(png));
   TRY(png_set_invert_alpha(png));
   TRY(png_set_invert_mono(png));
   printf("  interlace_handling=%d\n", png_set_interlace_handling(png));
   printf("  interlace_handling(NULL)=%d\n", png_set_interlace_handling(NULL));
   TRY(png_set_filler(png, 0xff, PNG_FILLER_AFTER));
   TRY(png_set_filler(png, 0x1234, PNG_FILLER_BEFORE));
   TRY(png_set_filler(png, 0, 99));
   TRY(png_set_add_alpha(png, 0xff, PNG_FILLER_AFTER));
   TRY(png_set_add_alpha(png, 0x80, PNG_FILLER_BEFORE));
   end();
}

static void t_shift_rgbgray(int read)
{
   png_color_8 sb;
   begin("shift/rgb_to_gray", read);
   memset(&sb, 0, sizeof sb);
   sb.red = sb.green = sb.blue = 5;
   sb.gray = 5;
   sb.alpha = 5;
   TRY(png_set_shift(png, &sb));
   TRY(png_set_shift(png, NULL));
   TRY(png_set_shift(NULL, &sb));
   TRY(png_set_rgb_to_gray(png, PNG_ERROR_ACTION_NONE, -1, -1));
   TRY(png_set_rgb_to_gray_fixed(png, PNG_ERROR_ACTION_WARN, 21260, 71520));
   TRY(png_set_rgb_to_gray_fixed(png, 9, 21260, 71520));
   TRY(png_set_rgb_to_gray_fixed(png, PNG_ERROR_ACTION_ERROR, 90000, 90000));
   TRY(png_set_rgb_to_gray_fixed(png, PNG_ERROR_ACTION_NONE, -2, 5));
   TRY(png_set_rgb_to_gray(png, PNG_ERROR_ACTION_NONE, 1e12, 0.5));
   printf("  status=%d\n", png_get_rgb_to_gray_status(png));
   png_set_benign_errors(png, 1);
   TRY(png_set_rgb_to_gray_fixed(png, PNG_ERROR_ACTION_ERROR, 21260, 71520));
   TRY(png_set_rgb_to_gray_fixed(png, PNG_ERROR_ACTION_NONE, 90000, 90000));
   TRY(png_set_rgb_to_gray(png, PNG_ERROR_ACTION_WARN, 0.2126, 0.7152));
   printf("  status=%d\n", png_get_rgb_to_gray_status(png));
   end();
}

static void t_gamma_bg(int read)
{
   png_color_16 bg;
   begin("gamma/background/alpha_mode", read);
   memset(&bg, 0, sizeof bg);
   bg.red = bg.green = bg.blue = 0x8000;
   bg.gray = 0x8000;
   TRY(png_set_gamma(png, 2.2, 0.45455));
   TRY(png_set_gamma(png, 1e12, 0.45455));
   TRY(png_set_gamma(png, 2.2, -1e12));
   TRY(png_set_gamma_fixed(png, PNG_FP_1 * 2, PNG_FP_1 / 2));
   TRY(png_set_gamma_fixed(png, -1, 45455));
   TRY(png_set_gamma_fixed(png, 0, 0));
   TRY(png_set_background(png, &bg, PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0));
   TRY(png_set_background(png, &bg, PNG_BACKGROUND_GAMMA_FILE, 1, 2.0));
   TRY(png_set_background(png, &bg, PNG_BACKGROUND_GAMMA_UNKNOWN, 0, 1.0));
   TRY(png_set_background(png, &bg, PNG_BACKGROUND_GAMMA_UNIQUE, 0, 1e12));
   TRY(png_set_background(png, NULL, PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0));
   TRY(png_set_background_fixed(png, &bg, PNG_BACKGROUND_GAMMA_UNIQUE, 1, 45455));
   TRY(png_set_background_fixed(png, &bg, PNG_BACKGROUND_GAMMA_UNKNOWN, 0, 45455));
   TRY(png_set_background_fixed(png, NULL, PNG_BACKGROUND_GAMMA_SCREEN, 0, 45455));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_PNG, 2.2));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_STANDARD, PNG_DEFAULT_sRGB));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_OPTIMIZED, PNG_GAMMA_LINEAR));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_BROKEN, PNG_GAMMA_MAC_18));
   TRY(png_set_alpha_mode(png, 99, 2.2));
   TRY(png_set_alpha_mode(png, -1, 2.2));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_PNG, 0.0));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_PNG, -2.0));
   TRY(png_set_alpha_mode(png, PNG_ALPHA_PNG, 1e12));
   TRY(png_set_alpha_mode_fixed(png, PNG_ALPHA_STANDARD, 100000));
   TRY(png_set_alpha_mode_fixed(png, PNG_ALPHA_STANDARD, 0));
   TRY(png_set_alpha_mode_fixed(png, 7, 100000));
   TRY(png_set_alpha_mode_fixed(png, PNG_ALPHA_PNG, 1));
   TRY(png_set_alpha_mode_fixed(png, PNG_ALPHA_PNG, 100));
   TRY(png_set_alpha_mode_fixed(png, PNG_ALPHA_PNG, 100000000));
   TRY(png_set_alpha_mode_fixed(png, PNG_ALPHA_PNG, 200000));
   end();
}

static void show_pal(const char *l, png_color *p, int n)
{
   int i;
   printf("  %s:", l);
   for (i = 0; i < n; i++)
      printf(" %02x%02x%02x", p[i].red, p[i].green, p[i].blue);
   printf("\n");
}

static void t_quantize(int read)
{
   png_color pal[6] = {{255, 0, 0}, {250, 5, 0}, {0, 255, 0}, {0, 0, 255}, {5, 5, 250}, {10, 10, 10}};
   png_color work[6];
   png_uint_16 hist[6] = {5, 100, 7, 80, 3, 90};
   begin("quantize", read);
   memcpy(work, pal, sizeof pal);
   TRY(png_set_quantize(png, work, 6, 3, hist, 0));
   show_pal("hist, max 3", work, 6);
   memcpy(work, pal, sizeof pal);
   TRY(png_set_quantize(png, work, 6, 3, NULL, 0));
   show_pal("nohist, max 3", work, 6);
   memcpy(work, pal, sizeof pal);
   TRY(png_set_quantize(png, work, 6, 3, NULL, 1));
   show_pal("full, max 3", work, 6);
   memcpy(work, pal, sizeof pal);
   TRY(png_set_quantize(png, work, 6, 8, hist, 1));
   show_pal("full, max 8", work, 6);
   memcpy(work, pal, sizeof pal);
   TRY(png_set_quantize(png, work, 6, 1, hist, 0));
   show_pal("max 1", work, 6);
   TRY(png_set_quantize(png, NULL, 6, 3, hist, 0));
   TRY(png_set_quantize(png, work, 0, 3, hist, 0));
   TRY(png_set_quantize(png, work, -1, 3, NULL, 0));
   TRY(png_set_quantize(NULL, work, 6, 3, NULL, 0));
   end();
}

static void t_misc(int read)
{
   begin("crc/user transform", read);
   TRY(png_set_crc_action(png, PNG_CRC_DEFAULT, PNG_CRC_DEFAULT));
   TRY(png_set_crc_action(png, PNG_CRC_WARN_USE, PNG_CRC_QUIET_USE));
   TRY(png_set_crc_action(png, PNG_CRC_QUIET_USE, PNG_CRC_WARN_DISCARD));
   TRY(png_set_crc_action(png, PNG_CRC_WARN_DISCARD, PNG_CRC_ERROR_QUIT));
   TRY(png_set_crc_action(png, PNG_CRC_ERROR_QUIT, PNG_CRC_WARN_USE));
   TRY(png_set_crc_action(png, PNG_CRC_NO_CHANGE, PNG_CRC_NO_CHANGE));
   TRY(png_set_crc_action(png, 77, 77));
   png_set_crc_action(NULL, 1, 1);
   TRY(png_set_user_transform_info(png, &dummy_marker, 8, 4));
   printf("  user_transform_ptr same=%d\n", png_get_user_transform_ptr(png) == (png_voidp)&dummy_marker);
   if (read)
      png_set_read_user_transform_fn(png, user_tr);
   else
      png_set_write_user_transform_fn(png, user_tr);
   printf("  interlace_handling=%d\n", png_set_interlace_handling(png));
   end();
}

int main(void)
{
   int r;
   for (r = 0; r < 2; r++)
   {
      t_common(r);
      t_shift_rgbgray(r);
      t_gamma_bg(r);
      t_quantize(r);
      t_misc(r);
   }
   printf("DONE\n");
   return 0;
}
