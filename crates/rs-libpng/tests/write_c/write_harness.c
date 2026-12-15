/* Differential-test harness for the write side of libpng: interprets a script of API calls against the original C
 * libpng (compiled from oracle/), writes the PNG bytes to a file and records warnings/errors/flushes in a log.
 * The same script is interpreted by tests/write_diff.rs against the Rust port. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>
#include <time.h>
#include "png.h"

static FILE *logf;
static unsigned char *out;
static size_t outlen, outcap;
static int flushes;
static int nwrites;

static void wr(png_structp p, png_bytep d, size_t n)
{
   (void)p;
   if (outlen + n > outcap) { outcap = (outlen + n) * 2 + 1024; out = realloc(out, outcap); }
   memcpy(out + outlen, d, n);
   outlen += n;
   nwrites++;
}
static void fl(png_structp p) { (void)p; flushes++; }
static void err_fn(png_structp p, png_const_charp m)
{
   fprintf(logf, "E:%s\n", m);
   longjmp(png_jmpbuf(p), 1);
}
static void warn_fn(png_structp p, png_const_charp m) { (void)p; fprintf(logf, "W:%s\n", m); }
static void status_fn(png_structp p, png_uint_32 row, int pass) { (void)p; fprintf(logf, "S:%u,%d\n", (unsigned)row, pass); }
static void user_tr(png_structp p, png_row_infop ri, png_bytep row)
{
   unsigned i;
   fprintf(logf, "U:%u,%u,%d,%d,%d,%d\n", (unsigned)ri->width, (unsigned)ri->rowbytes, ri->color_type, ri->bit_depth,
      ri->channels, ri->pixel_depth);
   for (i = 0; i < ri->rowbytes && i < 3; i++) row[i] ^= 0x5a;
   (void)p;
}

static unsigned rng_state;
static unsigned rng(void)
{
   rng_state ^= rng_state << 13; rng_state ^= rng_state >> 17; rng_state ^= rng_state << 5;
   return rng_state;
}

static png_bytepp rows; static unsigned nrows;

static size_t ROWBYTES(unsigned pd, unsigned w) { return pd >= 8 ? (size_t)w * (pd >> 3) : (((size_t)w * pd) + 7) >> 3; }

static void gen_rows(unsigned h, unsigned w, unsigned seed, int mode, unsigned uch, unsigned ud, unsigned palmod)
{
   unsigned y; size_t rb = ROWBYTES(uch * ud, w), j;
   rng_state = seed ? seed : 1;
   if (rows) { for (y = 0; y < nrows; y++) free(rows[y]); free(rows); }
   rows = malloc(sizeof(*rows) * (h ? h : 1)); nrows = h;
   for (y = 0; y < h; y++)
   {
      rows[y] = malloc(2 * rb + 64);
      for (j = 0; j < 2 * rb + 64; j++)
      {
         unsigned v;
         switch (mode)
         {
            case 0: v = rng() >> 7; break;
            case 1: v = (y * 3 + j * 5 + (rng() >> 9 & 3)); break;
            case 2: v = 0x55; break;
            case 3: v = ((j / 7 + y / 3) * 40) & 255; break;
            default: v = (y ^ j) * 17; break;
         }
         v &= 255;
         if (palmod && ud == 8) v %= palmod;
         rows[y][j] = (png_byte)v;
      }
   }
}

static unsigned hexval(const char *s, unsigned char *buf, unsigned max)
{
   unsigned n = 0;
   while (s[0] && s[1] && n < max) { unsigned v; sscanf(s, "%2x", &v); buf[n++] = v; s += 2; }
   return n;
}

int main(int argc, char **argv)
{
   FILE *sf; char line[4096];
   png_structp png = NULL; png_infop info = NULL;
   unsigned W = 0, H = 0; int ctype = 0, depth = 8;
   int status = 0; int have_png_err = 0;
   if (argc < 4) return 2;
   sf = fopen(argv[1], "r"); logf = fopen(argv[3], "w");
   if (!sf || !logf) return 2;

   png = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, err_fn, warn_fn);
   info = png_create_info_struct(png);
   png_set_write_fn(png, NULL, wr, fl);

   if (setjmp(png_jmpbuf(png))) { status = 1; have_png_err = 1; goto done; }

   while (fgets(line, sizeof line, sf))
   {
      char *tok[40]; int nt = 0; char *p;
      line[strcspn(line, "\r\n")] = 0;
      if (line[0] == '#' || line[0] == 0) continue;
      for (p = strtok(line, " "); p && nt < 40; p = strtok(NULL, " ")) tok[nt++] = p;
      if (nt == 0) continue;
#define IS(x) (strcmp(tok[0], x) == 0)
#define I(n) ((int)strtol(tok[n], NULL, 10))
#define U(n) ((unsigned)strtoul(tok[n], NULL, 10))
      if (IS("ihdr")) { W = U(1); H = U(2); depth = I(3); ctype = I(4);
         png_set_IHDR(png, info, W, H, depth, ctype, I(5), nt > 6 ? I(6) : 0, nt > 7 ? I(7) : 0); }
      else if (IS("palette")) { png_color pal[256]; int i, n = I(1);
         for (i = 0; i < n; i++) { pal[i].red = (i * 37 + 11) & 255; pal[i].green = (i * 91 + 5) & 255; pal[i].blue = (i * 13 + 200) & 255; }
         png_set_PLTE(png, info, pal, n); }
      else if (IS("trns_pal")) { png_byte a[256]; int i, n = I(1); for (i = 0; i < n; i++) a[i] = (i * 53 + 7) & 255;
         png_set_tRNS(png, info, a, n, NULL); }
      else if (IS("trns_color")) { png_color_16 c; memset(&c, 0, sizeof c); c.red = U(1); c.green = U(2); c.blue = U(3); c.gray = U(4);
         png_set_tRNS(png, info, NULL, 0, &c); }
      else if (IS("bkgd")) { png_color_16 c; memset(&c, 0, sizeof c); c.index = U(1); c.red = U(2); c.green = U(3); c.blue = U(4); c.gray = U(5);
         png_set_bKGD(png, info, &c); }
      else if (IS("sbit")) { png_color_8 c; c.red = U(1); c.green = U(2); c.blue = U(3); c.gray = U(4); c.alpha = U(5); png_set_sBIT(png, info, &c); }
      else if (IS("gama")) png_set_gAMA_fixed(png, info, I(1));
      else if (IS("srgb")) png_set_sRGB(png, info, I(1));
      else if (IS("chrm")) png_set_cHRM_fixed(png, info, I(1), I(2), I(3), I(4), I(5), I(6), I(7), I(8));
      else if (IS("iccp")) { unsigned n = U(2); png_bytep prof = calloc(n + 4, 1); unsigned i;
         for (i = 0; i < n; i++) prof[i] = (png_byte)((i * 7 + 3) & 255);
         prof[0] = n >> 24; prof[1] = n >> 16; prof[2] = n >> 8; prof[3] = n;
         png_set_iCCP(png, info, tok[1], 0, prof, n); free(prof); }
      else if (IS("cicp")) png_set_cICP(png, info, U(1), U(2), U(3), U(4));
      else if (IS("clli")) png_set_cLLI_fixed(png, info, U(1), U(2));
      else if (IS("mdcv")) png_set_mDCV_fixed(png, info, I(1), I(2), I(3), I(4), I(5), I(6), I(7), I(8), U(9), U(10));
      else if (IS("exif")) { unsigned n = U(1); png_byte *e = calloc(n + 1, 1); unsigned i; for (i = 0; i < n; i++) e[i] = (i * 11 + 1) & 255;
         png_set_eXIf_1(png, info, n, e); free(e); }
      else if (IS("hist")) { png_uint_16 h[256]; int i; for (i = 0; i < 256; i++) h[i] = (i * 257 + 3) & 0xffff; png_set_hIST(png, info, h); }
      else if (IS("offs")) png_set_oFFs(png, info, I(1), I(2), I(3));
      else if (IS("pcal")) { png_charp params[8]; int i, n = I(5); char buf[8][16];
         for (i = 0; i < n && i < 8; i++) { sprintf(buf[i], "%d.5", i * 3 + 1); params[i] = buf[i]; }
         png_set_pCAL(png, info, tok[1], I(2), I(3), I(4), n, tok[6], params); }
      else if (IS("scal")) png_set_sCAL_s(png, info, I(1), tok[2], tok[3]);
      else if (IS("phys")) png_set_pHYs(png, info, U(1), U(2), I(3));
      else if (IS("time")) { png_time t; t.year = U(1); t.month = U(2); t.day = U(3); t.hour = U(4); t.minute = U(5); t.second = U(6); png_set_tIME(png, info, &t); }
      else if (IS("time_t")) { png_time t; png_convert_from_time_t(&t, (time_t)strtoll(tok[1], NULL, 10));
         fprintf(logf, "T:%u,%u,%u,%u,%u,%u\n", t.year, t.month, t.day, t.hour, t.minute, t.second); png_set_tIME(png, info, &t); }
      else if (IS("splt")) { png_sPLT_t sp; png_sPLT_entry e[16]; int i, n = I(3); memset(&sp, 0, sizeof sp);
         for (i = 0; i < n && i < 16; i++) { e[i].red = i * 13; e[i].green = i * 7 + 1; e[i].blue = i * 3 + 2; e[i].alpha = i * 5; e[i].frequency = i * 100; }
         sp.name = tok[1]; sp.depth = I(2); sp.entries = e; sp.nentries = n; png_set_sPLT(png, info, &sp, 1); }
      else if (IS("text")) { png_text t; memset(&t, 0, sizeof t); t.compression = I(1); t.key = tok[2]; t.text = nt > 3 ? tok[3] : (char *)"";
         t.text_length = strlen(t.text);
         if (nt > 5) { t.lang = tok[4]; t.lang_key = tok[5]; t.itxt_length = t.text_length; }
         png_set_text(png, info, &t, 1); }
      else if (IS("unknown")) { png_unknown_chunk u; png_byte d[256]; memset(&u, 0, sizeof u); memcpy(u.name, tok[1], 4); u.name[4] = 0;
         u.location = I(2); u.size = hexval(nt > 3 ? tok[3] : "", d, 256); u.data = d; png_set_unknown_chunks(png, info, &u, 1);
         png_set_unknown_chunk_location(png, info, 0, I(2)); }
      else if (IS("keep")) { if (strcmp(tok[1], "ALL") == 0) png_set_keep_unknown_chunks(png, I(2), NULL, 0);
         else png_set_keep_unknown_chunks(png, I(2), (png_const_bytep)tok[1], 1); }
      else if (IS("filter")) png_set_filter(png, I(1), I(2));
      else if (IS("clevel")) png_set_compression_level(png, I(1));
      else if (IS("cmem")) png_set_compression_mem_level(png, I(1));
      else if (IS("cstrategy")) png_set_compression_strategy(png, I(1));
      else if (IS("cwbits")) png_set_compression_window_bits(png, I(1));
      else if (IS("cmethod")) png_set_compression_method(png, I(1));
      else if (IS("cbuf")) png_set_compression_buffer_size(png, U(1));
      else if (IS("tlevel")) png_set_text_compression_level(png, I(1));
      else if (IS("tmem")) png_set_text_compression_mem_level(png, I(1));
      else if (IS("tstrategy")) png_set_text_compression_strategy(png, I(1));
      else if (IS("twbits")) png_set_text_compression_window_bits(png, I(1));
      else if (IS("tmethod")) png_set_text_compression_method(png, I(1));
      else if (IS("heur")) { double w[2] = {1.0, 2.0}; png_set_filter_heuristics(png, I(1), 2, w, w); }
      else if (IS("heur_fixed")) { png_fixed_point w[2] = {100000, 200000}; png_set_filter_heuristics_fixed(png, I(1), 2, w, w); }
      else if (IS("set_flush")) png_set_flush(png, I(1));
      else if (IS("status")) png_set_write_status_fn(png, status_fn);
      else if (IS("user_tr")) png_set_write_user_transform_fn(png, user_tr);
      else if (IS("sig")) png_set_sig_bytes(png, I(1));
      else if (IS("mng")) png_permit_mng_features(png, U(1));
      else if (IS("invert_mono")) png_set_invert_mono(png);
      else if (IS("shift")) { png_color_8 c; c.red = U(1); c.green = U(2); c.blue = U(3); c.gray = U(4); c.alpha = U(5); png_set_shift(png, &c); }
      else if (IS("packing")) png_set_packing(png);
      else if (IS("packswap")) png_set_packswap(png);
      else if (IS("bgr")) png_set_bgr(png);
      else if (IS("swap")) png_set_swap(png);
      else if (IS("swap_alpha")) png_set_swap_alpha(png);
      else if (IS("invert_alpha")) png_set_invert_alpha(png);
      else if (IS("filler")) png_set_filler(png, U(1), I(2));
      else if (IS("add_alpha")) png_set_add_alpha(png, U(1), I(2));
      else if (IS("interlace_handling")) { int n = png_set_interlace_handling(png); fprintf(logf, "P:%d\n", n); }
      else if (IS("rows")) gen_rows(H, W, U(1), I(2), U(3), U(4), U(5));
      else if (IS("set_rows")) png_set_rows(png, info, rows);
      else if (IS("write_info_before_plte")) png_write_info_before_PLTE(png, info);
      else if (IS("write_info")) png_write_info(png, info);
      else if (IS("write_rows")) png_write_rows(png, rows, nrows);
      else if (IS("write_row")) { unsigned i, n = U(1); for (i = 0; i < n; i++) png_write_row(png, rows[i < nrows ? i : 0]); }
      else if (IS("write_range")) { unsigned i; for (i = U(1); i < U(2); i++) png_write_row(png, rows[i]); }
      else if (IS("write_image")) png_write_image(png, rows);
      else if (IS("write_passes")) { int n = png_set_interlace_handling(png), ps; unsigned y;
         for (ps = 0; ps < n; ps++) for (y = 0; y < nrows; y++) png_write_row(png, rows[y]); }
      else if (IS("write_end")) png_write_end(png, info);
      else if (IS("write_end_null")) png_write_end(png, NULL);
      else if (IS("write_png")) png_write_png(png, info, I(1), NULL);
      else if (IS("flush")) png_write_flush(png);
      else if (IS("probe")) fprintf(logf, "O:%zu\n", outlen);
      else { fprintf(logf, "?:%s\n", tok[0]); }
   }
done:
   fprintf(logf, "R:%d\nL:%zu\nF:%d\nN:%d\n", status, outlen, flushes, nwrites);
   fclose(logf);
   { FILE *of = fopen(argv[2], "wb"); if (of) { fwrite(out, 1, outlen, of); fclose(of); } }
   (void)have_png_err;
   return 0;
}
