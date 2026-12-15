/* Test-side C counterpart of the Rust pngminim_{decoder,encoder,preader} smoke programs.
 *
 * Each program uses only the libpng API subset that the corresponding contrib/pngminim/<dir>/pngusr.dfa enables, so the
 * same source links against the real minimal libraries built from the pngminim makefiles and against the full oracle
 * libpng.  Select the program with -DPROG_DECODER, -DPROG_ENCODER or -DPROG_PREADER.
 */
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <png.h>

#ifdef PROG_DECODER
int
main(int argc, char **argv)
{
   png_structp png_ptr;
   png_infop info_ptr;
   FILE *fp;
   png_uint_32 width, height, row;
   int passes, pass, bit_depth, color_type, interlace_type;
   png_bytep *rows = NULL;
   png_size_t rowbytes;
   FILE *out;

   if (argc != 3)
      return 2;

   fp = fopen(argv[1], "rb");
   if (fp == NULL)
      return 1;
   png_ptr = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   if (png_ptr == NULL)
      return 1;
   info_ptr = png_create_info_struct(png_ptr);
   if (info_ptr == NULL)
   {
      png_destroy_read_struct(&png_ptr, NULL, NULL);
      return 1;
   }
   if (setjmp(png_jmpbuf(png_ptr)))
   {
      png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
      fclose(fp);
      return 1;
   }
   png_init_io(png_ptr, fp);
   png_read_info(png_ptr, info_ptr);
   png_set_expand(png_ptr);
   png_set_strip_16(png_ptr);
   passes = png_set_interlace_handling(png_ptr);
   png_read_update_info(png_ptr, info_ptr);
   png_get_IHDR(png_ptr, info_ptr, &width, &height, &bit_depth, &color_type,
       &interlace_type, NULL, NULL);
   rowbytes = png_get_rowbytes(png_ptr, info_ptr);
   rows = png_malloc(png_ptr, height * sizeof(png_bytep) + 1);
   for (row = 0; row < height; row++)
      rows[row] = png_calloc(png_ptr, rowbytes);
   for (pass = 0; pass < passes; pass++)
      png_read_rows(png_ptr, rows, NULL, height);
   png_read_end(png_ptr, info_ptr);

   out = fopen(argv[2], "wb");
   fprintf(out, "%lu %lu %d %d %d %d %lu valid=%lu\n", (unsigned long)width,
       (unsigned long)height, bit_depth, color_type, interlace_type,
       png_get_channels(png_ptr, info_ptr), (unsigned long)rowbytes,
       (unsigned long)(png_get_valid(png_ptr, info_ptr, 0xffffffffU) &
           (PNG_INFO_PLTE | PNG_INFO_IDAT)));
   for (row = 0; row < height; row++)
      fwrite(rows[row], 1, rowbytes, out);
   fclose(out);
   png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
   fclose(fp);
   return 0;
}
#endif

