/* Test-side C reference for the Rust port of libpng's example.c (the annotated usage example).
 *
 * example.c itself is wrapped in `#if 0`: it is a template with undefined variables and mutually exclusive #ifdef
 * alternatives, which cannot be compiled.  This file is that template made concrete, function by function, with the
 * alternatives selected at run time (see the driver main() at the end); every libpng call, in the order and with the
 * arguments of example.c.  The `simple` main of example.c (lines 46-113) is compiled unchanged by the test from the
 * original file instead.
 *
 * Driver command lines (the Rust `example` binary implements the same ones):
 *   --check FILE
 *   --read METHOD XFORMS SIG IN OUT           METHOD: hilevel | entire | single | rect | sparkle  (rect/sparkle read 3 rows at a time)
 *   --prog CHUNK XFORMS IN OUT
 *   --write W H COLOR DEPTH INTERLACE METHOD XFORMS OUT   METHOD: hilevel | entire | rows1 | rows3
 */
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <png.h>

#define OK 0
#define ERROR 1
#define PNG_BYTES_TO_CHECK 4

static int
has(const char *xf, char c)
{
   return strchr(xf, c) != NULL;
}

/* ---- check_if_png ---- */
static int
check_if_png(const char *file_name, FILE **fp)
{
   unsigned char buf[PNG_BYTES_TO_CHECK];

   if ((*fp = fopen(file_name, "rb")) == NULL)
      return 0;

   if (fread(buf, 1, PNG_BYTES_TO_CHECK, *fp) != PNG_BYTES_TO_CHECK)
      return 0;

   return png_sig_cmp(buf, 0, PNG_BYTES_TO_CHECK) == 0;
}

/* ---- the read side ---- */

struct image
{
   png_uint_32 width, height;
   int bit_depth, color_type, interlace_type, channels;
   png_size_t rowbytes;
   png_uint_32 valid;
   png_bytep *rows;
};

static void
apply_transforms(png_structp png_ptr, png_infop info_ptr, const char *xf,
    int color_type, int bit_depth)
{
   if (has(xf, 's'))
      png_set_scale_16(png_ptr);
   if (has(xf, 'S'))
      png_set_strip_16(png_ptr);

   if (has(xf, 'a'))
      png_set_strip_alpha(png_ptr);

   if (has(xf, 'p'))
      png_set_packing(png_ptr);

   if (has(xf, 'w'))
      png_set_packswap(png_ptr);

   if (has(xf, 'P') && color_type == PNG_COLOR_TYPE_PALETTE)
      png_set_palette_to_rgb(png_ptr);

   if (has(xf, 'g') && color_type == PNG_COLOR_TYPE_GRAY && bit_depth < 8)
      png_set_expand_gray_1_2_4_to_8(png_ptr);

   if (has(xf, 't') && png_get_valid(png_ptr, info_ptr, PNG_INFO_tRNS) != 0)
      png_set_tRNS_to_alpha(png_ptr);

   if (has(xf, 'b'))
   {
      png_color_16 my_background, *image_background;

      memset(&my_background, 0, sizeof my_background);
      my_background.red = 200;
      my_background.green = 100;
      my_background.blue = 50;
      my_background.gray = 120;

      if (png_get_bKGD(png_ptr, info_ptr, &image_background) != 0)
         png_set_background(png_ptr, image_background,
             PNG_BACKGROUND_GAMMA_FILE, 1, 1.0);
      else
         png_set_background(png_ptr, &my_background,
             PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0);
   }

   if (has(xf, 'G'))
   {
      double screen_gamma = 2.2;
      int intent;

      if (png_get_sRGB(png_ptr, info_ptr, &intent) != 0)
         png_set_gamma(png_ptr, screen_gamma, PNG_DEFAULT_sRGB);
      else
      {
         double image_gamma;
         if (png_get_gAMA(png_ptr, info_ptr, &image_gamma) != 0)
            png_set_gamma(png_ptr, screen_gamma, image_gamma);
         else
            png_set_gamma(png_ptr, screen_gamma, 0.45455);
      }
   }

   if (has(xf, 'q') && (color_type & PNG_COLOR_MASK_COLOR) != 0)
   {
      int num_palette;
      png_colorp palette;

      if (png_get_PLTE(png_ptr, info_ptr, &palette, &num_palette) != 0)
      {
         /* DEVIATION from the template: quantize a copy of the palette (the Rust API takes a slice it may
          * modify; passing the file's own palette would alias png_struct's). */
         png_color copy[PNG_MAX_PALETTE_LENGTH];
         png_uint_16p histogram = NULL;
         memset(copy, 0, sizeof copy);
         memcpy(copy, palette, num_palette * sizeof(png_color));
         png_get_hIST(png_ptr, info_ptr, &histogram);
         png_set_quantize(png_ptr, copy, num_palette, 32, histogram, 0);
      }
   }

   if (has(xf, 'i'))
      png_set_invert_mono(png_ptr);

   if (has(xf, 'h') && png_get_valid(png_ptr, info_ptr, PNG_INFO_sBIT) != 0)
   {
      png_color_8p sig_bit_p;
      png_get_sBIT(png_ptr, info_ptr, &sig_bit_p);
      png_set_shift(png_ptr, sig_bit_p);
   }

   if (has(xf, 'r') && (color_type & PNG_COLOR_MASK_COLOR) != 0)
      png_set_bgr(png_ptr);

   if (has(xf, 'A'))
      png_set_swap_alpha(png_ptr);

   if (has(xf, 'W'))
      png_set_swap(png_ptr);

   if (has(xf, 'f'))
      png_set_filler(png_ptr, 0xffff, PNG_FILLER_AFTER);
}

