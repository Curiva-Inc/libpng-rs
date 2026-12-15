/* zdrv.c -- differential-test driver around the ORIGINAL zlib 1.3.1 C code (compiled by tests/support/mod.rs).
 * Reads a script of operations from stdin, executes them on z_stream / gzFile slots, writes one response per op to
 * stdout.  The Rust side executes the same script against rs-zlib and compares the responses byte for byte.
 *
 * request : repeated { u8 code; u8 slot; i64 args[6]; u32 bloblen; u8 blob[bloblen] }  (little endian)
 * response: repeated { i64 ret; u32 nextra; i64 extra[nextra]; u32 datalen; u8 data[]; u32 msglen; u8 msg[] }
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include "zlib.h"

#define NS 16
static z_stream ds[NS], is[NS];
static int dlive[NS], ilive[NS];
static gz_header dhead[NS], ihead[NS];
static unsigned char *ihx[NS], *ihn[NS], *ihc[NS];
static gzFile gz[NS];
static unsigned char *dhx[NS];

static unsigned char *ibuf;
static size_t ilen, ipos;

static void rd(void *p, size_t n) {
    if (ipos + n > ilen) { fprintf(stderr, "short request\n"); exit(2); }
    memcpy(p, ibuf + ipos, n); ipos += n;
}

typedef struct { unsigned char *p; size_t n, cap; } buf_t;
static void bput(buf_t *b, const void *d, size_t n) {
    if (b->n + n > b->cap) { b->cap = (b->n + n) * 2 + 64; b->p = realloc(b->p, b->cap); }
    memcpy(b->p + b->n, d, n); b->n += n;
}
static void pi64(buf_t *b, int64_t v) { bput(b, &v, 8); }
static void pu32(buf_t *b, uint32_t v) { bput(b, &v, 4); }

static buf_t outb;

static void respond(int64_t ret, int nextra, const int64_t *extra, const void *data, uint32_t dlen, const char *msg) {
    pi64(&outb, ret);
    pu32(&outb, (uint32_t)nextra);
    for (int i = 0; i < nextra; i++) pi64(&outb, extra[i]);
    pu32(&outb, dlen);
    if (dlen) bput(&outb, data, dlen);
    uint32_t ml = msg ? (uint32_t)strlen(msg) : 0;
    pu32(&outb, ml);
    if (ml) bput(&outb, msg, ml);
}

/* inflateBack callbacks */
struct bdesc { const unsigned char *in; size_t len, pos, chunk; buf_t out; };
static unsigned back_in(void *d, unsigned char **buf) {
    struct bdesc *b = d;
    size_t n = b->len - b->pos;
    if (n == 0) return 0;
    if (b->chunk && n > b->chunk) n = b->chunk;
    *buf = (unsigned char *)b->in + b->pos;
    b->pos += n;
    return (unsigned)n;
}
static int back_out(void *d, unsigned char *buf, unsigned len) {
    struct bdesc *b = d;
    bput(&b->out, buf, len);
    return 0;
}

static void hdr_dump(buf_t *d, gz_header *h, unsigned char *ex, unsigned char *nm, unsigned char *cm, unsigned exmax, unsigned nmmax, unsigned cmmax) {
    int64_t v[6] = { h->text, (int64_t)h->time, h->xflags, h->os, h->hcrc, h->done };
    for (int i = 0; i < 6; i++) pi64(d, v[i]);
    pi64(d, h->extra_len);
    unsigned en = h->extra_len < exmax ? h->extra_len : exmax;
    if (!ex) en = 0;
    pu32(d, en); if (en) bput(d, ex, en);
    unsigned n = nm ? (unsigned)strnlen((char *)nm, nmmax) : 0;
    pu32(d, n); if (n) bput(d, nm, n);
    n = cm ? (unsigned)strnlen((char *)cm, cmmax) : 0;
    pu32(d, n); if (n) bput(d, cm, n);
}