#ifdef PROG_ENCODER
int
main(int argc, char **argv)
{
   png_structp png_ptr;
   png_infop info_ptr;
   FILE *fp;
   png_uint_32 width, height, k;
   int color_type, bit_depth;
   const char *xf;
   png_size_t stride, j;
   png_bytep row = NULL;

   if (argc != 7)
      return 2;
   width = (png_uint_32)strtoul(argv[1], NULL, 10);
   height = (png_uint_32)strtoul(argv[2], NULL, 10);
   color_type = atoi(argv[3]);
   bit_depth = atoi(argv[4]);
   xf = argv[5];
   stride = (png_size_t)width * 8 + 16;

   fp = fopen(argv[6], "wb");
   if (fp == NULL)
      return 1;
   png_ptr = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   if (png_ptr == NULL)
      return 1;
   info_ptr = png_create_info_struct(png_ptr);
   if (info_ptr == NULL)
   {
      png_destroy_write_struct(&png_ptr, NULL);
      return 1;
   }
   if (setjmp(png_jmpbuf(png_ptr)))
   {
      png_destroy_write_struct(&png_ptr, &info_ptr);
      fclose(fp);
      free(row);
      return 1;
   }
   png_init_io(png_ptr, fp);
   png_set_IHDR(png_ptr, info_ptr, width, height, bit_depth, color_type,
       PNG_INTERLACE_NONE, PNG_COMPRESSION_TYPE_BASE, PNG_FILTER_TYPE_BASE);
   if (color_type == PNG_COLOR_TYPE_PALETTE)
   {
      png_color palette[PNG_MAX_PALETTE_LENGTH];
      int i, n = 1 << (bit_depth < 8 ? bit_depth : 8);
      memset(palette, 0, sizeof palette);
      for (i = 0; i < n; i++)
      {
         palette[i].red = (png_byte)(i * 3);
         palette[i].green = (png_byte)(i * 5);
         palette[i].blue = (png_byte)(i * 7);
      }
      png_set_PLTE(png_ptr, info_ptr, palette, n);
   }
   png_write_info(png_ptr, info_ptr);
#ifdef PNG_WRITE_FILTER_SUPPORTED
   /* the minimal library has no row filtering (WRITE_FILTER is off): every row is filter type none */
   png_set_filter(png_ptr, PNG_FILTER_TYPE_BASE, PNG_FILTER_NONE);
   /* ...but png_write_IHDR still leaves do_filter at PNG_ALL_FILTERS for 8/16-bit non-palette images, which selects
    * the Z_FILTERED zlib strategy */
   if (color_type != PNG_COLOR_TYPE_PALETTE && bit_depth >= 8)
      png_set_compression_strategy(png_ptr, 1);
#endif
   if (strchr(xf, 'i') != NULL)
      png_set_invert_mono(png_ptr);
   if (strchr(xf, 'p') != NULL)
      png_set_packing(png_ptr);
   row = malloc(stride + 1);
   for (k = 0; k < height; k++)
   {
      for (j = 0; j < stride; j++)
         row[j] = (png_byte)((k * 131 + j * 17 + 7) & 0xff);
      png_write_row(png_ptr, row);
   }
   png_write_end(png_ptr, info_ptr);
   png_destroy_write_struct(&png_ptr, &info_ptr);
   free(row);
   fclose(fp);
   return 0;
}
#endif

#ifdef PROG_PREADER
static struct
{
   png_bytep *rows;
   png_uint_32 height;
   png_size_t rowbytes;
   int finished;
   int have_bg;
   int bg_red, bg_green, bg_blue;
   unsigned long iw;
   int bd, ct, il;
} st;

static void
info_callback(png_structp png_ptr, png_infop info_ptr)
{
   png_uint_32 width, height;
   int bit_depth, color_type, interlace_type;
   png_color_16p pBackground;
   double gamma;
   png_uint_32 r;

   png_get_IHDR(png_ptr, info_ptr, &width, &height, &bit_depth, &color_type,
       &interlace_type, NULL, NULL);

   if (png_get_bKGD(png_ptr, info_ptr, &pBackground))
   {
      st.have_bg = 1;
      if (bit_depth == 16)
      {
         st.bg_red = pBackground->red >> 8;
         st.bg_green = pBackground->green >> 8;
         st.bg_blue = pBackground->blue >> 8;
      }
      else if (color_type == PNG_COLOR_TYPE_GRAY && bit_depth < 8)
      {
         if (bit_depth == 1)
            st.bg_red = st.bg_green = st.bg_blue = pBackground->gray ? 255 : 0;
         else if (bit_depth == 2)
            st.bg_red = st.bg_green = st.bg_blue = (255 / 3) * pBackground->gray;
         else
            st.bg_red = st.bg_green = st.bg_blue = (255 / 15) * pBackground->gray;
      }
      else
      {
         st.bg_red = (unsigned char)pBackground->red;
         st.bg_green = (unsigned char)pBackground->green;
         st.bg_blue = (unsigned char)pBackground->blue;
      }
   }

   if (color_type == PNG_COLOR_TYPE_PALETTE)
      png_set_expand(png_ptr);
   if (color_type == PNG_COLOR_TYPE_GRAY && bit_depth < 8)
      png_set_expand(png_ptr);
   if (png_get_valid(png_ptr, info_ptr, PNG_INFO_tRNS))
      png_set_expand(png_ptr);
   if (bit_depth == 16)
      png_set_strip_16(png_ptr);
   if (color_type == PNG_COLOR_TYPE_GRAY ||
       color_type == PNG_COLOR_TYPE_GRAY_ALPHA)
      png_set_gray_to_rgb(png_ptr);

   /* READ_gAMA is not enabled by the preader dfa: the file gamma is not available, use the default */
   gamma = 0.45455;
#ifdef PNG_FLOATING_POINT_SUPPORTED
   png_set_gamma(png_ptr, 2.2, gamma);
#else
   /* the preader dfa has FLOATING_ARITHMETIC but not FLOATING_POINT: only the fixed point API exists */
   png_set_gamma_fixed(png_ptr, 220000, 45455);
#endif

   (void)png_set_interlace_handling(png_ptr);
   png_read_update_info(png_ptr, info_ptr);

   /* the header values after the transforms, as png_read_update_info has left them */
   png_get_IHDR(png_ptr, info_ptr, &width, &height, &bit_depth, &color_type,
       &interlace_type, NULL, NULL);
   st.iw = width; st.bd = bit_depth; st.ct = color_type; st.il = interlace_type;

   st.height = height;
   st.rowbytes = png_get_rowbytes(png_ptr, info_ptr);
   st.rows = malloc(height * sizeof(png_bytep) + 1);
   for (r = 0; r < height; r++)
      st.rows[r] = calloc(1, st.rowbytes + 1);
}