static int
hilevel_transforms(const char *xf)
{
   int t = PNG_TRANSFORM_IDENTITY;
   if (has(xf, 's')) t |= PNG_TRANSFORM_SCALE_16;
   if (has(xf, 'S')) t |= PNG_TRANSFORM_STRIP_16;
   if (has(xf, 'a')) t |= PNG_TRANSFORM_STRIP_ALPHA;
   if (has(xf, 'p')) t |= PNG_TRANSFORM_PACKING;
   if (has(xf, 'w')) t |= PNG_TRANSFORM_PACKSWAP;
   if (has(xf, 'P') || has(xf, 'g') || has(xf, 't')) t |= PNG_TRANSFORM_EXPAND;
   if (has(xf, 'i')) t |= PNG_TRANSFORM_INVERT_MONO;
   if (has(xf, 'h')) t |= PNG_TRANSFORM_SHIFT;
   if (has(xf, 'r')) t |= PNG_TRANSFORM_BGR;
   if (has(xf, 'A')) t |= PNG_TRANSFORM_SWAP_ALPHA;
   if (has(xf, 'W')) t |= PNG_TRANSFORM_SWAP_ENDIAN;
   return t;
}

/* read_png, prototype 2 (the file is already open, `sig_read` bytes consumed); `method`/`xf` select the
 * alternatives of the template.  Returns OK/ERROR and fills `out`. */
static int
read_png(FILE *fp, int sig_read, const char *method, const char *xf,
    struct image *out)
{
   png_structp png_ptr;
   png_infop info_ptr;
   png_uint_32 width, height;
   int bit_depth, color_type, interlace_type;
   int number_passes = 1, pass;
   png_uint_32 row, y;
   png_bytep *row_pointers = NULL;
   int hilevel = strcmp(method, "hilevel") == 0;

   memset(out, 0, sizeof *out);

   png_ptr = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   if (png_ptr == NULL)
   {
      fclose(fp);
      return ERROR;
   }

   info_ptr = png_create_info_struct(png_ptr);
   if (info_ptr == NULL)
   {
      fclose(fp);
      png_destroy_read_struct(&png_ptr, NULL, NULL);
      return ERROR;
   }

   if (setjmp(png_jmpbuf(png_ptr)))
   {
      png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
      fclose(fp);
      return ERROR;
   }

   png_init_io(png_ptr, fp);
   png_set_sig_bytes(png_ptr, sig_read);

