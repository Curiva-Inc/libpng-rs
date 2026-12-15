/* Differential harness for the chunk side of pngrutil.c (rs-libpng tests/rutil_diff.rs).
 *
 * Reads each PNG given on the command line through the *internal* chunk machinery of the C original
 * (png_read_sig / png_read_chunk_header / png_handle_chunk / png_handle_unknown / png_crc_finish, driven like
 * png_read_info + png_read_end but without decoding any image data) and prints every png_info / png_struct field the
 * chunk handlers can touch, plus every warning and error, as text.  The Rust test drives the port the same way and
 * prints the same text.
 *
 * usage: rutil_dump [--strict] [--keep=N] [--cache=N] [--malloc=N] [--user=R] [--flags=HEX] file...
 */
#include "pngpriv.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>

static const unsigned char *g_data;
static size_t g_size, g_pos;
static int g_user = -100;
static int g_nuser;

static void rd(png_structp p, png_bytep out, size_t n)
{
   if (g_pos + n > g_size)
      png_error(p, "Read Error");
   memcpy(out, g_data + g_pos, n);
   g_pos += n;
}

static void on_err(png_structp p, png_const_charp m)
{
   printf("ERROR: %s\n", m);
   longjmp(png_jmpbuf(p), 1);
}

static void on_warn(png_structp p, png_const_charp m)
{
   (void)p;
   printf("WARN: %s\n", m);
}

static int user_chunk(png_structp p, png_unknown_chunkp c)
{
   (void)p;
   printf("USERCHUNK name=%s size=%zu location=%u\n", (const char *)c->name, c->size, c->location);
   g_nuser++;
   return g_user;
}

static unsigned long long fnv(const unsigned char *p, size_t n)
{
   unsigned long long h = 1469598103934665603ULL;
   size_t i;
   for (i = 0; i < n; i++) { h ^= p[i]; h *= 1099511628211ULL; }
   return h;
}

static const char *S(const char *s) { return s ? s : "(null)"; }

