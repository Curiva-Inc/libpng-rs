/* Differential harness for png.c (test side only).  Compiled by tests/png_c_diff.rs against the pinned original
 * libpng 1.6.59 / zlib 1.3.1 sources; prints one line per case ("-v") and an FNV-1a hash per section.  The Rust test
 * (tests/png_c_diff.rs) generates the same inputs with the same PRNG and compares line by line / hash by hash.
 *
 * png.c is #included so that its static functions (png_log8bit, png_exp, ...) can be called. */
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <setjmp.h>
#include <math.h>
#include <float.h>
#include "png.c"

static int verbose;
static uint64_t H;
static const char *section;
static int nsection_lines;

static void sec_begin(const char *name)
{
   section = name;
   H = 0xcbf29ce484222325ULL;
   nsection_lines = 0;
}

static void emit(const char *line)
{
   const unsigned char *p = (const unsigned char *)line;
   if (verbose)
      printf("L %s %s\n", section, line);
   for (; *p; ++p) { H ^= *p; H *= 0x100000001b3ULL; }
   H ^= '\n'; H *= 0x100000001b3ULL;
   ++nsection_lines;
}

static void sec_end(void)
{
   printf("S %s %d %016llx\n", section, nsection_lines, (unsigned long long)H);
}

static uint64_t rs;
static uint64_t rnd(void)
{
   rs ^= rs >> 12; rs ^= rs << 25; rs ^= rs >> 27;
   return rs * 0x2545F4914F6CDD1DULL;
}

static int32_t pickint(void)
{
   uint64_t r = rnd();
   switch (r & 7)
   {
      case 0: return 0;
      case 1: return INT32_MAX;
      case 2: return INT32_MIN;
      case 3: return (int32_t)((r >> 8) & 0xfff);
      case 4: return -(int32_t)((r >> 8) & 0x1ffff);
      case 5: return (int32_t)((r >> 8) & 0xffffff);
      default: return (int32_t)(uint32_t)(r >> 16);
   }
}

/* Message capture. */
static char wbuf[1 << 16];
static size_t wlen;
static void wput(const char *tag, const char *m)
{
   size_t n = strlen(m);
   if (wlen + n + 8 >= sizeof wbuf) return;
   memcpy(wbuf + wlen, tag, strlen(tag)); wlen += strlen(tag);
   memcpy(wbuf + wlen, m, n); wlen += n;
   wbuf[wlen++] = '|';
   wbuf[wlen] = 0;
}
static void warn_cb(png_structp p, png_const_charp m) { (void)p; wput("W:", m); }
static void err_cb(png_structp p, png_const_charp m) { wput("E:", m); png_longjmp(p, 1); }

static png_structp mk(int is_read)
{
   png_structp p;
   wlen = 0; wbuf[0] = 0;
   if (is_read)
      p = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, err_cb, warn_cb);
   else
      p = png_create_write_struct(PNG_LIBPNG_VER_STRING, NULL, err_cb, warn_cb);
   return p;
}

#define TRY(p) if (setjmp(png_jmpbuf(p)) == 0)

static void flushmsgs(char *line)
{
   strcat(line, " msgs=");
   strcat(line, wbuf);
   wlen = 0; wbuf[0] = 0;
}

static void hexs(char *out, const unsigned char *b, size_t n)
{
   size_t i;
   for (i = 0; i < n; ++i) sprintf(out + 2 * i, "%02x", b[i]);
}

static double dpow10(int k)
{
   static const double t[23] = {1e0,1e1,1e2,1e3,1e4,1e5,1e6,1e7,1e8,1e9,1e10,1e11,1e12,1e13,1e14,1e15,1e16,1e17,1e18,
      1e19,1e20,1e21,1e22};
   return t[k];
}

static double pickdouble(void)
{
   uint64_t r = rnd();
   uint64_t a, b;
   switch (r & 7)
   {
      case 0: case 1:
      {
         uint64_t bits = rnd();
         double d;
         memcpy(&d, &bits, 8);
         return d;
      }
      case 2: case 3:
         a = rnd() % 1000000; b = rnd() % 12;
         return (double)a / dpow10((int)b);
      case 4:
         a = rnd() % 100000 + 1; b = rnd() % 1000 + 1;
         return (double)a / (double)b;
      case 5:
         a = rnd() % 23; b = rnd() % 5;
         return dpow10((int)a) * (1.0 + (double)((int)b - 2) * 1e-12);
      case 6:
         a = rnd() % 1000000; b = rnd() % 8;
         return -(double)a / dpow10((int)b);
      default:
         return (double)(int32_t)(rnd() >> 20) / 100000.0;
   }
}