   if (hilevel)
   {
      png_read_png(png_ptr, info_ptr, hilevel_transforms(xf), NULL);
      row_pointers = png_get_rows(png_ptr, info_ptr);
   }
   else
   {
      png_read_info(png_ptr, info_ptr);
      png_get_IHDR(png_ptr, info_ptr, &width, &height, &bit_depth,
          &color_type, &interlace_type, NULL, NULL);

      apply_transforms(png_ptr, info_ptr, xf, color_type, bit_depth);

      number_passes = png_set_interlace_handling(png_ptr);

      png_read_update_info(png_ptr, info_ptr);

      /* png_malloc'ed (zeroed here so that the "rectangle"/"sparkle" effects are deterministic) */
      row_pointers = png_malloc(png_ptr, height * sizeof(png_bytep));
      for (row = 0; row < height; row++)
         row_pointers[row] = NULL;
      for (row = 0; row < height; row++)
      {
         row_pointers[row] = png_calloc(png_ptr,
             png_get_rowbytes(png_ptr, info_ptr));
      }

      if (strcmp(method, "entire") == 0)
         png_read_image(png_ptr, row_pointers);
      else
      {
         for (pass = 0; pass < number_passes; pass++)
         {
            if (strcmp(method, "single") == 0)
            {
               for (y = 0; y < height; y++)
                  png_read_rows(png_ptr, &row_pointers[y], NULL, 1);
            }
            else
            {
               const png_uint_32 number_of_rows = 3;
               for (y = 0; y < height; y += number_of_rows)
               {
                  png_uint_32 n = height - y < number_of_rows ?
                      height - y : number_of_rows;
                  if (strcmp(method, "sparkle") == 0)
                     png_read_rows(png_ptr, &row_pointers[y], NULL, n);
                  else
                     png_read_rows(png_ptr, NULL, &row_pointers[y], n);
               }
            }
         }
      }

      png_read_end(png_ptr, info_ptr);
   }

   /* capture */
   out->width = png_get_image_width(png_ptr, info_ptr);
   out->height = png_get_image_height(png_ptr, info_ptr);
   out->bit_depth = png_get_bit_depth(png_ptr, info_ptr);
   out->color_type = png_get_color_type(png_ptr, info_ptr);
   out->interlace_type = png_get_interlace_type(png_ptr, info_ptr);
   out->channels = png_get_channels(png_ptr, info_ptr);
   out->rowbytes = png_get_rowbytes(png_ptr, info_ptr);
   out->valid = png_get_valid(png_ptr, info_ptr, 0xffffffffU);
   {
      png_uint_32 r;
      out->rows = malloc(out->height * sizeof(png_bytep));
      for (r = 0; r < out->height; r++)
      {
         out->rows[r] = malloc(out->rowbytes + 1);
         memcpy(out->rows[r], row_pointers[r], out->rowbytes);
      }
   }

   png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
   fclose(fp);
   return OK;
}

/* read_png, prototype 1 (we open the file) */
static int
read_png_file(const char *file_name, const char *method, const char *xf,
    struct image *out)
{
   FILE *fp;
   if ((fp = fopen(file_name, "rb")) == NULL)
      return ERROR;
   return read_png(fp, 0, method, xf, out);
}

static int
dump_image(const struct image *im, const char *outname)
{
   FILE *f = fopen(outname, "wb");
   png_uint_32 r;
   if (f == NULL)
      return ERROR;
   fprintf(f, "%lu %lu %d %d %d %d %lu valid=%lu\n", (unsigned long)im->width,
       (unsigned long)im->height, im->bit_depth, im->color_type,
       im->interlace_type, im->channels, (unsigned long)im->rowbytes,
       (unsigned long)im->valid);
   for (r = 0; r < im->height; r++)
      fwrite(im->rows[r], 1, im->rowbytes, f);
   fclose(f);
   return OK;
}

/* ---- the progressive reader ---- */

static struct
{
   png_bytep *rows;
   png_uint_32 height;
   png_size_t rowbytes;
   const char *xf;
   int finished;
} stream_data;

static void
info_callback(png_structp png_ptr, png_infop info)
{
   png_uint_32 width, height;
   int bit_depth, color_type, interlace_type, row;

   png_get_IHDR(png_ptr, info, &width, &height, &bit_depth, &color_type,
       &interlace_type, NULL, NULL);
   apply_transforms(png_ptr, info, stream_data.xf, color_type, bit_depth);
   (void)png_set_interlace_handling(png_ptr);
   png_read_update_info(png_ptr, info);

   stream_data.height = height;
   stream_data.rowbytes = png_get_rowbytes(png_ptr, info);
   stream_data.rows = malloc(height * sizeof(png_bytep));
   for (row = 0; row < (int)height; row++)
      stream_data.rows[row] = calloc(1, stream_data.rowbytes + 1);
}

static void
row_callback(png_structp png_ptr, png_bytep new_row, png_uint_32 row_num,
    int pass)
{
   png_bytep old_row = stream_data.rows[row_num];
   (void)pass;
   png_progressive_combine_row(png_ptr, old_row, new_row);
}