int main(void) {
    size_t cap = 1 << 16;
    ibuf = malloc(cap);
    size_t got;
    while ((got = fread(ibuf + ilen, 1, cap - ilen, stdin)) > 0) {
        ilen += got;
        if (ilen == cap) { cap *= 2; ibuf = realloc(ibuf, cap); }
    }
    while (ipos < ilen) {
        unsigned char code, slot;
        int64_t a[6];
        uint32_t bl;
        rd(&code, 1); rd(&slot, 1); rd(a, sizeof a); rd(&bl, 4);
        unsigned char *blob = malloc(bl ? bl : 1);
        if (bl) rd(blob, bl);
        slot %= NS;
        z_stream *d = &ds[slot], *i = &is[slot];
        int64_t ex[8];
        switch (code) {
        case 1: /* DINIT */
            memset(d, 0, sizeof *d);
            ex[0] = deflateInit2(d, (int)a[0], (int)a[1], (int)a[2], (int)a[3], (int)a[4]);
            dlive[slot] = ex[0] == Z_OK;
            respond(ex[0], 0, ex, NULL, 0, d->msg);
            break;
        case 2: { /* DDEFL: a0 avail_out, a1 flush */
            unsigned char *out = malloc(a[0] ? a[0] : 1);
            d->next_in = blob; d->avail_in = bl; d->next_out = out; d->avail_out = (uInt)a[0];
            int r = deflate(d, (int)a[1]);
            ex[0] = bl - d->avail_in; ex[1] = a[0] - d->avail_out;
            ex[2] = d->total_in; ex[3] = d->total_out; ex[4] = d->adler; ex[5] = d->data_type;
            respond(r, 6, ex, out, (uint32_t)ex[1], d->msg);
            free(out);
            break; }
        case 3: { /* DPARAMS: a0 level a1 strategy a2 avail_out, blob input */
            unsigned char *out = malloc(a[2] ? a[2] : 1);
            d->next_in = blob; d->avail_in = bl; d->next_out = out; d->avail_out = (uInt)a[2];
            int r = deflateParams(d, (int)a[0], (int)a[1]);
            ex[0] = bl - d->avail_in; ex[1] = a[2] - d->avail_out;
            ex[2] = d->total_in; ex[3] = d->total_out; ex[4] = d->adler; ex[5] = d->data_type;
            respond(r, 6, ex, out, (uint32_t)ex[1], d->msg);
            free(out);
            break; }
        case 4: ex[0] = deflateSetDictionary(d, blob, bl); ex[1] = d->adler; respond(ex[0], 1, ex + 1, NULL, 0, d->msg); break;
        case 5: { unsigned char dict[32768]; uInt dl = 0;
            int r = deflateGetDictionary(d, dict, &dl);
            respond(r, 0, ex, dict, dl, NULL); break; }
        case 6: ex[0] = deflateTune(d, (int)a[0], (int)a[1], (int)a[2], (int)a[3]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 7: ex[0] = deflatePrime(d, (int)a[0], (int)a[1]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 8: ex[0] = deflateReset(d); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 9: ex[0] = deflateResetKeep(d); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 10: ex[0] = (int64_t)deflateBound(d, (uLong)a[0]); respond(0, 1, ex, NULL, 0, NULL); break;
        case 11: { unsigned p; int b; int r = deflatePending(d, &p, &b); ex[0] = p; ex[1] = b; respond(r, 2, ex, NULL, 0, NULL); break; }
        case 12: { z_stream *dst = &ds[a[0] % NS]; memset(dst, 0, sizeof *dst);
            int r = deflateCopy(dst, d); dlive[a[0] % NS] = r == Z_OK; respond(r, 0, ex, NULL, 0, NULL); break; }
        case 13: { int r = deflateEnd(d); dlive[slot] = 0; respond(r, 0, ex, NULL, 0, NULL); break; }
        case 14: { /* DSETHEADER: blob = text i32,time u64,xflags i32,os i32,hcrc i32, then 3 x (u8 present,u32 len,bytes) */
            unsigned char *p = blob; gz_header *h = &dhead[slot]; memset(h, 0, sizeof *h);
            int32_t t, xf, os, hc; uint64_t tm;
            memcpy(&t, p, 4); p += 4; memcpy(&tm, p, 8); p += 8; memcpy(&xf, p, 4); p += 4; memcpy(&os, p, 4); p += 4; memcpy(&hc, p, 4); p += 4;
            h->text = t; h->time = (uLong)tm; h->xflags = xf; h->os = os; h->hcrc = hc;
            for (int k = 0; k < 3; k++) {
                unsigned char present = *p++; uint32_t n; memcpy(&n, p, 4); p += 4;
                unsigned char *copy = NULL;
                if (present) { copy = malloc(n + 1); memcpy(copy, p, n); copy[n] = 0; }
                p += n;
                if (k == 0) { h->extra = copy; h->extra_len = n; dhx[slot] = copy; }
                else if (k == 1) h->name = copy; else h->comment = copy;
            }
            ex[0] = deflateSetHeader(d, h); respond(ex[0], 0, ex, NULL, 0, NULL); break; }
        case 20: memset(i, 0, sizeof *i); ex[0] = inflateInit2(i, (int)a[0]); ilive[slot] = ex[0] == Z_OK; respond(ex[0], 0, ex, NULL, 0, i->msg); break;
        case 21: { /* IINFL a0 avail_out a1 flush */
            unsigned char *out = malloc(a[0] ? a[0] : 1);
            i->next_in = blob; i->avail_in = bl; i->next_out = out; i->avail_out = (uInt)a[0];
            int r = inflate(i, (int)a[1]);
            ex[0] = bl - i->avail_in; ex[1] = a[0] - i->avail_out;
            ex[2] = i->total_in; ex[3] = i->total_out; ex[4] = i->adler; ex[5] = i->data_type;
            respond(r, 6, ex, out, (uint32_t)ex[1], i->msg);
            free(out);
            break; }
        case 22: ex[0] = inflateSetDictionary(i, blob, bl); respond(ex[0], 0, ex, NULL, 0, i->msg); break;
        case 23: { unsigned char *dict = malloc(32769); uInt dl = 0; int r = inflateGetDictionary(i, dict, &dl);
            ex[0] = dl; respond(r, 1, ex, dict, dl, NULL); free(dict); break; }
        case 24: { i->next_in = blob; i->avail_in = bl; int r = inflateSync(i); ex[0] = bl - i->avail_in; ex[1] = i->total_in;
            respond(r, 2, ex, NULL, 0, i->msg); break; }
        case 25: ex[0] = inflateReset(i); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 26: ex[0] = inflateReset2(i, (int)a[0]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 27: ex[0] = inflatePrime(i, (int)a[0], (int)a[1]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 28: ex[0] = inflateMark(i); respond(0, 1, ex, NULL, 0, NULL); break;
        case 29: ex[0] = inflateCodesUsed(i); respond(0, 1, ex, NULL, 0, NULL); break;
        case 30: ex[0] = inflateValidate(i, (int)a[0]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 31: ex[0] = inflateSyncPoint(i); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 32: { z_stream *dst = &is[a[0] % NS]; memset(dst, 0, sizeof *dst);
            int r = inflateCopy(dst, i); ilive[a[0] % NS] = r == Z_OK; respond(r, 0, ex, NULL, 0, NULL); break; }
        case 33: { int r = inflateEnd(i); ilive[slot] = 0; respond(r, 0, ex, NULL, 0, NULL); break; }
        case 34: { /* IGETHEADER: a0 extra_max a1 name_max a2 comm_max */
            gz_header *h = &ihead[slot]; memset(h, 0, sizeof *h);
            ihx[slot] = calloc(a[0] + 1, 1); ihn[slot] = calloc(a[1] + 1, 1); ihc[slot] = calloc(a[2] + 1, 1);
            h->extra = ihx[slot]; h->extra_max = (uInt)a[0]; h->name = ihn[slot]; h->name_max = (uInt)a[1];
            h->comment = ihc[slot]; h->comm_max = (uInt)a[2];
            ex[0] = inflateGetHeader(i, h); respond(ex[0], 0, ex, NULL, 0, NULL); break; }
        case 35: { buf_t b = {0}; hdr_dump(&b, &ihead[slot], ihx[slot], ihn[slot], ihc[slot], ihead[slot].extra_max, ihead[slot].name_max, ihead[slot].comm_max);
            respond(0, 0, ex, b.p, (uint32_t)b.n, NULL); free(b.p); break; }
        case 36: ex[0] = inflateUndermine(i, (int)a[0]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 40: ex[0] = (int64_t)crc32((uLong)a[0], blob, bl); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 41: ex[0] = (int64_t)adler32((uLong)a[0], blob, bl); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 42: ex[0] = (int64_t)crc32_combine((uLong)a[0], (uLong)a[1], (z_off_t)a[2]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 43: ex[0] = (int64_t)adler32_combine((uLong)a[0], (uLong)a[1], (z_off_t)a[2]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 44: ex[0] = (int64_t)crc32_combine_gen((z_off_t)a[0]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 45: ex[0] = (int64_t)crc32_combine_op((uLong)a[0], (uLong)a[1], (uLong)a[2]); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 46: ex[0] = (int64_t)crc32_z((uLong)a[0], blob, bl); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 47: ex[0] = (int64_t)adler32_z((uLong)a[0], blob, bl); respond(ex[0], 0, ex, NULL, 0, NULL); break;
        case 50: { uLongf dl = (uLongf)a[1]; unsigned char *out = malloc(dl ? dl : 1);
            int r = compress2(out, &dl, blob, bl, (int)a[0]); ex[0] = dl; respond(r, 1, ex, out, (uint32_t)dl, NULL); free(out); break; }
        case 51: { uLongf dl = (uLongf)a[0]; uLong sl = bl; unsigned char *out = malloc(dl ? dl : 1);
            int r = uncompress2(out, &dl, blob, &sl); ex[0] = dl; ex[1] = sl; respond(r, 2, ex, out, (uint32_t)dl, NULL); free(out); break; }
        case 52: ex[0] = (int64_t)compressBound((uLong)a[0]); respond(0, 1, ex, NULL, 0, NULL); break;
        case 53: { /* INFBACK a0 winbits a1 chunk */
            z_stream s; unsigned char *win = calloc(32768, 1); /* zeroed: zlib's inflateBack can copy a match from the not yet written part of the window, which is then whatever the caller's buffer held */ memset(&s, 0, sizeof s);
            struct bdesc b; memset(&b, 0, sizeof b); b.in = blob; b.len = bl; b.chunk = (size_t)a[1];
            int r = inflateBackInit(&s, (int)a[0], win);
            if (r != Z_OK) { respond(r, 0, ex, NULL, 0, NULL); free(win); break; }
            r = inflateBack(&s, back_in, &b, back_out, &b);
            ex[0] = s.avail_in; ex[1] = s.next_in == NULL;
            respond(r, 2, ex, b.out.p, (uint32_t)b.out.n, s.msg);
            inflateBackEnd(&s); free(win); free(b.out.p); break; }
        case 54: ex[0] = zlibCompileFlags(); respond(0, 1, ex, NULL, 0, zlibVersion()); break;
        case 55: respond(0, 0, ex, NULL, 0, zError((int)a[0])); break;
        /* gz ops: after each op the response carries extra[0] = errnum and msg = gzerror() */
#define GZR(r, data, dl) do { int en = 0; const char *m = gz[slot] ? gzerror(gz[slot], &en) : ""; ex[0] = en; respond(r, 1, ex, data, dl, m); } while (0)
        case 60: { const char *path = (char *)blob; const char *mode = path + strlen(path) + 1; gz[slot] = gzopen(path, mode); ex[0] = 0; respond(gz[slot] != NULL, 0, ex, NULL, 0, NULL); break; }
        case 61: { int r = gzwrite(gz[slot], blob, bl); GZR(r, NULL, 0); break; }
        case 62: { unsigned char *out = malloc(a[0] ? a[0] : 1); int r = gzread(gz[slot], out, (unsigned)a[0]); GZR(r, out, r > 0 ? (uint32_t)r : 0); free(out); break; }
        case 63: { int r = gzputc(gz[slot], (int)a[0]); GZR(r, NULL, 0); break; }
        case 64: { char *s = malloc(bl + 1); memcpy(s, blob, bl); s[bl] = 0; int r = gzputs(gz[slot], s); GZR(r, NULL, 0); free(s); break; }
        case 65: { char *s = malloc(bl + 1); memcpy(s, blob, bl); s[bl] = 0; int r = gzprintf(gz[slot], "%s", s); GZR(r, NULL, 0); free(s); break; }
        case 66: { int r = gzflush(gz[slot], (int)a[0]); GZR(r, NULL, 0); break; }
        case 67: { int r = gzsetparams(gz[slot], (int)a[0], (int)a[1]); GZR(r, NULL, 0); break; }
        case 68: { int64_t r = gzseek64(gz[slot], (z_off64_t)a[0], (int)a[1]); GZR(r, NULL, 0); break; }
        case 69: { int64_t r = gztell64(gz[slot]); GZR(r, NULL, 0); break; }
        case 70: { int64_t r = gzoffset64(gz[slot]); GZR(r, NULL, 0); break; }
        case 71: { int r = gzeof(gz[slot]); GZR(r, NULL, 0); break; }
        case 72: { int r = gzdirect(gz[slot]); GZR(r, NULL, 0); break; }
        case 73: { int r = gzgetc(gz[slot]); GZR(r, NULL, 0); break; }
        case 74: { int r = gzungetc((int)a[0], gz[slot]); GZR(r, NULL, 0); break; }
        case 75: { char *out = calloc(a[0] > 0 ? a[0] : 1, 1); char *r = gzgets(gz[slot], out, (int)a[0]);
            size_t n = 0;
            if (r) { /* length including embedded NULs is not recoverable; the Rust side only compares strlen */ n = strlen(out); }
            GZR(r != NULL, out, (uint32_t)n); free(out); break; }
        case 76: { int r = gzrewind(gz[slot]); GZR(r, NULL, 0); break; }
        case 77: { int r = gzbuffer(gz[slot], (unsigned)a[0]); GZR(r, NULL, 0); break; }
        case 78: { int r = gzclose(gz[slot]); ex[0] = 0; respond(r, 1, ex, NULL, 0, NULL); gz[slot] = NULL; break; }
        case 79: { int r = gzclose_r(gz[slot]); ex[0] = 0; respond(r, 1, ex, NULL, 0, NULL); break; }
        case 80: { int r = gzclose_w(gz[slot]); ex[0] = 0; respond(r, 1, ex, NULL, 0, NULL); break; }
        case 81: { gzclearerr(gz[slot]); GZR(0, NULL, 0); break; }
        case 82: { unsigned char *out = malloc(a[0] * a[1] + 1); size_t r = gzfread(out, (size_t)a[0], (size_t)a[1], gz[slot]); GZR((int64_t)r, out, (uint32_t)(r * a[0])); free(out); break; }
        case 83: { size_t r = gzfwrite(blob, (size_t)a[0], (size_t)a[1], gz[slot]); GZR((int64_t)r, NULL, 0); break; }
        default: fprintf(stderr, "bad op %d\n", code); return 2;
        }
        free(blob);
    }
    fwrite(outb.p, 1, outb.n, stdout);
    return 0;
}