static void sec_muldiv(void)
{
   int i;
   sec_begin("muldiv");
   rs = 0x1234567;
   for (i = 0; i < 200000; ++i)
   {
      int32_t a = pickint(), t = pickint(), d = pickint();
      png_fixed_point res = 0x5a5a5a5a;
      int ok = png_muldiv(&res, a, t, d);
      char line[8192];
      sprintf(line, "%d %d %d -> %d %d", a, t, d, ok, ok ? res : 0);
      emit(line);
   }
   sec_end();
}

static void sec_recip(void)
{
   int i;
   sec_begin("reciprocal");
   rs = 0x777;
   for (i = 0; i < 100000; ++i)
   {
      int32_t a = pickint(), b = pickint();
      char line[8192];
      sprintf(line, "%d %d -> %d %d", a, b, png_reciprocal(a), png_reciprocal2(a, b));
      emit(line);
   }
   sec_end();
}

static void sec_gamma(void)
{
   static const int32_t g0[] = {22000, 45455, 100000, 0, 1, 250000, 220000, 55000, 99999, 100001, 105001, 94999,
      -1, 400000, 1000, 10000000};
   int gi, v;
   sec_begin("gamma_correct");
   rs = 0xabcdef;
   for (gi = 0; gi < 60; ++gi)
   {
      int32_t g = gi < 16 ? g0[gi] : (int32_t)(rnd() % 300000);
      char line[8192];
      uint64_t h8 = 0xcbf29ce484222325ULL, h16 = 0xcbf29ce484222325ULL;
      int nv = gi < 4 ? 65536 : 3000;
      for (v = 0; v < 256; ++v)
      {
         unsigned x = (unsigned)png_gamma_8bit_correct(v, g);
         h8 ^= x; h8 *= 0x100000001b3ULL;
      }
      for (v = 0; v < nv; ++v)
      {
         unsigned val = gi < 4 ? (unsigned)v : (unsigned)(rnd() % 65536);
         unsigned x = (unsigned)png_gamma_16bit_correct(val, g);
         h16 ^= x; h16 *= 0x100000001b3ULL;
         h16 ^= val; h16 *= 0x100000001b3ULL;
      }
      sprintf(line, "g=%d sig=%d h8=%016llx h16=%016llx", g, png_gamma_significant(g), (unsigned long long)h8,
         (unsigned long long)h16);
      emit(line);
   }
   sec_end();
}

#ifndef PNG_FLOATING_ARITHMETIC_SUPPORTED
static void sec_logexp(void)
{
   int i;
   uint64_t h = 0xcbf29ce484222325ULL;
   char line[8192];
   sec_begin("fixed_log_exp");
   for (i = 0; i < 256; ++i)
   {
      sprintf(line, "log8 %d -> %d", i, (int)png_log8bit(i));
      emit(line);
   }
   for (i = 0; i < 65536; ++i)
   {
      h ^= (uint32_t)png_log16bit(i); h *= 0x100000001b3ULL;
   }
   sprintf(line, "log16 all %016llx", (unsigned long long)h);
   emit(line);
   h = 0xcbf29ce484222325ULL;
   {
      uint64_t h8 = h, h16 = h;
      for (i = -3; i <= 0x100005; ++i)
      {
         h ^= png_exp(i); h *= 0x100000001b3ULL;
         h8 ^= png_exp8bit(i); h8 *= 0x100000001b3ULL;
         h16 ^= png_exp16bit(i); h16 *= 0x100000001b3ULL;
      }
      sprintf(line, "exp %016llx exp8 %016llx exp16 %016llx", (unsigned long long)h, (unsigned long long)h8,
         (unsigned long long)h16);
      emit(line);
   }
   sec_end();
}
#endif

static const char fpalpha[] = "+-.eE0123456789x ";

static void sec_checkfp(void)
{
   int i;
   sec_begin("check_fp");
   rs = 0x99;
   for (i = 0; i < 300000; ++i)
   {
      char s[20];
      size_t len = rnd() % 14, k, size, idx = 0;
      int state = 0, ret, str;
      char line[8192];
      for (k = 0; k < len; ++k)
      {
         uint64_t r = rnd();
         /* bias towards digits and number punctuation */
         s[k] = fpalpha[(r % 17)];
         if ((r >> 8) % 3 == 0) s[k] = (char)('0' + (r >> 16) % 10);
      }
      s[len] = 0;
      size = len;
      if (rnd() % 4 == 0 && len > 0) size = rnd() % (len + 1);
      ret = png_check_fp_number(s, size, &state, &idx);
      str = png_check_fp_string(s, size);
      sprintf(line, "'%s' %zu -> %d %d %zu str=%d", s, size, ret, state, idx, str);
      emit(line);
   }
   sec_end();
}