static void
end_callback(png_structp png_ptr, png_infop info)
{
   (void)png_ptr;
   (void)info;
   stream_data.finished = 1;
}

static int
initialize_png_reader(png_structp *png_ptr, png_infop *info_ptr)
{
   *png_ptr = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   if (*png_ptr == NULL)
   {
      *info_ptr = NULL;
      return ERROR;
   }

   *info_ptr = png_create_info_struct(*png_ptr);
   if (*info_ptr == NULL)
   {
      png_destroy_read_struct(png_ptr, info_ptr, NULL);
      return ERROR;
   }

   if (setjmp(png_jmpbuf((*png_ptr))))
   {
      png_destroy_read_struct(png_ptr, info_ptr, NULL);
      return ERROR;
   }

   png_set_progressive_read_fn(*png_ptr, (void *)&stream_data,
       info_callback, row_callback, end_callback);

   return OK;
}

static int
process_data(png_structp *png_ptr, png_infop *info_ptr, png_bytep buffer,
    png_uint_32 length)
{
   if (setjmp(png_jmpbuf((*png_ptr))))
   {
      png_destroy_read_struct(png_ptr, info_ptr, NULL);
      return ERROR;
   }

   png_process_data(*png_ptr, *info_ptr, buffer, length);
   return OK;
}

/* ---- write_png ---- */

