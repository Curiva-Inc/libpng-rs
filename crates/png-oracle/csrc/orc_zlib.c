// Flat C shim over the ORIGINAL zlib 1.3.1 (built with Z_PREFIX) for differential tests (test-only).
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include "zlib.h"

typedef struct { z_stream strm; gz_header head; uint8_t* extra; char* name; char* comment; } OrczStream;

OrczStream* orcz_deflate_new(int level, int method, int wbits, int mem_level, int strategy, int* err) {
  OrczStream* s = (OrczStream*)calloc(1, sizeof(*s));
  *err = deflateInit2(&s->strm, level, method, wbits, mem_level, strategy);
  if (*err != Z_OK) { free(s); return NULL; }
  return s;
}
int orcz_deflate_set_dictionary(OrczStream* s, const uint8_t* d, unsigned n) { return deflateSetDictionary(&s->strm, d, n); }
int orcz_deflate_get_dictionary(OrczStream* s, uint8_t* d, unsigned* n) { uInt l = 0; int r = deflateGetDictionary(&s->strm, d, &l); *n = l; return r; }
int orcz_deflate_params(OrczStream* s, int level, int strategy, const uint8_t* in, unsigned inlen, uint8_t* out,
                      unsigned outcap, unsigned* used_in, unsigned* used_out) {
  int r;
  s->strm.next_in = (Bytef*)in; s->strm.avail_in = inlen;
  s->strm.next_out = out; s->strm.avail_out = outcap;
  r = deflateParams(&s->strm, level, strategy);
  *used_in = inlen - s->strm.avail_in;
  *used_out = outcap - s->strm.avail_out;
  return r;
}
int orcz_deflate_end_ret(OrczStream* s) { int r = deflateEnd(&s->strm); free(s->extra); free(s->name); free(s->comment); free(s); return r; }
// has_* flags: 0 = field absent (NULL pointer in the C header)
int orcz_deflate_set_header(OrczStream* s, int text, unsigned long time, int os, int hcrc, int has_extra,
                          const uint8_t* extra, unsigned extra_len, int has_name, const char* name, int has_comment,
                          const char* comment) {
  memset(&s->head, 0, sizeof(s->head));
  s->head.text = text; s->head.time = time; s->head.os = os; s->head.hcrc = hcrc;
  if (has_extra) {
    s->extra = (uint8_t*)calloc(1, (size_t)extra_len + 1);
    memcpy(s->extra, extra, extra_len);
    s->head.extra = s->extra; s->head.extra_len = extra_len;
  }
  if (has_name) { s->name = strdup(name); s->head.name = (Bytef*)s->name; }
  if (has_comment) { s->comment = strdup(comment); s->head.comment = (Bytef*)s->comment; }
  return deflateSetHeader(&s->strm, &s->head);
}
int orcz_deflate_tune(OrczStream* s, int g, int l, int n, int c) { return deflateTune(&s->strm, g, l, n, c); }
int orcz_deflate_reset(OrczStream* s) { return deflateReset(&s->strm); }
int orcz_deflate_prime(OrczStream* s, int bits, int value) { return deflatePrime(&s->strm, bits, value); }
int orcz_deflate_pending(OrczStream* s, unsigned* pending, int* bits) { return deflatePending(&s->strm, pending, bits); }
unsigned long orcz_deflate_bound(OrczStream* s, unsigned long n) { return deflateBound(&s->strm, n); }
OrczStream* orcz_deflate_copy(OrczStream* s, int* err) {
  OrczStream* d = (OrczStream*)calloc(1, sizeof(*d));
  *err = deflateCopy(&d->strm, &s->strm);
  if (*err != Z_OK) { free(d); return NULL; }
  return d;
}
int orcz_deflate(OrczStream* s, const uint8_t* in, unsigned inlen, uint8_t* out, unsigned outcap, int flush,
               unsigned* used_in, unsigned* used_out) {
  int r;
  s->strm.next_in = (Bytef*)in; s->strm.avail_in = inlen;
  s->strm.next_out = out; s->strm.avail_out = outcap;
  r = deflate(&s->strm, flush);
  *used_in = inlen - s->strm.avail_in;
  *used_out = outcap - s->strm.avail_out;
  return r;
}
unsigned long orcz_total_in(OrczStream* s) { return s->strm.total_in; }
unsigned long orcz_total_out(OrczStream* s) { return s->strm.total_out; }
unsigned long orcz_adler(OrczStream* s) { return s->strm.adler; }
int orcz_data_type(OrczStream* s) { return s->strm.data_type; }
const char* orcz_msg(OrczStream* s) { return s->strm.msg; }
int orcz_deflate_end(OrczStream* s) { int r = deflateEnd(&s->strm); free(s); return r; }