static void sec_ascii_fp(void)
{
   int i;
   png_structp png = mk(1);
   sec_begin("ascii_from_fp");
   rs = 0x4242;
   for (i = 0; i < 150000; ++i)
   {
      double d = pickdouble();
      unsigned precision = (unsigned)(rnd() % 22);
      size_t size = (size_t)(precision < 1 ? 15 : (precision > 16 ? 16 : precision)) + 5 + rnd() % 10;
      unsigned char buf[64];
      char line[8192], hx[200];
      int err = 0;
      if (rnd() % 16 == 0) size = rnd() % 20;
      memset(buf, 71, sizeof buf);
      TRY(png) png_ascii_from_fp(png, (png_charp)buf, size, d, precision); else err = 1;
      hexs(hx, buf, 40);
      sprintf(line, "%016llx p=%u size=%zu err=%d %s", (unsigned long long)*(uint64_t *)&d, precision, size, err, hx);
      flushmsgs(line);
      emit(line);
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_ascii_fixed(void)
{
   int i;
   png_structp png = mk(1);
   sec_begin("ascii_from_fixed");
   rs = 0x4343;
   for (i = 0; i < 150000; ++i)
   {
      int32_t v = pickint();
      size_t size = 10 + rnd() % 8;
      unsigned char buf[32];
      char line[8192], hx[100];
      int err = 0;
      memset(buf, 71, sizeof buf);
      TRY(png) png_ascii_from_fixed(png, (png_charp)buf, size, v); else err = 1;
      hexs(hx, buf, 20);
      sprintf(line, "%d size=%zu err=%d %s", v, size, err, hx);
      flushmsgs(line);
      emit(line);
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_fixed(void)
{
   int i;
   png_structp png = mk(1);
   sec_begin("png_fixed");
   rs = 0x4444;
   for (i = 0; i < 100000; ++i)
   {
      double d = pickdouble();
      char line[8192];
      int err = 0;
      png_fixed_point r = 0;
      png_uint_32 u = 0;
      if (d != d) continue;
      if (d > 1e30 || d < -1e30) d = d / 1e290;
      TRY(png) r = png_fixed(png, d, "fixed text"); else err = 1;
      sprintf(line, "%016llx fixed err=%d %d", (unsigned long long)*(uint64_t *)&d, err, err ? 0 : r);
      flushmsgs(line);
      emit(line);
      err = 0;
      TRY(png) u = png_fixed_ITU(png, d, "itu text"); else err = 1;
      sprintf(line, "%016llx itu err=%d %u", (unsigned long long)*(uint64_t *)&d, err, err ? 0 : u);
      flushmsgs(line);
      emit(line);
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static int32_t pickxy(void)
{
   uint64_t r = rnd();
   switch (r % 6)
   {
      case 0: return (int32_t)((r >> 8) % 120000);
      case 1: return (int32_t)((r >> 8) % 70000);
      case 2: return -(int32_t)((r >> 8) % 3000);
      case 3: return (int32_t)((r >> 8) % 8) + 3;
      case 4: return 110000 - (int32_t)((r >> 8) % 3);
      default: return (int32_t)((r >> 8) % 40000);
   }
}

static void sec_xy(void)
{
   int i;
   static const png_xy srgb = {64000, 33000, 30000, 60000, 15000, 6000, 31270, 32900};
   sec_begin("xy_xyz");
   rs = 0x5151;
   for (i = 0; i < 150000; ++i)
   {
      png_xy xy;
      png_XYZ XYZ;
      char line[8192];
      int r1, r2;
      png_xy xy2;
      int32_t *f = (int32_t *)&xy;
      int k;
      if (i % 5 == 0)
      {
         xy = srgb;
         { uint64_t ix = rnd() % 8; int32_t dv = (int32_t)(rnd() % 20000) - 10000; f[ix] += dv; }
      }
      else
         for (k = 0; k < 8; ++k) f[k] = pickxy();
      memset(&XYZ, 0x55, sizeof XYZ);
      r1 = png_XYZ_from_xy(&XYZ, &xy);
      sprintf(line, "xy %d %d %d %d %d %d %d %d -> %d", xy.redx, xy.redy, xy.greenx, xy.greeny, xy.bluex, xy.bluey,
         xy.whitex, xy.whitey, r1);
      if (r1 == 0)
      {
         sprintf(line + strlen(line), " XYZ %d %d %d %d %d %d %d %d %d", XYZ.red_X, XYZ.red_Y, XYZ.red_Z, XYZ.green_X,
            XYZ.green_Y, XYZ.green_Z, XYZ.blue_X, XYZ.blue_Y, XYZ.blue_Z);
      }
      emit(line);
      {
         png_XYZ z;
         int32_t *g = (int32_t *)&z;
         for (k = 0; k < 9; ++k)
         {
            uint64_t r = rnd();
            g[k] = (r & 3) == 0 ? pickint() : (int32_t)((r >> 8) % 200000);
         }
         if (i % 4 == 0 && r1 == 0) z = XYZ;
         memset(&xy2, 0x55, sizeof xy2);
         r2 = png_xy_from_XYZ(&xy2, &z);
         sprintf(line, "XYZ %d %d %d %d %d %d %d %d %d -> %d", z.red_X, z.red_Y, z.red_Z, z.green_X, z.green_Y,
            z.green_Z, z.blue_X, z.blue_Y, z.blue_Z, r2);
         if (r2 == 0)
            sprintf(line + strlen(line), " xy %d %d %d %d %d %d %d %d", xy2.redx, xy2.redy, xy2.greenx, xy2.greeny,
               xy2.bluex, xy2.bluey, xy2.whitex, xy2.whitey);
         emit(line);
      }
   }
   sec_end();
}

static png_uint_32 pickdim(void)
{
   static const png_uint_32 t[] = {0, 1, 2, 100, 1000000, 1000001, 0x7fffffffU, 0x80000000U, 0xffffffffU,
      0xfffffff9U, 0xfffffff8U, 0x7ffffff8U, 65536};
   uint64_t r = rnd();
   if (r % 3 == 0) return (png_uint_32)(r >> 8);
   return t[(r >> 8) % (sizeof t / sizeof t[0])];
}

static void sec_ihdr(void)
{
   int i;
   png_structp png = mk(1);
   sec_begin("check_IHDR");
   rs = 0x6161;
   for (i = 0; i < 200000; ++i)
   {
      png_uint_32 w = pickdim(), h = pickdim();
      int bd = (int)(rnd() % 22) - 2, ct = (int)(rnd() % 10) - 2, il = (int)(rnd() % 5) - 1, cm = (int)(rnd() % 3),
          ft = (rnd() & 1) ? (int)(rnd() % 3) : (int)(rnd() % 70);
      char line[8192];
      int err = 0;
      if (rnd() % 4 == 0)
      {
         static const int vb[] = {1, 2, 4, 8, 16};
         static const int vc[] = {0, 2, 3, 4, 6};
         bd = vb[rnd() % 5]; ct = vc[rnd() % 5];
      }
      if (rnd() % 8 == 0) { w = (png_uint_32)(rnd() % 3000000); h = (png_uint_32)(rnd() % 3000000); }
      png->mode = (rnd() & 1) ? PNG_HAVE_PNG_SIGNATURE : 0;
      png->mng_features_permitted = (png_uint_32)(rnd() % 8);
      png->user_width_max = (rnd() % 4 == 0) ? (png_uint_32)(rnd() % 5000) : PNG_USER_WIDTH_MAX;
      png->user_height_max = (rnd() % 4 == 0) ? (png_uint_32)(rnd() % 5000) : PNG_USER_HEIGHT_MAX;
      TRY(png) png_check_IHDR(png, w, h, bd, ct, il, cm, ft); else err = 1;
      sprintf(line, "%u %u %d %d %d %d %d mode=%u mng=%u wm=%u hm=%u err=%d", w, h, bd, ct, il, cm, ft, png->mode,
         png->mng_features_permitted, png->user_width_max, png->user_height_max, err);
      flushmsgs(line);
      emit(line);
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_icc(void)
{
   int i;
   png_structp png = mk(1);
   static const png_uint_32 classes[] = {0x73636e72, 0x6d6e7472, 0x70727472, 0x73706163, 0x61627374, 0x6c696e6b,
      0x6e6d636c, 0x12345678};
   static const png_uint_32 spaces[] = {0x52474220, 0x47524159, 0x434d594b, 0x4c616220};
   static const png_uint_32 pcs[] = {0x58595a20, 0x4c616220, 0x52474220};
   static const png_byte d50[12] = {0x00, 0x00, 0xf6, 0xd6, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0xd3, 0x2d};
   sec_begin("icc");
   rs = 0x7171;
   for (i = 0; i < 100000; ++i)
   {
      unsigned char prof[600];
      png_uint_32 tags = (png_uint_32)(rnd() % 6);
      png_uint_32 len = 132 + 12 * tags + (png_uint_32)(rnd() % 40);
      png_uint_32 plen;
      char line[8192], name[200];
      int err = 0, r1 = -1, r2 = -1, r3 = -1, ct = (rnd() & 1) ? 2 : 0, k;
      memset(prof, 0, sizeof prof);
      if (rnd() % 12 == 0) len = (png_uint_32)(rnd() % 300);
      if (len > sizeof prof) len = sizeof prof;
      png_save_uint_32(prof, len);
      prof[8] = (png_byte)(rnd() % 6);
      png_save_uint_32(prof + 12, classes[rnd() % 8]);
      png_save_uint_32(prof + 16, spaces[rnd() % 4]);
      png_save_uint_32(prof + 20, pcs[rnd() % 3]);
      png_save_uint_32(prof + 36, rnd() % 10 == 0 ? 0x61637371U : 0x61637370U);
      png_save_uint_32(prof + 64, (rnd() % 6 == 0) ? (png_uint_32)(rnd() % 70000) : (png_uint_32)(rnd() % 5));
      memcpy(prof + 68, d50, 12);
      if (rnd() % 6 == 0) prof[68 + rnd() % 12] ^= 0x10;
      if (len >= 132)
      {
         png_uint_32 tc = (rnd() % 15 == 0) ? (png_uint_32)rnd() : tags;
         png_save_uint_32(prof + 128, tc);
         for (k = 0; k < 6 && 132 + 12 * k + 12 <= (int)len && 132 + 12 * k + 12 <= (int)sizeof prof; ++k)
         {
            png_save_uint_32(prof + 132 + 12 * k, (rnd() % 5 == 0) ? 0x01020304U : 0x64657363U);
            png_save_uint_32(prof + 132 + 12 * k + 4, (rnd() % 4 == 0) ? (png_uint_32)(rnd() % (len + 20)) : 132U + 4 * (png_uint_32)(rnd() % 10));
            png_save_uint_32(prof + 132 + 12 * k + 8, (png_uint_32)(rnd() % (len + 10)));
         }
      }
      plen = (rnd() % 10 == 0) ? (png_uint_32)(rnd() % 400) : len;
      png->chunk_name = png_iCCP;
      png->flags = (rnd() % 3 == 0) ? (png->flags & ~PNG_FLAG_BENIGN_ERRORS_WARN) : (png->flags | PNG_FLAG_BENIGN_ERRORS_WARN);
      png->user_chunk_malloc_max = (rnd() % 5 == 0) ? (size_t)(rnd() % 400) : 8000000;
      sprintf(name, "nm%d", (int)(rnd() % 100));
      if (rnd() % 20 == 0) strcpy(name, "a-very-long-profile-name-that-goes-on-and-on-and-on-and-on-and-on-and-on-and-on-and-on-and-ends-here");
      TRY(png)
      {
         r1 = png_icc_check_length(png, name, plen);
         if (plen >= 132)
         {
            r2 = png_icc_check_header(png, name, plen, prof, ct);
            if (plen == len)
               r3 = png_icc_check_tag_table(png, name, plen, prof);
         }
      }
      else err = 1;
      sprintf(line, "plen=%u len=%u ct=%d bflag=%d -> %d %d %d err=%d", plen, len, ct,
         (png->flags & PNG_FLAG_BENIGN_ERRORS_WARN) != 0, r1, r2, r3, err);
      flushmsgs(line);
      emit(line);
      png->flags |= PNG_FLAG_BENIGN_ERRORS_WARN;
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_misc(void)
{
   int i;
   char line[8192];
   png_structp png = mk(1);
   sec_begin("misc");
   rs = 0x8181;
   /* sig_cmp */
   for (i = 0; i < 20000; ++i)
   {
      static const png_byte sig[8] = {137, 80, 78, 71, 13, 10, 26, 10};
      png_byte s[16];
      size_t start = rnd() % 12, num = rnd() % 12;
      int r, k;
      memcpy(s, sig, 8);
      memset(s + 8, 0, 8);
      for (k = 0; k < 16; ++k) if (rnd() % 6 == 0) s[k] = (png_byte)rnd();
      r = png_sig_cmp(s, start, num);
      sprintf(line, "sigcmp %zu %zu -> %d", start, num, r < 0 ? -1 : (r > 0 ? 1 : 0));
      emit(line);
   }
   /* rfc1123 */
   for (i = 0; i < 20000; ++i)
   {
      png_time t;
      char out[29];
      int r;
      t.year = (png_uint_16)((rnd() % 8 == 0) ? rnd() % 20000 : 1970 + rnd() % 200);
      t.month = (png_byte)(rnd() % 14);
      t.day = (png_byte)(rnd() % 33);
      t.hour = (png_byte)(rnd() % 26);
      t.minute = (png_byte)(rnd() % 62);
      t.second = (png_byte)(rnd() % 63);
      memset(out, 'x', 29);
      r = png_convert_to_rfc1123_buffer(out, &t);
      sprintf(line, "rfc %u %u %u %u %u %u -> %d", t.year, t.month, t.day, t.hour, t.minute, t.second, r);
      if (r) { out[28] = 0; sprintf(line + strlen(line), " '%s'", out); }
      emit(line);
      {
         const char *s2 = png_convert_to_rfc1123(png, &t);
         sprintf(line, "rfc_old -> %s", s2 ? s2 : "(null)");
         flushmsgs(line);
         emit(line);
      }
   }
   /* version check + create */
   {
      static const char *vers[] = {"1.6.59", "1.6.0", "1.5.30", "2.0", "1.6", "", "1.6.59abc", "1.6.58", "1.7.0",
         "0.9", "1.6.5", "1.6.599", NULL};
      int v;
      for (v = 0; v < 13; ++v)
      {
         png_structp p2;
         wlen = 0; wbuf[0] = 0;
         p2 = png_create_read_struct(vers[v], NULL, err_cb, warn_cb);
         sprintf(line, "ver '%s' -> %s flags=%x mode=%x", vers[v] ? vers[v] : "(null)", p2 ? "ok" : "null",
            p2 ? p2->flags : 0, p2 ? p2->mode : 0);
         flushmsgs(line);
         emit(line);
         if (p2) png_destroy_read_struct(&p2, NULL, NULL);
         wlen = 0; wbuf[0] = 0;
         p2 = png_create_write_struct(vers[v], NULL, err_cb, warn_cb);
         sprintf(line, "wver '%s' -> %s flags=%x mode=%x", vers[v] ? vers[v] : "(null)", p2 ? "ok" : "null",
            p2 ? p2->flags : 0, p2 ? p2->mode : 0);
         flushmsgs(line);
         emit(line);
         if (p2) png_destroy_write_struct(&p2, NULL);
      }
   }
   /* set_option */
   for (i = 0; i < 20000; ++i)
   {
      int opt = (int)(rnd() % 22) - 3, on = (int)(rnd() % 3);
      int r = png_set_option(png, opt, on);
      sprintf(line, "opt %d %d -> %d options=%x", opt, on, r, png->options);
      emit(line);
   }
   /* set_sig_bytes */
   for (i = 0; i < 40; ++i)
   {
      int n = i - 15, err = 0;
      TRY(png) png_set_sig_bytes(png, n); else err = 1;
      sprintf(line, "sigbytes %d -> %d err=%d", n, png->sig_bytes, err);
      flushmsgs(line);
      emit(line);
   }
   /* zstream_error */
   for (i = -9; i < 5; ++i)
   {
      png->zstream.msg = NULL;
      png_zstream_error(png, i);
      sprintf(line, "zerr %d -> %s", i, png->zstream.msg);
      emit(line);
      png_zstream_error(png, i == 0 ? 1 : 0);
      sprintf(line, "zerr_keep %d -> %s", i, png->zstream.msg);
      emit(line);
   }
   /* strings */
   sprintf(line, "copyright=%s", png_get_copyright(png)); emit(line);
   sprintf(line, "libver=%s hdrver=%s hdrversion=%s num=%u", png_get_libpng_ver(png), png_get_header_ver(png),
      png_get_header_version(png), (unsigned)png_access_version_number());
   emit(line);
   /* handle_as_unknown */
   for (i = 0; i < 3000; ++i)
   {
      int n = (int)(rnd() % 6), k, r;
      png_byte name[5];
      free(png->chunk_list);
      png->chunk_list = NULL;
      png->num_chunk_list = 0;
      if (n > 0)
      {
         png->chunk_list = (png_bytep)malloc(5 * (size_t)n);
         for (k = 0; k < n; ++k)
         {
            png->chunk_list[5 * k + 0] = (png_byte)("abAB"[rnd() % 4]);
            png->chunk_list[5 * k + 1] = 'x';
            png->chunk_list[5 * k + 2] = 'y';
            png->chunk_list[5 * k + 3] = (png_byte)("ab"[rnd() % 2]);
            png->chunk_list[5 * k + 4] = (png_byte)(1 + rnd() % 3);
         }
         png->num_chunk_list = n;
      }
      name[0] = (png_byte)("abAB"[rnd() % 4]); name[1] = 'x'; name[2] = 'y'; name[3] = (png_byte)("ab"[rnd() % 2]);
      name[4] = 0;
      r = png_handle_as_unknown(png, name);
      sprintf(line, "unk n=%d %s -> %d", n, name, r);
      {
         png_uint_32 cn = ((png_uint_32)name[0] << 24) | ((png_uint_32)name[1] << 16) | ((png_uint_32)name[2] << 8) | name[3];
         sprintf(line + strlen(line), " chunk %d", png_chunk_unknown_handling(png, cn));
      }
      for (k = 0; k < n; ++k) sprintf(line + strlen(line), " %.4s=%d", png->chunk_list + 5 * k, png->chunk_list[5 * k + 4]);
      emit(line);
   }
   free(png->chunk_list); png->chunk_list = NULL; png->num_chunk_list = 0;
   /* crc */
   for (i = 0; i < 20000; ++i)
   {
      png_byte data[40];
      size_t len = rnd() % 40, k;
      png_uint_32 names[] = {png_IDAT, png_tEXt, png_IHDR, png_gAMA};
      for (k = 0; k < len; ++k) data[k] = (png_byte)rnd();
      png->chunk_name = names[rnd() % 4];
      png->flags = (png_uint_32)(rnd() & 0xfff00);
      png_reset_crc(png);
      png_calculate_crc(png, data, len);
      png_calculate_crc(png, data, len / 2);
      sprintf(line, "crc name=%08x flags=%x len=%zu -> %08x", png->chunk_name, png->flags, len, png->crc);
      emit(line);
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_gtable(void)
{
   int i;
   static const int32_t gm[] = {0, 22000, 45455, 100000, 55000, 220000, 100001, 150000, 1000, 400000};
   static const png_uint_32 trs[] = {0, PNG_COMPOSE, PNG_RGB_TO_GRAY, PNG_COMPOSE | PNG_RGB_TO_GRAY, PNG_16_TO_8,
      PNG_SCALE_16_TO_8, PNG_16_TO_8 | PNG_COMPOSE, PNG_SCALE_16_TO_8 | PNG_RGB_TO_GRAY,
      PNG_SCALE_16_TO_8 | PNG_COMPOSE | PNG_RGB_TO_GRAY};
   png_structp png = mk(1);
   sec_begin("build_gamma_table");
   rs = 0x9191;
   for (i = 0; i < 120; ++i)
   {
      int bd = (rnd() & 1) ? 16 : 8, again = (int)(rnd() % 4 == 0), pass;
      char line[8192];
      uint64_t h = 0xcbf29ce484222325ULL;
      int err = 0;
      png->bit_depth = (png_byte)bd;
      png->color_type = (png_byte)((rnd() & 1) ? 2 : 0);
      png->sig_bit.red = (png_byte)(rnd() % 3 == 0 ? rnd() % 17 : 0);
      png->sig_bit.green = (png_byte)(rnd() % 3 == 0 ? rnd() % 17 : 0);
      png->sig_bit.blue = (png_byte)(rnd() % 3 == 0 ? rnd() % 17 : 0);
      png->sig_bit.gray = (png_byte)(rnd() % 2 == 0 ? rnd() % 17 : 0);
      png->transformations = trs[rnd() % 9];
      png->file_gamma = gm[rnd() % 10];
      png->screen_gamma = gm[rnd() % 10];
      for (pass = 0; pass < 1 + again; ++pass)
      {
         TRY(png) png_build_gamma_table(png, bd); else err = 1;
      }
      {
#define HT(x) do { h ^= (uint64_t)(x); h *= 0x100000001b3ULL; } while (0)
         int t, j, n;
         if (png->gamma_table) { HT(1); for (j = 0; j < 256; ++j) HT(png->gamma_table[j]); }
         if (png->gamma_to_1) { HT(2); for (j = 0; j < 256; ++j) HT(png->gamma_to_1[j]); }
         if (png->gamma_from_1) { HT(3); for (j = 0; j < 256; ++j) HT(png->gamma_from_1[j]); }
         n = 1 << (8 - png->gamma_shift);
         if (png->gamma_16_table) { HT(4); for (t = 0; t < n; ++t) for (j = 0; j < 256; ++j) HT(png->gamma_16_table[t][j]); }
         if (png->gamma_16_to_1) { HT(5); for (t = 0; t < n; ++t) for (j = 0; j < 256; ++j) HT(png->gamma_16_to_1[t][j]); }
         if (png->gamma_16_from_1) { HT(6); for (t = 0; t < n; ++t) for (j = 0; j < 256; ++j) HT(png->gamma_16_from_1[t][j]); }
      }
      sprintf(line, "bd=%d ct=%d sig=%d,%d,%d,%d tr=%x fg=%d sg=%d again=%d shift=%d err=%d h=%016llx", bd, png->color_type,
         png->sig_bit.red, png->sig_bit.green, png->sig_bit.blue, png->sig_bit.gray, png->transformations,
         png->file_gamma, png->screen_gamma, again, png->gamma_shift, err, (unsigned long long)h);
      flushmsgs(line);
      emit(line);
      png_destroy_gamma_table(png);
      png->gamma_shift = 0;
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_rgbcoef(void)
{
   int i;
   static const png_xy srgb = {64000, 33000, 30000, 60000, 15000, 6000, 31270, 32900};
   png_structp png = mk(1);
   sec_begin("rgb_coefficients");
   rs = 0xa1a1;
   for (i = 0; i < 100000; ++i)
   {
      char line[8192];
      int err = 0, k;
      int32_t *f = (int32_t *)&png->chromaticities;
      png->chromaticities = srgb;
      if (i % 3 != 0)
         for (k = 0; k < 8; ++k) f[k] = pickxy();
      else
         { uint64_t ix = rnd() % 8; int32_t dv = (int32_t)(rnd() % 30000) - 15000; f[ix] += dv; }
      png->chunks = 0;
      if (rnd() % 3 == 0) png_file_add_chunk(png, PNG_INDEX_mDCV);
      if (rnd() % 3 == 0) png_file_add_chunk(png, PNG_INDEX_sRGB);
      if (rnd() % 2 == 0) png_file_add_chunk(png, PNG_INDEX_cHRM);
      png->rgb_to_gray_coefficients_set = (png_byte)(rnd() % 8 == 0);
      png->rgb_to_gray_red_coeff = 0; png->rgb_to_gray_green_coeff = 0;
      TRY(png) png_set_rgb_coefficients(png); else err = 1;
      sprintf(line, "xy %d %d %d %d %d %d %d %d chunks=%x set=%d -> %u %u err=%d", f[0], f[1], f[2], f[3], f[4], f[5], f[6],
         f[7], png->chunks, png->rgb_to_gray_coefficients_set, png->rgb_to_gray_red_coeff, png->rgb_to_gray_green_coeff, err);
      flushmsgs(line);
      emit(line);
   }
   png_destroy_read_struct(&png, NULL, NULL);
   sec_end();
}

static void sec_srgb(void)
{
   int i;
   uint64_t h = 0xcbf29ce484222325ULL;
   char line[8192];
   sec_begin("srgb_tables");
   for (i = 0; i < 256; ++i) { h ^= png_sRGB_table[i]; h *= 0x100000001b3ULL; }
   for (i = 0; i < 512; ++i) { h ^= png_sRGB_base[i]; h *= 0x100000001b3ULL; h ^= png_sRGB_delta[i]; h *= 0x100000001b3ULL; }
   sprintf(line, "tables %016llx", (unsigned long long)h);
   emit(line);
   sec_end();
}

static void sec_pal(void)
{
   int bd;
   char line[8192];
   sec_begin("grayscale_palette");
   for (bd = -1; bd <= 17; ++bd)
   {
      png_color pal[256];
      uint64_t h = 0xcbf29ce484222325ULL;
      int i;
      memset(pal, 0x77, sizeof pal);
      png_build_grayscale_palette(bd, pal);
      for (i = 0; i < 256; ++i) { h ^= pal[i].red; h *= 0x100000001b3ULL; h ^= pal[i].green; h *= 0x100000001b3ULL; h ^= pal[i].blue; h *= 0x100000001b3ULL; }
      sprintf(line, "bd=%d h=%016llx", bd, (unsigned long long)h);
      emit(line);
   }
   sec_end();
}

int main(int argc, char **argv)
{
   if (argc > 1 && strcmp(argv[1], "-v") == 0) verbose = 1;
   sec_muldiv();
   sec_recip();
   sec_gamma();
#ifndef PNG_FLOATING_ARITHMETIC_SUPPORTED
   sec_logexp();
#endif
   sec_checkfp();
   sec_ascii_fp();
   sec_ascii_fixed();
   sec_fixed();
   sec_xy();
   sec_ihdr();
   sec_icc();
   sec_misc();
   sec_gtable();
   sec_rgbcoef();
   sec_srgb();
   sec_pal();
   return 0;
}