static int
write_png(const char *file_name, png_uint_32 width, png_uint_32 height,
    int bit_depth, int color_type, int interlacing, const char *method,
    const char *xf)
{
   FILE *fp;
   png_structp png_ptr;
   png_infop info_ptr;
   png_colorp palette = NULL;
   png_color_8 sig_bit;
   int number_passes = 1, pass;
   png_uint_32 k, y;
   png_size_t stride = (png_size_t)width * 8 + 16;
   png_bytep image = NULL;
   png_bytep *row_pointers = NULL;
   int hilevel = strcmp(method, "hilevel") == 0;

   fp = fopen(file_name, "wb");
   if (fp == NULL)
      return ERROR;

   png_ptr = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   if (png_ptr == NULL)
   {
      fclose(fp);
      return ERROR;
   }

   info_ptr = png_create_info_struct(png_ptr);
   if (info_ptr == NULL)
   {
      fclose(fp);
      png_destroy_write_struct(&png_ptr, NULL);
      return ERROR;
   }

   if (setjmp(png_jmpbuf(png_ptr)))
   {
      fclose(fp);
      png_destroy_write_struct(&png_ptr, &info_ptr);
      free(image);
      free(row_pointers);
      return ERROR;
   }

   png_init_io(png_ptr, fp);

   /* the pixel data (before any error can be raised below, as in the template) */
   if (height > PNG_SIZE_MAX / (stride > 0 ? stride : 1))
      png_error(png_ptr, "Image data buffer would be too large");
   image = malloc(stride * height + 1);
   row_pointers = malloc(height * sizeof(png_bytep) + 1);
   if (height > PNG_UINT_32_MAX / (sizeof (png_bytep)))
      png_error(png_ptr, "Image is too tall to process in memory");
   for (k = 0; k < height; k++)
   {
      png_size_t j;
      row_pointers[k] = image + k * stride;
      for (j = 0; j < stride; j++)
         row_pointers[k][j] = (png_byte)((k * 131 + j * 17 + 7) & 0xff);
   }

   png_set_IHDR(png_ptr, info_ptr, width, height, bit_depth, color_type,
       interlacing ? PNG_INTERLACE_ADAM7 : PNG_INTERLACE_NONE,
       PNG_COMPRESSION_TYPE_BASE, PNG_FILTER_TYPE_BASE);

   if (color_type == PNG_COLOR_TYPE_PALETTE)
   {
      int i, n = 1 << (bit_depth < 8 ? bit_depth : 8);
      palette = (png_colorp)png_malloc(png_ptr,
          PNG_MAX_PALETTE_LENGTH * (sizeof (png_color)));
      memset(palette, 0, PNG_MAX_PALETTE_LENGTH * (sizeof (png_color)));
      for (i = 0; i < n; i++)
      {
         palette[i].red = (png_byte)(i * 3);
         palette[i].green = (png_byte)(i * 5);
         palette[i].blue = (png_byte)(i * 7);
      }
      png_set_PLTE(png_ptr, info_ptr, palette, n);
   }

   {
      int d = bit_depth > 1 ? bit_depth - 1 : 1;
      memset(&sig_bit, 0, sizeof sig_bit);
      if (color_type == PNG_COLOR_TYPE_PALETTE)
      {
         int pd = (bit_depth < 8 ? bit_depth : 8);
         d = pd > 1 ? pd - 1 : 1;
      }
      if ((color_type & PNG_COLOR_MASK_COLOR) != 0)
      {
         sig_bit.red = (png_byte)d;
         sig_bit.green = (png_byte)d;
         sig_bit.blue = (png_byte)d;
      }
      else
         sig_bit.gray = (png_byte)d;
      if ((color_type & PNG_COLOR_MASK_ALPHA) != 0)
         sig_bit.alpha = (png_byte)d;
      png_set_sBIT(png_ptr, info_ptr, &sig_bit);
   }

   png_set_gAMA(png_ptr, info_ptr, 0.45455);

   {
      png_text text_ptr[3];
      char key0[] = "Title";
      char text0[] = "Mona Lisa";
      char key1[] = "Author";
      char text1[] = "Leonardo DaVinci";
      char key2[] = "Description";
      char text2[] = "<long text>";
      memset(text_ptr, 0, sizeof text_ptr);
      text_ptr[0].key = key0;
      text_ptr[0].text = text0;
      text_ptr[0].compression = PNG_TEXT_COMPRESSION_NONE;
      text_ptr[0].itxt_length = 0;
      text_ptr[0].lang = NULL;
      text_ptr[0].lang_key = NULL;
      text_ptr[1].key = key1;
      text_ptr[1].text = text1;
      text_ptr[1].compression = PNG_TEXT_COMPRESSION_NONE;
      text_ptr[1].itxt_length = 0;
      text_ptr[1].lang = NULL;
      text_ptr[1].lang_key = NULL;
      text_ptr[2].key = key2;
      text_ptr[2].text = text2;
      text_ptr[2].compression = PNG_TEXT_COMPRESSION_zTXt;
      text_ptr[2].itxt_length = 0;
      text_ptr[2].lang = NULL;
      text_ptr[2].lang_key = NULL;
      png_set_text(png_ptr, info_ptr, text_ptr, 3);
   }

   if (hilevel)
   {
      int t = PNG_TRANSFORM_IDENTITY;
      if (has(xf, 'i')) t |= PNG_TRANSFORM_INVERT_MONO;
      if (has(xf, 'h')) t |= PNG_TRANSFORM_SHIFT;
      if (has(xf, 'p')) t |= PNG_TRANSFORM_PACKING;
      if (has(xf, 'A')) t |= PNG_TRANSFORM_SWAP_ALPHA;
      if (has(xf, 'f')) t |= PNG_TRANSFORM_STRIP_FILLER_BEFORE;
      if (has(xf, 'r')) t |= PNG_TRANSFORM_BGR;
      if (has(xf, 'W')) t |= PNG_TRANSFORM_SWAP_ENDIAN;
      if (has(xf, 'w')) t |= PNG_TRANSFORM_PACKSWAP;
      png_set_rows(png_ptr, info_ptr, row_pointers);
      png_write_png(png_ptr, info_ptr, t, NULL);
   }
   else
   {
      png_write_info(png_ptr, info_ptr);

      if (has(xf, 'i'))
         png_set_invert_mono(png_ptr);
      if (has(xf, 'h'))
         png_set_shift(png_ptr, &sig_bit);
      if (has(xf, 'p'))
         png_set_packing(png_ptr);
      if (has(xf, 'A'))
         png_set_swap_alpha(png_ptr);
      if (has(xf, 'f'))
         png_set_filler(png_ptr, 0, PNG_FILLER_BEFORE);
      if (has(xf, 'r'))
         png_set_bgr(png_ptr);
      if (has(xf, 'W'))
         png_set_swap(png_ptr);
      if (has(xf, 'w'))
         png_set_packswap(png_ptr);

      if (interlacing != 0)
         number_passes = png_set_interlace_handling(png_ptr);
      else
         number_passes = 1;

      if (strcmp(method, "entire") == 0)
         png_write_image(png_ptr, row_pointers);
      else
      {
         for (pass = 0; pass < number_passes; pass++)
         {
            if (strcmp(method, "rows1") == 0)
            {
               for (y = 0; y < height; y++)
                  png_write_rows(png_ptr, &row_pointers[y], 1);
            }
            else
            {
               for (y = 0; y < height; y += 3)
               {
                  png_uint_32 n = height - y < 3 ? height - y : 3;
                  png_write_rows(png_ptr, &row_pointers[y], n);
               }
            }
         }
      }

      png_write_end(png_ptr, info_ptr);
   }

   png_free(png_ptr, palette);
   palette = NULL;

   png_destroy_write_struct(&png_ptr, &info_ptr);
   free(image);
   free(row_pointers);
   fclose(fp);
   return OK;
}