OrczStream* orcz_inflate_new(int wbits, int* err) {
  OrczStream* s = (OrczStream*)calloc(1, sizeof(*s));
  *err = inflateInit2(&s->strm, wbits);
  if (*err != Z_OK) { free(s); return NULL; }
  return s;
}
int orcz_inflate(OrczStream* s, const uint8_t* in, unsigned inlen, uint8_t* out, unsigned outcap, int flush,
               unsigned* used_in, unsigned* used_out) {
  int r;
  s->strm.next_in = (Bytef*)in; s->strm.avail_in = inlen;
  s->strm.next_out = out; s->strm.avail_out = outcap;
  r = inflate(&s->strm, flush);
  *used_in = inlen - s->strm.avail_in;
  *used_out = outcap - s->strm.avail_out;
  return r;
}
int orcz_inflate_set_dictionary(OrczStream* s, const uint8_t* d, unsigned n) { return inflateSetDictionary(&s->strm, d, n); }
int orcz_inflate_get_dictionary(OrczStream* s, uint8_t* d, unsigned* n) { uInt l = 0; int r = inflateGetDictionary(&s->strm, d, &l); *n = l; return r; }
int orcz_inflate_sync(OrczStream* s, const uint8_t* in, unsigned inlen, unsigned* used_in) {
  int r;
  s->strm.next_in = (Bytef*)in; s->strm.avail_in = inlen;
  r = inflateSync(&s->strm);
  *used_in = inlen - s->strm.avail_in;
  return r;
}
int orcz_inflate_reset(OrczStream* s) { return inflateReset(&s->strm); }
int orcz_inflate_reset2(OrczStream* s, int wbits) { return inflateReset2(&s->strm, wbits); }
int orcz_inflate_prime(OrczStream* s, int bits, int value) { return inflatePrime(&s->strm, bits, value); }
long orcz_inflate_mark(OrczStream* s) { return inflateMark(&s->strm); }
int orcz_inflate_validate(OrczStream* s, int check) { return inflateValidate(&s->strm, check); }
unsigned long orcz_inflate_codes_used(OrczStream* s) { return inflateCodesUsed(&s->strm); }
int orcz_inflate_sync_point(OrczStream* s) { return inflateSyncPoint(&s->strm); }
OrczStream* orcz_inflate_copy(OrczStream* s, int* err) {
  OrczStream* d = (OrczStream*)calloc(1, sizeof(*d));
  *err = inflateCopy(&d->strm, &s->strm);
  if (*err != Z_OK) { free(d); return NULL; }
  return d;
}
int orcz_inflate_end(OrczStream* s) { int r = inflateEnd(&s->strm); free(s); return r; }

int orcz_compress2(uint8_t* dst, unsigned long* dstlen, const uint8_t* src, unsigned long n, int level) {
  uLongf l = *dstlen; int r = compress2(dst, &l, src, n, level); *dstlen = l; return r;
}
unsigned long orcz_compress_bound(unsigned long n) { return compressBound(n); }
int orcz_uncompress2(uint8_t* dst, unsigned long* dstlen, const uint8_t* src, unsigned long* srclen) {
  uLongf l = *dstlen; uLong sl = *srclen; int r = uncompress2(dst, &l, src, &sl); *dstlen = l; *srclen = sl; return r;
}
unsigned long orcz_crc32(unsigned long crc, const uint8_t* d, unsigned n) { return crc32(crc, d, n); }
unsigned long orcz_crc32_combine(unsigned long a, unsigned long b, long len2) { return crc32_combine(a, b, len2); }
unsigned long orcz_adler32(unsigned long a, const uint8_t* d, unsigned n) { return adler32(a, d, n); }
unsigned long orcz_adler32_combine(unsigned long a, unsigned long b, long len2) { return adler32_combine(a, b, len2); }
const char* orcz_zlib_version(void) { return zlibVersion(); }