static void
row_callback(png_structp png_ptr, png_bytep new_row, png_uint_32 row_num,
    int pass)
{
   (void)pass;
   png_progressive_combine_row(png_ptr, st.rows[row_num], new_row);
}

static void
end_callback(png_structp png_ptr, png_infop info_ptr)
{
   (void)png_ptr;
   (void)info_ptr;
   st.finished = 1;
}

int
main(int argc, char **argv)
{
   png_structp png_ptr;
   png_infop info_ptr;
   FILE *f, *out;
   unsigned char *data;
   long len, pos = 0, chunk;
   png_uint_32 row;

   if (argc != 4)
      return 2;
   chunk = atol(argv[1]);
   f = fopen(argv[2], "rb");
   if (f == NULL || chunk <= 0)
      return 3;
   fseek(f, 0, SEEK_END);
   len = ftell(f);
   fseek(f, 0, SEEK_SET);
   data = malloc(len + 1);
   if (fread(data, 1, len, f) != (size_t)len)
      return 3;
   fclose(f);

   png_ptr = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
   if (png_ptr == NULL)
      return 1;
   info_ptr = png_create_info_struct(png_ptr);
   if (info_ptr == NULL)
   {
      png_destroy_read_struct(&png_ptr, NULL, NULL);
      return 1;
   }
   if (setjmp(png_jmpbuf(png_ptr)))
   {
      png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
      return 1;
   }
#ifdef PNG_BENIGN_READ_ERRORS_SUPPORTED
   png_set_benign_errors(png_ptr, 0); /* benign errors are plain errors in the minimal library */
#endif
   png_set_progressive_read_fn(png_ptr, NULL, info_callback, row_callback,
       end_callback);
   while (pos < len)
   {
      long n = len - pos < chunk ? len - pos : chunk;
      png_process_data(png_ptr, info_ptr, data + pos, (png_size_t)n);
      pos += n;
   }

   out = fopen(argv[3], "wb");
   if (st.have_bg)
      fprintf(out, "bg=%d %d %d\n", st.bg_red, st.bg_green, st.bg_blue);
   else
      fprintf(out, "bg=none\n");
   if (st.rows == NULL)
      st.height = 0;
   fprintf(out, "%lu %lu %d %d %d %d %lu valid=%lu\n",
       st.iw, (unsigned long)st.height, st.bd, st.ct, st.il,
       png_get_channels(png_ptr, info_ptr),
       (unsigned long)png_get_rowbytes(png_ptr, info_ptr),
       (unsigned long)((png_get_valid(png_ptr, info_ptr, 0xffffffffU) &
           (PNG_INFO_PLTE | PNG_INFO_IDAT | PNG_INFO_bKGD)) |
           (st.finished ? 0x80000000U : 0)));
   /* NOTE: the first number printed above is the image width; for a file that failed before the header it is 0. */
   for (row = 0; row < st.height; row++)
      fwrite(st.rows[row], 1, png_get_rowbytes(png_ptr, info_ptr), out);
   fclose(out);
   png_destroy_read_struct(&png_ptr, &info_ptr, NULL);
   return 0;
}
#endif