static void dump(png_structp png, png_infop info)
{
   int i;
   printf("png.mode=%x chunks=%x flags=%x zowner=%x\n", (unsigned)png->mode, (unsigned)png->chunks,
       (unsigned)png->flags, (unsigned)png->zowner);
   printf("png.size=%u,%u bit_depth=%u color_type=%u channels=%u pixel_depth=%u rowbytes=%zu interlaced=%u "
       "compression_type=%u filter_type=%u\n", (unsigned)png->width, (unsigned)png->height, png->bit_depth,
       png->color_type, png->channels, png->pixel_depth, png->rowbytes, png->interlaced, png->compression_type,
       png->filter_type);
   printf("png.num_palette=%u num_trans=%u trans_color=%u,%u,%u,%u,%u chunk_gamma=%d cache_max=%u\n",
       png->num_palette, png->num_trans, png->trans_color.index, png->trans_color.red, png->trans_color.green,
       png->trans_color.blue, png->trans_color.gray, (int)png->chunk_gamma, (unsigned)png->user_chunk_cache_max);
   printf("png.sig_bit=%u,%u,%u,%u,%u\n", png->sig_bit.red, png->sig_bit.green, png->sig_bit.blue,
       png->sig_bit.gray, png->sig_bit.alpha);
   printf("png.chromaticities=%d,%d,%d,%d,%d,%d,%d,%d\n", (int)png->chromaticities.redx,
       (int)png->chromaticities.redy, (int)png->chromaticities.greenx, (int)png->chromaticities.greeny,
       (int)png->chromaticities.bluex, (int)png->chromaticities.bluey, (int)png->chromaticities.whitex,
       (int)png->chromaticities.whitey);
   if (png->palette != NULL)
   {
      printf("png.palette:");
      for (i = 0; i < png->num_palette; i++)
         printf(" %02x%02x%02x", png->palette[i].red, png->palette[i].green, png->palette[i].blue);
      printf("\n");
   }
   if (png->trans_alpha != NULL && png->color_type == 3)
      printf("png.trans_alpha hash=%llx\n", fnv(png->trans_alpha, png->num_trans));
   printf("info.valid=%x size=%u,%u bit_depth=%u color_type=%u compression_type=%u filter_type=%u "
       "interlace_type=%u channels=%u pixel_depth=%u\n", (unsigned)info->valid, (unsigned)info->width,
       (unsigned)info->height, info->bit_depth, info->color_type, info->compression_type, info->filter_type,
       info->interlace_type, info->channels, info->pixel_depth);
   printf("info.signature=%02x%02x%02x%02x%02x%02x%02x%02x\n", info->signature[0], info->signature[1],
       info->signature[2], info->signature[3], info->signature[4], info->signature[5], info->signature[6],
       info->signature[7]);
   printf("info.rowbytes=%zu num_palette=%u num_trans=%u\n", info->rowbytes, info->num_palette, info->num_trans);
   if (info->palette != NULL)
   {
      printf("info.palette:");
      for (i = 0; i < info->num_palette; i++)
         printf(" %02x%02x%02x", info->palette[i].red, info->palette[i].green, info->palette[i].blue);
      printf("\n");
   }
   if (info->trans_alpha != NULL && info->color_type == 3)
      printf("info.trans_alpha hash=%llx\n", fnv(info->trans_alpha, info->num_trans));
   printf("info.trans_color=%u,%u,%u,%u,%u\n", info->trans_color.index, info->trans_color.red,
       info->trans_color.green, info->trans_color.blue, info->trans_color.gray);
   printf("info.background=%u,%u,%u,%u,%u\n", info->background.index, info->background.red,
       info->background.green, info->background.blue, info->background.gray);
   printf("info.sig_bit=%u,%u,%u,%u,%u\n", info->sig_bit.red, info->sig_bit.green, info->sig_bit.blue,
       info->sig_bit.gray, info->sig_bit.alpha);
   printf("info.gamma=%d rendering_intent=%d\n", (int)info->gamma, info->rendering_intent);
   printf("info.chrm=%d,%d,%d,%d,%d,%d,%d,%d\n", (int)info->cHRM.redx, (int)info->cHRM.redy, (int)info->cHRM.greenx,
       (int)info->cHRM.greeny, (int)info->cHRM.bluex, (int)info->cHRM.bluey, (int)info->cHRM.whitex,
       (int)info->cHRM.whitey);
   printf("info.cicp=%u,%u,%u,%u cLLI=%u,%u\n", info->cicp_colour_primaries, info->cicp_transfer_function,
       info->cicp_matrix_coefficients, info->cicp_video_full_range_flag, (unsigned)info->maxCLL,
       (unsigned)info->maxFALL);
   printf("info.mDCV=%u,%u,%u,%u,%u,%u,%u,%u max=%u min=%u\n", info->mastering_red_x, info->mastering_red_y,
       info->mastering_green_x, info->mastering_green_y, info->mastering_blue_x, info->mastering_blue_y,
       info->mastering_white_x, info->mastering_white_y, (unsigned)info->mastering_maxDL,
       (unsigned)info->mastering_minDL);
   if ((info->valid & PNG_INFO_iCCP) != 0)
      printf("info.iccp name=%s proflen=%u hash=%llx\n", info->iccp_name, (unsigned)info->iccp_proflen,
          info->iccp_profile ? fnv(info->iccp_profile, info->iccp_proflen) : 0ULL);
   printf("info.time=%u-%u-%u %u:%u:%u\n", info->mod_time.year, info->mod_time.month, info->mod_time.day,
       info->mod_time.hour, info->mod_time.minute, info->mod_time.second);
   printf("info.offs=%d,%d unit=%u phys=%u,%u unit=%u\n", (int)info->x_offset, (int)info->y_offset,
       info->offset_unit_type, (unsigned)info->x_pixels_per_unit, (unsigned)info->y_pixels_per_unit,
       info->phys_unit_type);
   if ((info->valid & PNG_INFO_eXIf) != 0)
      printf("info.exif num=%u hash=%llx\n", (unsigned)info->num_exif, fnv(info->exif, info->num_exif));
   if ((info->valid & PNG_INFO_hIST) != 0)
   {
      printf("info.hist:");
      for (i = 0; i < info->num_palette; i++)
         printf(" %u", info->hist[i]);
      printf("\n");
   }
   if ((info->valid & PNG_INFO_pCAL) != 0)
   {
      printf("info.pcal purpose=%s x0=%d x1=%d type=%u nparams=%u units=%s", info->pcal_purpose, (int)info->pcal_X0,
          (int)info->pcal_X1, info->pcal_type, info->pcal_nparams, S(info->pcal_units));
      for (i = 0; i < info->pcal_nparams; i++)
         printf(" p%d=%s", i, S(info->pcal_params[i]));
      printf("\n");
   }
   if ((info->valid & PNG_INFO_sCAL) != 0)
      printf("info.scal unit=%u width=%s height=%s\n", info->scal_unit, S(info->scal_s_width), S(info->scal_s_height));
   for (i = 0; i < info->num_text; i++)
   {
      png_textp t = info->text + i;
      printf("info.text[%d] compression=%d key=%s lang=%s lang_key=%s text_length=%zu itxt_length=%zu hash=%llx\n", i,
          t->compression, S(t->key), S(t->lang), S(t->lang_key), t->text_length, t->itxt_length,
          t->text ? fnv((const unsigned char *)t->text, t->compression > 0 ? t->itxt_length : t->text_length) : 0ULL);
   }
   for (i = 0; i < info->splt_palettes_num; i++)
   {
      png_sPLT_tp s = info->splt_palettes + i;
      int j;
      printf("info.splt[%d] name=%s depth=%u n=%d", i, S(s->name), s->depth, (int)s->nentries);
      for (j = 0; j < s->nentries; j++)
         printf(" %u,%u,%u,%u,%u", s->entries[j].red, s->entries[j].green, s->entries[j].blue, s->entries[j].alpha,
             s->entries[j].frequency);
      printf("\n");
   }
   for (i = 0; i < info->unknown_chunks_num; i++)
   {
      png_unknown_chunkp u = info->unknown_chunks + i;
      printf("info.unknown[%d] name=%s location=%u size=%zu hash=%llx\n", i, (const char *)u->name, u->location,
          u->size, u->data ? fnv(u->data, u->size) : 0ULL);
   }
   printf("png.unknown_default=%d read_buffer=%s\n", png->unknown_default, png->read_buffer ? "yes" : "no");
}