/* ---- driver ---- */

int
main(int argc, char **argv)
{
   if (argc == 3 && strcmp(argv[1], "--check") == 0)
   {
      FILE *fp = NULL;
      int r = check_if_png(argv[2], &fp);
      printf("%s\n", r ? "PNG" : "not PNG");
      if (fp != NULL)
         fclose(fp);
      return 0;
   }

   if (argc == 7 && strcmp(argv[1], "--read") == 0)
   {
      struct image im;
      int sig = atoi(argv[4]);
      FILE *fp = fopen(argv[5], "rb");
      int r;
      if (fp == NULL)
      {
         fprintf(stderr, "cannot open %s\n", argv[5]);
         return 3;
      }
      if (sig > 0)
      {
         unsigned char buf[PNG_BYTES_TO_CHECK];
         if (sig > PNG_BYTES_TO_CHECK || fread(buf, 1, sig, fp) != (size_t)sig)
            return 3;
      }
      r = read_png(fp, sig, argv[2], argv[3], &im);
      if (r != OK)
         return 1;
      return dump_image(&im, argv[6]) == OK ? 0 : 3;
   }

   if (argc == 6 && strcmp(argv[1], "--readfile") == 0)
   {
      struct image im;
      if (read_png_file(argv[4], argv[2], argv[3], &im) != OK)
         return 1;
      return dump_image(&im, argv[5]) == OK ? 0 : 3;
   }

   if (argc == 6 && strcmp(argv[1], "--prog") == 0)
   {
      png_structp png_ptr;
      png_infop info_ptr;
      FILE *f = fopen(argv[4], "rb");
      unsigned char *data;
      long len, pos = 0;
      long chunk = atol(argv[2]);
      struct image im;
      png_uint_32 r;

      if (f == NULL || chunk <= 0)
         return 3;
      fseek(f, 0, SEEK_END);
      len = ftell(f);
      fseek(f, 0, SEEK_SET);
      data = malloc(len + 1);
      if (fread(data, 1, len, f) != (size_t)len)
         return 3;
      fclose(f);

      memset(&stream_data, 0, sizeof stream_data);
      stream_data.xf = argv[3];
      if (initialize_png_reader(&png_ptr, &info_ptr) != OK)
         return 1;
      while (pos < len)
      {
         long n = len - pos < chunk ? len - pos : chunk;
         if (process_data(&png_ptr, &info_ptr, data + pos, (png_uint_32)n) != OK)
            return 1;
         pos += n;
      }
      memset(&im, 0, sizeof im);
      im.width = png_get_image_width(png_ptr, info_ptr);
      im.height = png_get_image_height(png_ptr, info_ptr);
      im.bit_depth = png_get_bit_depth(png_ptr, info_ptr);
      im.color_type = png_get_color_type(png_ptr, info_ptr);
      im.interlace_type = png_get_interlace_type(png_ptr, info_ptr);
      im.channels = png_get_channels(png_ptr, info_ptr);
      im.rowbytes = png_get_rowbytes(png_ptr, info_ptr);
      im.valid = png_get_valid(png_ptr, info_ptr, 0xffffffffU) |
          (stream_data.finished ? 0x80000000U : 0);
      im.rows = stream_data.rows;
      if (im.rows == NULL)
      {
         im.height = 0;
         im.rows = malloc(1);
      }
      else
         for (r = 0; r < im.height; r++)
            ;
      png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
      return dump_image(&im, argv[5]) == OK ? 0 : 3;
   }

   if (argc == 10 && strcmp(argv[1], "--write") == 0)
   {
      return write_png(argv[9], (png_uint_32)strtoul(argv[2], NULL, 10),
          (png_uint_32)strtoul(argv[3], NULL, 10), atoi(argv[5]),
          atoi(argv[4]), atoi(argv[6]), argv[7], argv[8]) == OK ? 0 : 1;
   }

   fprintf(stderr, "example_template: bad command line\n");
   return 2;
}