static void run(const char *file, int strict, int keep, long cache, long malloc_max, int user, unsigned flags)
{
   FILE *f = fopen(file, "rb");
   png_structp png;
   png_infop info;
   unsigned char *buf;
   long n;
   int seen_idat = 0;

   if (f == NULL) { printf("cannot open %s\n", file); return; }
   fseek(f, 0, SEEK_END); n = ftell(f); fseek(f, 0, SEEK_SET);
   buf = malloc(n + 1);
   if (fread(buf, 1, n, f) != (size_t)n) { printf("short read\n"); exit(2); }
   fclose(f);
   g_data = buf; g_size = n; g_pos = 0; g_user = user; g_nuser = 0;

   printf("=== %s\n", file);
   png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, on_err, on_warn);
   info = png_create_info_struct(png);
   png_set_read_fn(png, NULL, rd);
   if (strict) png_set_benign_errors(png, 0);
   if (keep >= 0) png_set_keep_unknown_chunks(png, keep, NULL, 0);
   if (cache >= 0) png_set_chunk_cache_max(png, (png_uint_32)cache);
   if (malloc_max >= 0) png_set_chunk_malloc_max(png, (png_alloc_size_t)malloc_max);
   if (user != -100) png_set_read_user_chunk_fn(png, NULL, user_chunk);
   png->flags |= flags;

   if (setjmp(png_jmpbuf(png)) == 0)
   {
      png_read_sig(png, info);
      for (;;)
      {
         png_uint_32 length = png_read_chunk_header(png);
         png_uint_32 chunk_name = png->chunk_name;
         int keepv;

         if (chunk_name == png_IDAT)
         {
            if (!seen_idat)
            {
               if ((png->mode & PNG_HAVE_IHDR) == 0)
                  png_chunk_error(png, "Missing IHDR before IDAT");
               else if (png->color_type == PNG_COLOR_TYPE_PALETTE && (png->mode & PNG_HAVE_PLTE) == 0)
                  png_chunk_error(png, "Missing PLTE before IDAT");
               else if ((png->mode & PNG_AFTER_IDAT) != 0)
                  png_chunk_benign_error(png, "Too many IDATs found");
               png->mode |= PNG_HAVE_IDAT;
               seen_idat = 1;
            }
            else if ((png->mode & PNG_HAVE_CHUNK_AFTER_IDAT) != 0)
               png_benign_error(png, "..Too many IDATs found");
            png_crc_finish(png, length);
            continue;
         }
         if (seen_idat)
            png->mode |= PNG_HAVE_CHUNK_AFTER_IDAT | PNG_AFTER_IDAT;

         if (chunk_name == png_IHDR || chunk_name == png_IEND)
            png_handle_chunk(png, info, length);
         else if ((keepv = png_chunk_unknown_handling(png, chunk_name)) != 0)
         {
            png_handle_unknown(png, info, length, keepv);
            if (chunk_name == png_PLTE)
               png->mode |= PNG_HAVE_PLTE;
         }
         else
            png_handle_chunk(png, info, length);

         if ((png->mode & PNG_HAVE_IEND) != 0)
            break;
      }
      printf("DONE\n");
   }
   if (g_user != -100) printf("user chunks seen: %d\n", g_nuser);
   dump(png, info);
   png_destroy_read_struct(&png, &info, NULL);
   free(buf);
}

int main(int argc, char **argv)
{
   int strict = 0, keep = -1, user = -100, i;
   long cache = -1, malloc_max = -1;
   unsigned flags = 0;

   for (i = 1; i < argc; i++)
   {
      if (strcmp(argv[i], "--strict") == 0) strict = 1;
      else if (strncmp(argv[i], "--keep=", 7) == 0) keep = atoi(argv[i] + 7);
      else if (strncmp(argv[i], "--cache=", 8) == 0) cache = atol(argv[i] + 8);
      else if (strncmp(argv[i], "--malloc=", 9) == 0) malloc_max = atol(argv[i] + 9);
      else if (strncmp(argv[i], "--user=", 7) == 0) user = atoi(argv[i] + 7);
      else if (strncmp(argv[i], "--flags=", 8) == 0) flags = (unsigned)strtoul(argv[i] + 8, NULL, 16);
      else run(argv[i], strict, keep, cache, malloc_max, user, flags);
   }
   return 0;
}
