/* apicheck.c -- exercises the whole zlib.h API with deterministic inputs and prints fingerprints of every result.
 * The output of the build against the C zlib and of the build against zlib-capi must be byte-identical. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <unistd.h>
#include <stdarg.h>
#include "common.h"

#define P(...) printf(__VA_ARGS__)
static const char *S(const char *s) { return s ? s : "(null)"; }
static void HB(const char *tag, const void *p, size_t n) {
    P("%s: len=%zu fnv=%016llx\n", tag, n, fnv(FNV0, p, n));
}

#define VER ZLIB_VERSION, (int)sizeof(z_stream)

static void sect_misc(void) {
    P("== misc\n");
    P("version=%s num=%x flags=%lx\n", zlibVersion(), ZLIB_VERNUM, zlibCompileFlags());
    for (int e = -7; e <= 3; e++) P("zError(%d)=\"%s\"\n", e, S(zError(e)));
    unsigned long n[] = {0, 1, 100, 4095, 4096, 1000000, 123456789UL, 0xffffffffUL};
    for (unsigned i = 0; i < sizeof n / sizeof n[0]; i++) P("compressBound(%lu)=%lu\n", n[i], compressBound(n[i]));
    const z_crc_t *t = get_crc_table();
    unsigned long long h = FNV0;
    for (int i = 0; i < 256; i++) h = fnvi(h, t[i]);
    P("crc_table=%016llx t[1]=%08x t[255]=%08x\n", h, (unsigned)t[1], (unsigned)t[255]);
    /* checksums */
    unsigned char *d = gen(1, 100000);
    P("crc32(NULL)=%lx adler32(NULL)=%lx crc32_z(NULL,5)=%lx adler32_z(NULL,5)=%lx\n", crc32(0, NULL, 0), adler32(0, NULL, 0),
      crc32_z(7, NULL, 5), adler32_z(7, NULL, 5));
    unsigned lens[] = {0, 1, 2, 3, 15, 16, 17, 100, 5551, 5552, 5553, 11104, 99999, 100000};
    for (unsigned i = 0; i < sizeof lens / sizeof lens[0]; i++) {
        P("len %u: crc32=%08lx adler32=%08lx crc32_z=%08lx adler32_z=%08lx\n", lens[i], crc32(0, d, lens[i]),
          adler32(1, d, lens[i]), crc32_z(0x12345678, d, lens[i]), adler32_z(0xdeadbeef, d, lens[i]));
    }
    /* byte-at-a-time and incremental == one shot */
    unsigned long c = crc32(0, NULL, 0), a = adler32(0, NULL, 0);
    for (int i = 0; i < 20000; i++) { c = crc32(c, d + i, 1); a = adler32(a, d + i, 1); }
    P("bytewise crc=%08lx adler=%08lx\n", c, a);
    /* combine */
    for (int k = 0; k < 40; k++) {
        size_t l1 = rndn(50000), l2 = rndn(50000);
        unsigned long c1 = crc32(0, d, l1), c2 = crc32(0, d + 50000, l2);
        unsigned long a1 = adler32(1, d, l1), a2 = adler32(1, d + 50000, l2);
        unsigned long op = crc32_combine_gen((z_off_t)l2);
        P("combine %zu %zu: crc=%08lx adler=%08lx op=%08lx opc=%08lx crc64=%08lx adler64=%08lx gen64=%08lx\n", l1, l2,
          crc32_combine(c1, c2, (z_off_t)l2), adler32_combine(a1, a2, (z_off_t)l2), op, crc32_combine_op(c1, c2, op),
          crc32_combine64(c1, c2, (z_off64_t)l2), adler32_combine64(a1, a2, (z_off64_t)l2), crc32_combine_gen64((z_off64_t)l2));
    }
    P("adler32_combine(neg)=%lx\n", adler32_combine(5, 6, -1));
    free(d);
}

/* one-shot helpers */
static void sect_compress(void) {
    P("== compress/uncompress\n");
    int kinds[] = {0, 1, 2, 3, 4, 5};
    size_t sizes[] = {0, 1, 7, 100, 4096, 70000, 300000};
    for (unsigned ki = 0; ki < 6; ki++)
        for (unsigned si = 0; si < 7; si++) {
            size_t n = sizes[si];
            unsigned char *src = gen(kinds[ki], n);
            for (int level = -1; level <= 9; level += (si == 3 ? 1 : 5)) {
                uLong bound = compressBound(n);
                unsigned char *dst = (unsigned char *)malloc(bound + 1);
                uLongf dl = bound;
                int r = compress2(dst, &dl, src, n, level);
                P("c2 k=%d n=%zu l=%d r=%d out=%lu fnv=%016llx\n", kinds[ki], n, level, r, dl, fnv(FNV0, dst, dl));
                if (r == Z_OK) {
                    unsigned char *back = (unsigned char *)malloc(n + 1);
                    uLongf bl = n;
                    uLong sl = dl;
                    int r2 = uncompress2(back, &bl, dst, &sl);
                    P("  u2 r=%d out=%lu src=%lu same=%d\n", r2, bl, sl, bl == n && !memcmp(back, src, n));
                    /* destLen too small */
                    if (n > 2) {
                        bl = n - 1;
                        sl = dl;
                        r2 = uncompress2(back, &bl, dst, &sl);
                        P("  u2small r=%d out=%lu src=%lu\n", r2, bl, sl);
                        bl = n / 2;
                        r2 = uncompress(back, &bl, dst, dl);
                        P("  ushalf r=%d out=%lu\n", r2, bl);
                    }
                    /* truncated source */
                    if (dl > 4) {
                        bl = n;
                        sl = dl - 3;
                        r2 = uncompress2(back, &bl, dst, &sl);
                        P("  utrunc r=%d out=%lu src=%lu\n", r2, bl, sl);
                    }
                    /* destLen == 0 */
                    bl = 0;
                    sl = dl;
                    r2 = uncompress2(NULL, &bl, dst, &sl);
                    P("  u0 r=%d out=%lu src=%lu\n", r2, bl, sl);
                    free(back);
                }
                /* destination too small for compress */
                if (n > 50) {
                    dl = 10;
                    r = compress(dst, &dl, src, n);
                    P("  c-small r=%d out=%lu\n", r, dl);
                }
                free(dst);
            }
            free(src);
        }
    /* bad level */
    unsigned char b[10];
    uLongf bl = 10;
    P("c2 badlevel=%d out=%lu\n", compress2(b, &bl, (const Bytef *)"abc", 3, 10), bl);
    bl = 10;
    P("c2 NULL dest=%d out=%lu\n", compress2(NULL, &bl, (const Bytef *)"abc", 3, 6), bl);
    /* garbage input to uncompress */
    for (int i = 0; i < 20; i++) {
        unsigned char *g = gen(1, 30);
        unsigned char o[100];
        uLongf ol = 100;
        P("garbage r=%d out=%lu\n", uncompress(o, &ol, g, 30), ol);
        free(g);
    }
}

/* generic compress through deflate() with random chunking and flush */
static unsigned char *def_run(z_stream *s, const unsigned char *src, size_t n, size_t chunk, size_t ochunk, int flushmode, size_t *outn,
                              unsigned long long *trace) {
    size_t cap = deflateBound(s, n) + 4096 + n / 8, on = 0, ip = 0;
    unsigned char *out = (unsigned char *)calloc(cap, 1);
    for (;;) {
        size_t c = chunk ? 1 + rndn(chunk) : n;
        if (c > n - ip) c = n - ip;
        s->next_in = (Bytef *)src + ip;
        s->avail_in = (uInt)c;
        int last = ip + c >= n;
        int fl = last ? Z_FINISH : flushmode == 0 ? Z_NO_FLUSH : flushmode == 1 ? (rndn(3) == 0 ? Z_SYNC_FLUSH : Z_NO_FLUSH)
                                  : flushmode == 2 ? (rndn(3) == 0 ? Z_FULL_FLUSH : Z_NO_FLUSH)
                                  : flushmode == 3 ? (rndn(3) == 0 ? Z_PARTIAL_FLUSH : Z_NO_FLUSH)
                                                   : (rndn(2) == 0 ? Z_BLOCK : Z_NO_FLUSH);
        int r;
        do {
            size_t oc = ochunk ? 1 + rndn(ochunk) : cap - on;
            if (oc > cap - on) oc = cap - on;
            s->next_out = out + on;
            s->avail_out = (uInt)oc;
            uInt ai = s->avail_in, ao = s->avail_out;
            r = deflate(s, fl);
            *trace = fnvi(*trace, r);
            *trace = fnvi(*trace, ai - s->avail_in);
            *trace = fnvi(*trace, ao - s->avail_out);
            *trace = fnvi(*trace, s->total_in);
            *trace = fnvi(*trace, s->total_out);
            *trace = fnvi(*trace, s->data_type);
            *trace = fnvi(*trace, s->adler);
            if (s->msg) *trace = fnv(*trace, s->msg, strlen(s->msg));
            on += ao - s->avail_out;
            if (r < 0 && r != Z_BUF_ERROR) goto done;
            if (r == Z_BUF_ERROR && s->avail_out != 0) break;
            if (r == Z_STREAM_END) goto done;
        } while (s->avail_out == 0 || s->avail_in != 0);
        ip += c;
        if (ip >= n && fl != Z_FINISH) break;
    }
done:
    *outn = on;
    return out;
}

static int inf_run(z_stream *s, const unsigned char *src, size_t n, size_t chunk, size_t ochunk, unsigned char **out, size_t *outn,
                   unsigned long long *trace, int flush) {
    size_t cap = 1 << 22, on = 0, ip = 0;
    unsigned char *o = (unsigned char *)calloc(cap, 1);
    int r = Z_OK;
    for (;;) {
        size_t c = chunk ? 1 + rndn(chunk) : n;
        if (c > n - ip) c = n - ip;
        s->next_in = (Bytef *)src + ip;
        s->avail_in = (uInt)c;
        do {
            size_t oc = ochunk ? 1 + rndn(ochunk) : cap - on;
            if (oc > cap - on) oc = cap - on;
            s->next_out = o + on;
            s->avail_out = (uInt)oc;
            uInt ai = s->avail_in, ao = s->avail_out;
            r = inflate(s, flush);
            *trace = fnvi(*trace, r);
            *trace = fnvi(*trace, ai - s->avail_in);
            *trace = fnvi(*trace, ao - s->avail_out);
            *trace = fnvi(*trace, s->total_in);
            *trace = fnvi(*trace, s->total_out);
            *trace = fnvi(*trace, s->data_type);
            *trace = fnvi(*trace, s->adler);
            if (s->msg) *trace = fnv(*trace, s->msg, strlen(s->msg));
            on += ao - s->avail_out;
            if (r != Z_OK && r != Z_BUF_ERROR) goto done;
            if (r == Z_BUF_ERROR && ao == s->avail_out && ai == s->avail_in) break;
        } while (s->avail_out == 0 || s->avail_in != 0);
        ip += c;
        if (ip >= n && c == 0) break;
        if (ip >= n) { /* one more call with no input to flush output */
            if (r == Z_BUF_ERROR || r == Z_OK) {
                s->next_in = (Bytef *)src + n;
                s->avail_in = 0;
                s->next_out = o + on;
                s->avail_out = (uInt)(cap - on);
                uInt ao = s->avail_out;
                r = inflate(s, flush);
                *trace = fnvi(*trace, r);
                on += ao - s->avail_out;
            }
            break;
        }
    }
done:
    *out = o;
    *outn = on;
    return r;
}

static void sect_stream(void) {
    P("== deflate/inflate streams\n");
    int wbs[] = {15, 9, 12, -15, -9, 31, 25, 8, -8};
    int strategies[] = {0, 1, 2, 3, 4};
    for (int iter = 0; iter < 400; iter++) {
        int kind = rndn(6);
        size_t n = rndn(5) == 0 ? rndn(300) : rndn(5) == 0 ? rndn(400000) : rndn(60000);
        unsigned char *src = gen(kind, n);
        int level = (int)rndn(11) - 1;
        int wb = wbs[rndn(9)];
        int ml = 1 + (int)rndn(9);
        int strat = strategies[rndn(5)];
        size_t chunk = rndn(2) ? 0 : 1 + rndn(5000), ochunk = rndn(2) ? 0 : 1 + rndn(3000);
        int fm = rndn(5);
        z_stream s;
        memset(&s, 0, sizeof s);
        int r = deflateInit2(&s, level, Z_DEFLATED, wb, ml, strat);
        P("[%d] kind=%d n=%zu level=%d wb=%d ml=%d strat=%d chunk=%zu ochunk=%zu fm=%d init=%d\n", iter, kind, n, level, wb, ml, strat,
          chunk, ochunk, fm, r);
        if (r != Z_OK) { free(src); continue; }
        unsigned long long trace = FNV0;
        size_t on;
        unsigned char *out = def_run(&s, src, n, chunk, ochunk, fm, &on, &trace);
        int er = deflateEnd(&s);
        P("  deflate out=%zu fnv=%016llx trace=%016llx end=%d\n", on, fnv(FNV0, out, on), trace, er);
        /* inflate back */
        z_stream is;
        memset(&is, 0, sizeof is);
        int iw = wb > 15 ? 47 : wb;
        if (wb == 8) iw = 9;
        r = inflateInit2(&is, iw);
        if (r == Z_OK) {
            unsigned long long it = FNV0;
            unsigned char *back;
            size_t bn;
            size_t ic = rndn(2) ? 0 : 1 + rndn(4000), oc = rndn(2) ? 0 : 1 + rndn(4000);
            int fr = inf_run(&is, out, on, ic, oc, &back, &bn, &it, rndn(3) == 0 ? Z_SYNC_FLUSH : Z_NO_FLUSH);
            P("  inflate r=%d out=%zu same=%d trace=%016llx\n", fr, bn, bn == n && !memcmp(back, src, n), it);
            P("  inflateEnd=%d\n", inflateEnd(&is));
            free(back);
        }
        /* corrupted copy */
        if (on > 10) {
            for (int k = 0; k < 3; k++) {
                unsigned char *bad = (unsigned char *)malloc(on);
                memcpy(bad, out, on);
                int nm = 1 + rndn(3);
                for (int m = 0; m < nm; m++) bad[rndn(on)] ^= (unsigned char)(1u << rndn(8));
                size_t cutn = rndn(4) == 0 ? on - rndn(on / 2) : on;
                memset(&is, 0, sizeof is);
                if (inflateInit2(&is, iw) == Z_OK) {
                    unsigned long long it = FNV0;
                    unsigned char *back;
                    size_t bn;
                    int fr = inf_run(&is, bad, cutn, rndn(2) ? 0 : 1 + rndn(300), 0, &back, &bn, &it, Z_NO_FLUSH);
                    P("  bad%d r=%d out=%zu fnv=%016llx trace=%016llx msg=%s\n", k, fr, bn, fnv(FNV0, back, bn), it, S(is.msg));
                    inflateEnd(&is);
                    free(back);
                }
                free(bad);
            }
        }
        free(out);
        free(src);
    }
}

static void sect_errors(void) {
    P("== error paths\n");
    z_stream s;
    memset(&s, 0, sizeof s);
    P("init version bad=%d\n", deflateInit_(&s, 6, "2.0.0", (int)sizeof s));
    P("init size bad=%d\n", deflateInit_(&s, 6, ZLIB_VERSION, (int)sizeof s + 1));
    P("init NULL version=%d\n", deflateInit_(&s, 6, NULL, (int)sizeof s));
    P("init NULL strm=%d\n", deflateInit_(NULL, 6, ZLIB_VERSION, (int)sizeof s));
    P("inflate version bad=%d size bad=%d NULL strm=%d NULL ver=%d\n", inflateInit_(&s, "0.1", (int)sizeof s),
      inflateInit_(&s, ZLIB_VERSION, 7), inflateInit_(NULL, ZLIB_VERSION, (int)sizeof s), inflateInit_(&s, NULL, (int)sizeof s));
    P("back version bad=%d\n", inflateBackInit_(&s, 15, (unsigned char *)&s, "0.1", (int)sizeof s));
    P("deflateInit2 bad: lvl=%d method=%d wb=%d wb2=%d ml0=%d ml10=%d strat=%d wb8gzip=%d\n",
      (memset(&s, 0, sizeof s), deflateInit2(&s, 10, 8, 15, 8, 0)), (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 9, 15, 8, 0)),
      (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 8, 16, 8, 0)), (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 8, -16, 8, 0)),
      (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 8, 15, 0, 0)), (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 8, 15, 10, 0)),
      (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 8, 15, 8, 5)), (memset(&s, 0, sizeof s), deflateInit2(&s, 6, 8, 24, 8, 0)));
    P("inflateInit2 bad: 7=%d 16=%d 48=%d -16=%d 0=%d\n", (memset(&s, 0, sizeof s), inflateInit2(&s, 7)),
      (memset(&s, 0, sizeof s), inflateInit2(&s, 16)), (memset(&s, 0, sizeof s), inflateInit2(&s, 48)),
      (memset(&s, 0, sizeof s), inflateInit2(&s, -16)), (memset(&s, 0, sizeof s), inflateInit2(&s, 0)));
    /* NULL / uninitialised streams */
    P("NULL calls: deflate=%d deflateEnd=%d deflateReset=%d inflate=%d inflateEnd=%d inflateReset=%d inflateSync=%d\n", deflate(NULL, 0),
      deflateEnd(NULL), deflateReset(NULL), inflate(NULL, 0), inflateEnd(NULL), inflateReset(NULL), inflateSync(NULL));
    memset(&s, 0, sizeof s);
    P("zeroed calls: deflate=%d inflate=%d deflateSetDictionary=%d inflateGetHeader=%d mark=%ld codes=%lu bound=%lu\n", deflate(&s, 0),
      inflate(&s, 0), deflateSetDictionary(&s, (const Bytef *)"x", 1), inflateGetHeader(&s, NULL), inflateMark(&s), inflateCodesUsed(&s),
      deflateBound(&s, 1000));
    /* deflate misuse */
    memset(&s, 0, sizeof s);
    deflateInit(&s, 6);
    unsigned char ob[100];
    s.next_in = (Bytef *)"hello";
    s.avail_in = 5;
    s.next_out = ob;
    s.avail_out = 0;
    P("deflate avail_out=0 -> %d msg=%s\n", deflate(&s, Z_NO_FLUSH), S(s.msg));
    s.next_out = NULL;
    s.avail_out = 10;
    P("deflate next_out NULL -> %d msg=%s\n", deflate(&s, Z_NO_FLUSH), S(s.msg));
    s.next_out = ob;
    s.next_in = NULL;
    P("deflate next_in NULL avail_in 5 -> %d msg=%s\n", deflate(&s, Z_NO_FLUSH), S(s.msg));
    s.next_in = (Bytef *)"hello";
    P("deflate flush 7 -> %d, flush -1 -> %d\n", deflate(&s, 7), deflate(&s, -1));
    s.avail_in = 5;
    s.avail_out = 100;
    P("deflate finish -> %d out=%u\n", deflate(&s, Z_FINISH), 100 - s.avail_out);
    s.avail_in = 0;
    s.avail_out = 100;
    P("deflate after end w/ no_flush -> %d msg=%s\n", deflate(&s, Z_NO_FLUSH), S(s.msg));
    P("deflate after end finish -> %d\n", deflate(&s, Z_FINISH));
    P("deflateEnd=%d deflateEnd again=%d state=%p-null:%d\n", deflateEnd(&s), deflateEnd(&s), s.state == NULL);
    /* inflate misuse */
    memset(&s, 0, sizeof s);
    inflateInit(&s);
    s.next_in = (Bytef *)"\x78\x9c\x03\x00\x00\x00\x00\x01";
    s.avail_in = 8;
    s.next_out = NULL;
    s.avail_out = 10;
    P("inflate next_out NULL -> %d\n", inflate(&s, Z_NO_FLUSH));
    s.next_out = ob;
    s.next_in = NULL;
    P("inflate next_in NULL avail 8 -> %d\n", inflate(&s, Z_NO_FLUSH));
    s.next_in = (Bytef *)"\x78\x9c\x03\x00\x00\x00\x00\x01";
    P("inflate empty stream -> %d out=%lu adler=%lx\n", inflate(&s, Z_FINISH), s.total_out, s.adler);
    P("inflate after end -> %d\n", inflate(&s, Z_NO_FLUSH));
    P("inflateEnd=%d again=%d\n", inflateEnd(&s), inflateEnd(&s));
    /* garbage headers */
    const char *bads[] = {"\x78\x9d", "\x00\x00", "\x1f\x8b\x09", "\x78\x9c\x07", "\x58\x85", "\xff\xff"};
    for (int i = 0; i < 6; i++) {
        memset(&s, 0, sizeof s);
        inflateInit2(&s, 47);
        s.next_in = (Bytef *)bads[i];
        s.avail_in = 2 + (i == 2);
        s.next_out = ob;
        s.avail_out = 100;
        int r = inflate(&s, Z_NO_FLUSH);
        P("bad hdr %d -> %d msg=%s\n", i, r, S(s.msg));
        inflateEnd(&s);
    }
}

static void sect_dict(void) {
    P("== dictionaries, params, copy, reset\n");
    const char *dict = "hello world, this is the zlib preset dictionary used for tests of the capi";
    size_t dl = strlen(dict);
    unsigned char *src = gen(2, 20000);
    for (int wb = 0; wb < 3; wb++) {
        int w = wb == 0 ? 15 : wb == 1 ? -15 : 10;
        z_stream s;
        memset(&s, 0, sizeof s);
        deflateInit2(&s, 6, Z_DEFLATED, w, 8, 0);
        int r = deflateSetDictionary(&s, (const Bytef *)dict, (uInt)dl);
        P("w=%d setdict=%d adler=%lx\n", w, r, s.adler);
        unsigned char gd[40000];
        uInt gl = 0;
        r = deflateGetDictionary(&s, gd, &gl);
        P(" getdict=%d len=%u fnv=%016llx\n", r, gl, fnv(FNV0, gd, gl));
        unsigned long long tr = FNV0;
        size_t on;
        unsigned char *out = def_run(&s, src, 20000, 700, 500, 0, &on, &tr);
        r = deflateGetDictionary(&s, gd, &gl);
        P(" after: getdict=%d len=%u fnv=%016llx; out=%zu fnv=%016llx tr=%016llx\n", r, gl, fnv(FNV0, gd, gl), on, fnv(FNV0, out, on), tr);
        P(" getdict NULL buf=%d len=%u; NULL len=%d\n", deflateGetDictionary(&s, NULL, &gl), gl, deflateGetDictionary(&s, gd, NULL));
        P(" setdict after data=%d\n", deflateSetDictionary(&s, (const Bytef *)dict, (uInt)dl));
        deflateEnd(&s);
        z_stream i;
        memset(&i, 0, sizeof i);
        inflateInit2(&i, w);
        unsigned char *o = (unsigned char *)calloc(30000, 1);
        i.next_in = out;
        i.avail_in = (uInt)on;
        i.next_out = o;
        i.avail_out = 30000;
        r = inflate(&i, Z_NO_FLUSH);
        P(" inflate -> %d adler=%lx msg=%s\n", r, i.adler, S(i.msg));
        if (r == Z_NEED_DICT) {
            P(" inflateSetDictionary wrong=%d\n", inflateSetDictionary(&i, (const Bytef *)"wrong", 5));
        }
        if (w < 0 || r == Z_NEED_DICT) {
            P(" inflateSetDictionary=%d\n", inflateSetDictionary(&i, (const Bytef *)dict, (uInt)dl));
            r = inflate(&i, Z_NO_FLUSH);
            P(" inflate2 -> %d out=%lu same=%d\n", r, i.total_out, i.total_out == 20000 && !memcmp(o, src, 20000));
        }
        uInt l2 = 0;
        unsigned char gd2[40000];
        P(" inflateGetDictionary=%d", inflateGetDictionary(&i, gd2, &l2));
        P(" len=%u fnv=%016llx; NULL buf=%d len=%u\n", l2, fnv(FNV0, gd2, l2), inflateGetDictionary(&i, NULL, &l2), l2);
        inflateEnd(&i);
        free(out);
        free(o);
    }
    /* deflateParams / Tune / Bound / Pending / Prime / Copy / Reset */
    z_stream s;
    memset(&s, 0, sizeof s);
    deflateInit(&s, 1);
    unsigned char *out = (unsigned char *)calloc(200000, 1);
    unsigned long long tr = FNV0;
    s.next_out = out;
    s.avail_out = 200000;
    size_t ip = 0;
    int levels[] = {1, 9, 0, 6, 3, 0, 2};
    int strats[] = {0, 1, 2, 3, 4, 0, 0};
    for (int k = 0; k < 7; k++) {
        s.next_in = src + ip;
        s.avail_in = 2500;
        int r = deflate(&s, Z_NO_FLUSH);
        unsigned pend;
        int bits;
        deflatePending(&s, &pend, &bits);
        P(" step %d deflate=%d pending=%u bits=%d", k, r, pend, bits);
        ip += 2500 - s.avail_in;
        r = deflateParams(&s, levels[k], strats[k]);
        P(" params(%d,%d)=%d avail_in=%u avail_out=%u\n", levels[k], strats[k], r, s.avail_in, s.avail_out);
        tr = fnvi(tr, r);
        ip += 0;
        if (s.avail_in) { ip -= 0; }
    }
    s.next_in = src + ip;
    s.avail_in = 20000 - (uInt)ip;
    P(" finish=%d out=%lu fnv=%016llx\n", deflate(&s, Z_FINISH), s.total_out, fnv(FNV0, out, s.total_out));
    P(" bound(1000)=%lu tune=%d params bad=%d,%d\n", deflateBound(&s, 1000), deflateTune(&s, 8, 16, 128, 128), deflateParams(&s, 10, 0), deflateParams(&s, 5, 9));
    deflateEnd(&s);
    /* bound vs reality on tiny + gzip */
    for (int w = 0; w < 4; w++) {
        int wbv[] = {15, -15, 31, 9};
        for (int lv = 0; lv <= 9; lv += 3) {
            memset(&s, 0, sizeof s);
            deflateInit2(&s, lv, 8, wbv[w], 1 + w * 2, 0);
            uLong b = deflateBound(&s, 20000);
            s.next_in = src;
            s.avail_in = 20000;
            s.next_out = out;
            s.avail_out = 200000;
            deflate(&s, Z_FINISH);
            P(" bound w=%d l=%d bound=%lu actual=%lu\n", wbv[w], lv, b, s.total_out);
            deflateEnd(&s);
        }
    }
    /* prime */
    memset(&s, 0, sizeof s);
    deflateInit2(&s, 6, 8, -15, 8, 0);
    P(" prime: %d %d %d %d\n", deflatePrime(&s, 3, 5), deflatePrime(&s, 16, 0xabcd), deflatePrime(&s, 17, 1), deflatePrime(&s, -1, 1));
    unsigned pend;
    int bits;
    deflatePending(&s, &pend, &bits);
    P(" pending=%u bits=%d\n", pend, bits);
    s.next_in = (Bytef *)"abcabcabcabc";
    s.avail_in = 12;
    s.next_out = out;
    s.avail_out = 100;
    deflate(&s, Z_FINISH);
    HB(" primed out", out, s.total_out);
    deflateEnd(&s);
    /* copy & reset */
    memset(&s, 0, sizeof s);
    deflateInit(&s, 5);
    s.next_in = src;
    s.avail_in = 9000;
    s.next_out = out;
    s.avail_out = 200000;
    deflate(&s, Z_NO_FLUSH);
    z_stream c;
    memset(&c, 0, sizeof c);
    P(" deflateCopy=%d copy NULL=%d src NULL=%d\n", deflateCopy(&c, &s), deflateCopy(NULL, &s), deflateCopy(&c, NULL));
    unsigned char *out2 = (unsigned char *)calloc(200000, 1);
    c.next_out = out2 + (s.next_out - out);
    memcpy(out2, out, s.next_out - out);
    c.avail_out = 200000 - (uInt)(s.next_out - out);
    s.next_in = src + 9000;
    s.avail_in = 11000;
    c.next_in = src + 9000;
    c.avail_in = 11000;
    deflate(&s, Z_FINISH);
    deflate(&c, Z_FINISH);
    P(" copy same=%d out=%lu/%lu\n", s.total_out == c.total_out && !memcmp(out, out2, s.total_out), s.total_out, c.total_out);
    P(" reset=%d total_in=%lu total_out=%lu adler=%lx; resetKeep=%d\n", deflateReset(&s), s.total_in, s.total_out, s.adler, deflateResetKeep(&c));
    deflateEnd(&s);
    deflateEnd(&c);
    free(out2);
    /* inflate copy / reset / reset2 / resetKeep / prime / mark / validate / codesused / undermine / syncpoint */
    memset(&s, 0, sizeof s);
    deflateInit(&s, 6);
    s.next_in = src;
    s.avail_in = 20000;
    s.next_out = out;
    s.avail_out = 200000;
    deflate(&s, Z_FINISH);
    uInt clen = (uInt)s.total_out;
    deflateEnd(&s);
    z_stream i, j;
    memset(&i, 0, sizeof i);
    inflateInit(&i);
    unsigned char *o = (unsigned char *)calloc(30000, 1);
    i.next_in = out;
    i.avail_in = clen / 2;
    i.next_out = o;
    i.avail_out = 30000;
    int r = inflate(&i, Z_NO_FLUSH);
    P(" half inflate=%d mark=%ld codes=%lu syncpoint=%d\n", r, inflateMark(&i), inflateCodesUsed(&i), inflateSyncPoint(&i));
    memset(&j, 0, sizeof j);
    P(" inflateCopy=%d NULL dest=%d NULL src=%d\n", inflateCopy(&j, &i), inflateCopy(NULL, &i), inflateCopy(&j, NULL));
    unsigned char *o2 = (unsigned char *)calloc(30000, 1);
    memcpy(o2, o, i.total_out);
    j.next_in = out + clen / 2;
    j.avail_in = clen - clen / 2;
    j.next_out = o2 + i.total_out;
    j.avail_out = 30000 - (uInt)i.total_out;
    r = inflate(&j, Z_FINISH);
    P(" copy finish=%d total_out=%lu same=%d mark=%ld\n", r, j.total_out, j.total_out == 20000 && !memcmp(o2, src, 20000), inflateMark(&j));
    P(" validate=%d undermine=%d reset=%d total_in=%lu adler=%lx\n", inflateValidate(&i, 0), inflateUndermine(&i, 1), inflateReset(&i), i.total_in, i.adler);
    i.next_in = out;
    i.avail_in = clen;
    i.next_out = o;
    i.avail_out = 30000;
    r = inflate(&i, Z_FINISH);
    P(" after reset inflate=%d out=%lu\n", r, i.total_out);
    P(" reset2: bad=%d ok=%d\n", inflateReset2(&i, 99), inflateReset2(&i, -12));
    P(" resetKeep=%d prime=%d,%d,%d\n", inflateResetKeep(&i), inflatePrime(&i, 5, 3), inflatePrime(&i, 17, 3), inflatePrime(&i, -1, 0));
    inflateEnd(&i);
    inflateEnd(&j);
    free(o);
    free(o2);
    free(out);
    free(src);
}

static void sect_blocks(void) {
    P("== Z_BLOCK / Z_TREES / inflateSync / inflatePrime\n");
    unsigned char *src = gen(4, 50000);
    z_stream s;
    memset(&s, 0, sizeof s);
    deflateInit2(&s, 6, 8, -15, 8, 0);
    unsigned char *out = (unsigned char *)calloc(100000, 1);
    s.next_in = src;
    s.avail_in = 50000;
    s.next_out = out;
    s.avail_out = 100000;
    unsigned off[10];
    int no = 0;
    for (int k = 0; k < 5; k++) {
        s.avail_in = 10000;
        s.next_in = src + k * 10000;
        deflate(&s, Z_FULL_FLUSH);
        if (no < 10) off[no++] = (unsigned)s.total_out;
    }
    s.avail_in = 0;
    deflate(&s, Z_FINISH);
    unsigned clen = (unsigned)s.total_out;
    deflateEnd(&s);
    P("full flush points:");
    for (int k = 0; k < no; k++) P(" %u", off[k]);
    P(" total=%u\n", clen);
    /* inflate with Z_BLOCK and show data_type/mark */
    z_stream i;
    memset(&i, 0, sizeof i);
    inflateInit2(&i, -15);
    unsigned char *o = (unsigned char *)calloc(60000, 1);
    i.next_in = out;
    i.avail_in = clen;
    i.next_out = o;
    i.avail_out = 60000;
    int nb = 0;
    unsigned long long tr = FNV0;
    int r;
    while ((r = inflate(&i, nb % 2 ? Z_TREES : Z_BLOCK)) == Z_OK && nb < 100000) {
        tr = fnvi(tr, i.data_type);
        tr = fnvi(tr, i.total_in);
        tr = fnvi(tr, i.total_out);
        tr = fnvi(tr, inflateMark(&i));
        tr = fnvi(tr, inflateSyncPoint(&i));
        nb++;
    }
    P("blocks=%d r=%d out=%lu trace=%016llx\n", nb, r, i.total_out, tr);
    inflateEnd(&i);
    /* inflateSync: skip corrupted prefix and resync at a full flush point */
    for (int cs = 0; cs < 4; cs++) {
        unsigned char *bad = (unsigned char *)malloc(clen);
        memcpy(bad, out, clen);
        for (unsigned k = 0; k < off[cs] / 2; k++) bad[k] = (unsigned char)rnd();
        memset(&i, 0, sizeof i);
        inflateInit2(&i, -15);
        i.next_in = bad;
        i.avail_in = clen;
        i.next_out = o;
        i.avail_out = 60000;
        r = inflate(&i, Z_NO_FLUSH);
        P(" cs=%d first inflate=%d msg=%s\n", cs, r, S(i.msg));
        if (r == Z_DATA_ERROR) {
            unsigned ai = i.avail_in;
            r = inflateSync(&i);
            P("  sync=%d consumed=%u total_in=%lu msg=%s\n", r, ai - i.avail_in, i.total_in, S(i.msg));
            if (r == Z_OK) {
                i.next_out = o;
                i.avail_out = 60000;
                r = inflate(&i, Z_NO_FLUSH);
                P("  after sync inflate=%d out=%lu fnv=%016llx\n", r, i.total_out, fnv(FNV0, o, i.total_out));
            }
        }
        inflateEnd(&i);
        free(bad);
    }
    /* inflatePrime with a bit offset stream: skip first 3 bits by priming */
    memset(&s, 0, sizeof s);
    deflateInit2(&s, 6, 8, -15, 8, 0);
    deflatePrime(&s, 3, 5);
    s.next_in = src;
    s.avail_in = 3000;
    s.next_out = out;
    s.avail_out = 100000;
    deflate(&s, Z_FINISH);
    clen = (unsigned)s.total_out;
    deflateEnd(&s);
    memset(&i, 0, sizeof i);
    inflateInit2(&i, -15);
    P(" prime in=%d", inflatePrime(&i, 3, 5));
    i.next_in = out;
    i.avail_in = clen;
    i.next_out = o;
    i.avail_out = 60000;
    r = inflate(&i, Z_FINISH);
    P(" inflate=%d out=%lu same=%d\n", r, i.total_out, i.total_out == 3000 && !memcmp(o, src, 3000));
    inflateEnd(&i);
    free(o);
    free(out);
    free(src);
}

static void sect_header(void) {
    P("== gzip header\n");
    unsigned char *src = gen(2, 5000);
    for (int v = 0; v < 8; v++) {
        gz_header h;
        memset(&h, 0, sizeof h);
        unsigned char extra[] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
        h.text = v & 1;
        h.time = 0x12345678UL;
        h.os = 7;
        h.xflags = 2;
        if (v & 2) { h.extra = extra; h.extra_len = 10; }
        if (v & 4) { h.name = (Bytef *)"file-name.txt"; }
        if (v > 2) { h.comment = (Bytef *)"a comment"; }
        h.hcrc = (v == 3 || v == 7);
        z_stream s;
        memset(&s, 0, sizeof s);
        deflateInit2(&s, v == 6 ? 9 : v == 5 ? 1 : 6, 8, 31, 8, 0);
        P("v=%d setheader=%d", v, deflateSetHeader(&s, &h));
        P(" bound=%lu", deflateBound(&s, 5000));
        unsigned char out[20000];
        s.next_in = src;
        s.avail_in = 5000;
        s.next_out = out;
        s.avail_out = 20000;
        int r = deflate(&s, Z_FINISH);
        P(" deflate=%d out=%lu fnv=%016llx\n", r, s.total_out, fnv(FNV0, out, s.total_out));
        size_t clen = s.total_out;
        deflateEnd(&s);
        /* read it back with various buffer sizes */
        for (int cfg = 0; cfg < 4; cfg++) {
            gz_header g;
            unsigned char ex[100], nm[100], cm[100];
            memset(&g, 0, sizeof g);
            memset(ex, 0xee, sizeof ex);
            memset(nm, 0xee, sizeof nm);
            memset(cm, 0xee, sizeof cm);
            g.extra = ex;
            g.extra_max = cfg == 1 ? 4 : 100;
            g.name = nm;
            g.name_max = cfg == 2 ? 5 : 100;
            g.comment = cm;
            g.comm_max = cfg == 3 ? 3 : 100;
            memset(&s, 0, sizeof s);
            inflateInit2(&s, 31);
            int gr = inflateGetHeader(&s, &g);
            unsigned char o[6000];
            unsigned long long tr = FNV0;
            /* feed one byte at a time to exercise the incremental header path */
            size_t k = 0;
            r = Z_OK;
            while (r == Z_OK && k < clen) {
                s.next_in = out + k;
                s.avail_in = 1;
                s.next_out = o + s.total_out;
                s.avail_out = (uInt)(6000 - s.total_out);
                r = inflate(&s, Z_NO_FLUSH);
                k += 1 - s.avail_in;
                tr = fnvi(tr, g.done);
                tr = fnvi(tr, g.extra_len);
            }
            P("  cfg=%d get=%d r=%d done=%d text=%d time=%lu xflags=%d os=%d hcrc=%d extra=%s extra_len=%u name=%s comment=%s tr=%016llx\n", cfg, gr, r,
              g.done, g.text, g.time, g.xflags, g.os, g.hcrc, g.extra ? "set" : "NULL", g.extra_len, g.name ? "set" : "NULL",
              g.comment ? "set" : "NULL", tr);
            P("   extra fnv=%016llx name=%016llx comment=%016llx out same=%d\n", fnv(FNV0, ex, 100), fnv(FNV0, nm, 100), fnv(FNV0, cm, 100),
              s.total_out == 5000 && !memcmp(o, src, 5000));
            inflateEnd(&s);
        }
    }
    /* header on non-gzip / raw: getheader errors; zlib stream with header requested */
    z_stream s;
    memset(&s, 0, sizeof s);
    inflateInit(&s);
    gz_header g;
    memset(&g, 0, sizeof g);
    P("getheader on zlib-only stream=%d\n", inflateGetHeader(&s, &g));
    inflateEnd(&s);
    memset(&s, 0, sizeof s);
    inflateInit2(&s, 47);
    memset(&g, 0, sizeof g);
    P("getheader 47=%d", inflateGetHeader(&s, &g));
    s.next_in = (Bytef *)"\x78\x9c\x03\x00\x00\x00\x00\x01";
    s.avail_in = 8;
    unsigned char o[10];
    s.next_out = o;
    s.avail_out = 10;
    int r = inflate(&s, Z_FINISH);
    P(" zlib data r=%d done=%d\n", r, g.done);
    inflateEnd(&s);
    memset(&s, 0, sizeof s);
    deflateInit(&s, 6);
    P("setheader on zlib stream=%d\n", deflateSetHeader(&s, &g));
    deflateEnd(&s);
    free(src);
}

struct bdesc {
    const unsigned char *data;
    size_t len, pos, chunk;
    unsigned char *outbuf;
    size_t outn;
    unsigned long long h;
};
static unsigned back_in(void *d, unsigned char **buf) {
    struct bdesc *b = (struct bdesc *)d;
    if (b->pos >= b->len) { *buf = NULL; return 0; }
    size_t n = b->len - b->pos;
    if (n > b->chunk) n = b->chunk;
    *buf = (unsigned char *)b->data + b->pos;
    b->pos += n;
    return (unsigned)n;
}
static int back_out(void *d, unsigned char *buf, unsigned len) {
    struct bdesc *b = (struct bdesc *)d;
    b->h = fnv(b->h, buf, len);
    memcpy(b->outbuf + b->outn, buf, len);
    b->outn += len;
    return 0;
}
static int back_out_fail(void *d, unsigned char *buf, unsigned len) {
    (void)d; (void)buf; (void)len;
    return 1;
}
static void sect_back(void) {
    P("== inflateBack\n");
    for (int iter = 0; iter < 30; iter++) {
        size_t n = rndn(100000);
        unsigned char *src = gen(rndn(6), n);
        z_stream s;
        memset(&s, 0, sizeof s);
        deflateInit2(&s, (int)rndn(10), 8, -15, 8, 0);
        uLong cap = deflateBound(&s, n) + 100;
        unsigned char *out = (unsigned char *)calloc(cap, 1);
        s.next_in = src;
        s.avail_in = (uInt)n;
        s.next_out = out;
        s.avail_out = (uInt)cap;
        deflate(&s, Z_FINISH);
        size_t clen = s.total_out;
        deflateEnd(&s);
        int wbits = 9 + (int)rndn(7);
        unsigned char *win = (unsigned char *)malloc(1 << 15);
        z_stream b;
        memset(&b, 0, sizeof b);
        int r = inflateBackInit(&b, wbits, win);
        struct bdesc d;
        d.data = out;
        d.len = clen;
        d.pos = 0;
        d.chunk = 1 + rndn(rndn(2) ? 10 : 20000);
        d.outbuf = (unsigned char *)calloc(n + 1000, 1);
        d.outn = 0;
        d.h = FNV0;
        int fail = iter % 7 == 6;
        r = r ? r : inflateBack(&b, back_in, &d, fail ? back_out_fail : back_out, &d);
        P("[%d] n=%zu clen=%zu wbits=%d chunk=%zu fail=%d r=%d outn=%zu same=%d leftover=%u msg=%s\n", iter, n, clen, wbits, d.chunk, fail, r, d.outn,
          d.outn == n && !memcmp(d.outbuf, src, n), b.avail_in, S(b.msg));
        P("  end=%d end2=%d\n", inflateBackEnd(&b), inflateBackEnd(&b));
        free(d.outbuf);
        free(win);
        free(out);
        free(src);
    }
    z_stream b;
    memset(&b, 0, sizeof b);
    unsigned char w[100];
    P("backinit bad wbits: %d %d NULL window=%d\n", inflateBackInit(&b, 7, w), inflateBackInit(&b, 16, w), inflateBackInit(&b, 15, NULL));
}

static void write_file(const char *name, const void *p, size_t n) {
    FILE *f = fopen(name, "wb");
    fwrite(p, 1, n, f);
    fclose(f);
}
static unsigned char *read_file(const char *name, size_t *n) {
    FILE *f = fopen(name, "rb");
    if (!f) { *n = 0; return NULL; }
    fseek(f, 0, SEEK_END);
    *n = ftell(f);
    fseek(f, 0, SEEK_SET);
    unsigned char *b = (unsigned char *)malloc(*n + 1);
    if (fread(b, 1, *n, f) != *n) abort();
    fclose(f);
    return b;
}
static void HF(const char *tag, const char *name) {
    size_t n;
    unsigned char *b = read_file(name, &n);
    HB(tag, b, n);
    free(b);
}
static void gzerr(const char *tag, gzFile f) {
    int e = 0;
    const char *m = gzerror(f, &e);
    P("%s: err=%d msg=\"%s\"\n", tag, e, S(m));
}

static void sect_gz(void) {
    P("== gz file API\n");
    unsigned char *src = gen(2, 300000);
    const char *modes[] = {"wb", "wb1", "wb9", "wbf", "wbh", "wbR", "wbF", "w6", "wT", "w0"};
    for (unsigned m = 0; m < sizeof modes / sizeof modes[0]; m++) {
        gzFile f = gzopen("t.gz", modes[m]);
        P("mode %s open=%d direct=%d\n", modes[m], f != NULL, gzdirect(f));
        P(" buffer=%d", gzbuffer(f, m % 3 == 0 ? 100 : 1000));
        int w1 = gzwrite(f, src, 1000);
        int w2 = gzwrite(f, src + 1000, 100000);
        int p1 = gzputs(f, "hello puts\n");
        int p2 = gzputc(f, 'x');
        int p3 = gzprintf(f, "%d:%s:%5.2f\n", 42, "str", 3.14159);
        char big[5000];
        memset(big, 'y', sizeof big - 1);
        big[sizeof big - 1] = 0;
        int p4 = gzprintf(f, "%s", big);
        size_t fw = gzfwrite(src + 101000, 7, 1000, f);
        int sp = gzsetparams(f, 3, Z_FILTERED);
        int w3 = gzwrite(f, src + 110000, 50000);
        int fl = gzflush(f, Z_SYNC_FLUSH);
        P(" w1=%d w2=%d puts=%d putc=%d printf=%d bigprintf=%d fwrite=%zu setparams=%d w3=%d flush=%d tell=%ld", w1, w2, p1, p2, p3, p4, fw, sp, w3, fl,
          (long)gztell(f));
        P(" seek=%ld", (long)gzseek(f, 1000, SEEK_CUR));
        int w4 = gzwrite(f, src, 777);
        P(" w4=%d tell64=%lld", w4, (long long)gztell64(f));
        P(" read-on-write=%d eof=%d\n", gzread(f, big, 10), gzeof(f));
        gzerr(" err", f);
        P(" close=%d\n", gzclose(f));
        HF(" file", "t.gz");
        /* read back */
        f = gzopen("t.gz", "rb");
        size_t cap = 320000;
        unsigned char *rb = (unsigned char *)calloc(cap, 1);
        int tot = 0, n;
        int chunk = 1 + (int)rndn(20000);
        while ((n = gzread(f, rb + tot, chunk)) > 0) tot += n;
        P(" read total=%d direct=%d eof=%d tell=%ld offset=%ld", tot, gzdirect(f), gzeof(f), (long)gztell(f), (long)gzoffset(f));
        HB("", rb, tot);
        gzerr(" err", f);
        P(" rewind=%d tell=%ld close=%d\n", gzrewind(f), (long)gztell(f), gzclose(f));
        free(rb);
    }
    /* read API on one file */
    {
        gzFile f = gzopen("r.gz", "wb");
        for (int i = 0; i < 2000; i++) gzprintf(f, "line %d: the quick brown fox %d\n", i, i * i);
        gzclose(f);
        f = gzopen("r.gz", "rb");
        char line[100];
        P("gets: ");
        int c = 0;
        while (gzgets(f, line, sizeof line) && c < 3) { P("[%s]", line); c++; }
        P("\ntell=%ld getc=%d(%c)", (long)gztell(f), gzgetc(f), gzgetc(f));
        P(" ungetc=%d ungetc2=%d getc=%d%d", gzungetc('Z', f), gzungetc('Y', f), gzgetc(f), gzgetc(f));
        P(" seek set=%ld cur=%ld", (long)gzseek(f, 5000, SEEK_SET), (long)gzseek(f, -100, SEEK_CUR));
        P(" end-seek=%ld", (long)gzseek(f, 0, SEEK_END));
        gzgets(f, line, sizeof line);
        P(" gets-after-seek=[%s]", line);
        P(" seek back=%ld", (long)gzseek(f, 10, SEEK_SET));
        char buf[50];
        int n = gzread(f, buf, 49);
        buf[n > 0 ? n : 0] = 0;
        P(" read=%d[%s]", n, buf);
        P(" fread=%zu", gzfread(buf, 3, 10, f));
        P(" gets len1=%s len0=%s", S(gzgets(f, line, 1)), S(gzgets(f, line, 0)));
        P(" ungetc(-1)=%d eof=%d\n", gzungetc(-1, f), gzeof(f));
        /* read to end then past end */
        while (gzread(f, buf, 49) > 0) {}
        P("at end: eof=%d getc=%d eof=%d tell=%ld", gzeof(f), gzgetc(f), gzeof(f), (long)gztell(f));
        gzclearerr(f);
        P(" after clearerr eof=%d\n", gzeof(f));
        P(" read huge=%d", gzread(f, buf, 0x80000000u));
        gzerr("", f);
        gzclearerr(f);
        gzclose(f);
        P(" gzclose_r on r.gz=%d\n", gzclose_r(gzopen("r.gz", "rb")));
        f = gzopen("r.gz", "rb");
        P(" gzclose_w on read=%d\n", gzclose_w(f));
        gzclose(f);
        f = gzopen("w.gz", "wb");
        P(" gzclose_r on write=%d\n", gzclose_r(f));
        P(" gzclose=%d\n", gzclose(f));
    }
    /* non-gzip file: transparent */
    {
        write_file("plain.txt", "plain text file\nsecond line\n", 28);
        gzFile f = gzopen("plain.txt", "rb");
        char b[100];
        int n = gzread(f, b, 100);
        P("plain: direct=%d read=%d eof=%d", gzdirect(f), n, gzeof(f));
        gzrewind(f);
        P(" gets=%s", S(gzgets(f, b, 100)));
        P(" seek=%ld getc=%d ungetc=%d", (long)gzseek(f, 6, SEEK_SET), gzgetc(f), gzungetc('Q', f));
        P(" tell=%ld offset=%ld\n", (long)gztell(f), (long)gzoffset(f));
        gzclose(f);
        f = gzopen("empty.gz", "wb");
        gzclose(f);
        HF("empty written", "empty.gz");
        f = gzopen("empty.gz", "rb");
        P("empty: read=%d eof=%d direct=%d\n", gzread(f, b, 10), gzeof(f), gzdirect(f));
        gzclose(f);
        write_file("zero.dat", "", 0);
        f = gzopen("zero.dat", "rb");
        P("zero: read=%d direct=%d getc=%d\n", gzread(f, b, 10), gzdirect(f), gzgetc(f));
        gzclose(f);
    }
    /* truncated / corrupt / concatenated / trailing garbage */
    {
        size_t n;
        unsigned char *g = read_file("r.gz", &n);
        write_file("trunc.gz", g, n / 2);
        gzFile f = gzopen("trunc.gz", "rb");
        char *b = (char *)malloc(1 << 20);
        int t = 0, r;
        while ((r = gzread(f, b + t, 4096)) > 0) t += r;
        P("trunc: total=%d r=%d eof=%d", t, r, gzeof(f));
        gzerr("", f);
        gzclose(f);
        unsigned char *bad = (unsigned char *)malloc(n);
        memcpy(bad, g, n);
        bad[n / 3] ^= 0x55;
        write_file("bad.gz", bad, n);
        f = gzopen("bad.gz", "rb");
        t = 0;
        while ((r = gzread(f, b + t, 4096)) > 0) t += r;
        P("bad: total=%d r=%d", t, r);
        gzerr("", f);
        gzclose(f);
        /* concatenation + garbage */
        unsigned char *cat = (unsigned char *)malloc(2 * n + 10);
        memcpy(cat, g, n);
        memcpy(cat + n, g, n);
        memcpy(cat + 2 * n, "garbage!", 8);
        write_file("cat.gz", cat, 2 * n + 8);
        f = gzopen("cat.gz", "rb");
        t = 0;
        while ((r = gzread(f, b + t, 1000)) > 0) t += r;
        P("cat: total=%d r=%d eof=%d direct=%d", t, r, gzeof(f), gzdirect(f));
        gzerr("", f);
        P(" fread-big=%zu\n", gzfread(b, 1, 1, f));
        gzclose(f);
        /* append mode + exclusive */
        f = gzopen("app.gz", "wb");
        gzputs(f, "first member\n");
        gzclose(f);
        f = gzopen("app.gz", "ab");
        gzputs(f, "second member\n");
        gzclose(f);
        f = gzopen("app.gz", "rb");
        t = (int)gzread(f, b, 1000);
        b[t] = 0;
        P("append: read=%d [%s]\n", t, b);
        gzclose(f);
        P("exclusive existing=%d\n", gzopen("app.gz", "wbx") != NULL);
        P("open bad: nofile=%d plus=%d nomode=%d NULL path=%d\n", gzopen("/nonexistent/x.gz", "rb") != NULL, gzopen("t.gz", "r+") != NULL,
          gzopen("t.gz", "") != NULL, gzopen(NULL, "rb") != NULL);
        P("T mode read=%d\n", gzopen("t.gz", "rT") != NULL);
        free(g);
        free(bad);
        free(cat);
        free(b);
    }
    /* gzdopen, large reads direct, seek on write, small buffers */
    {
        int fd = open("d.gz", O_WRONLY | O_CREAT | O_TRUNC, 0644);
        gzFile f = gzdopen(fd, "wb");
        P("dopen w=%d bad fd=%d\n", f != NULL, gzdopen(-1, "wb") != NULL);
        gzbuffer(f, 8);
        P("seek write=%ld", (long)gzseek(f, 20000, SEEK_SET));
        P(" w=%d", gzwrite(f, "tail", 4));
        P(" seek back=%ld", (long)gzseek(f, 0, SEEK_SET));
        P(" tell=%ld close=%d\n", (long)gztell(f), gzclose(f));
        HF("dopen file", "d.gz");
        fd = open("d.gz", O_RDONLY);
        f = gzdopen(fd, "rb");
        gzbuffer(f, 64);
        unsigned char *b = (unsigned char *)malloc(30000);
        int n = gzread(f, b, 30000);
        P("read %d fnv=%016llx; gzbuffer after read=%d\n", n, fnv(FNV0, b, n), gzbuffer(f, 100));
        gzclose(f);
        f = gzopen("t.gz", "rb");
        gzbuffer(f, 16);
        gzbuffer(f, 3);
        n = gzread(f, b, 30000);
        P("big read w/ buffer 16: %d fnv=%016llx\n", n, fnv(FNV0, b, n));
        gzclose(f);
        free(b);
    }
    free(src);
}

int main(int argc, char **argv) {
    const char *sel = argc > 1 ? argv[1] : "all";
    int all = !strcmp(sel, "all");
    if (all || !strcmp(sel, "misc")) sect_misc();
    if (all || !strcmp(sel, "compress")) sect_compress();
    if (all || !strcmp(sel, "stream")) sect_stream();
    if (all || !strcmp(sel, "errors")) sect_errors();
    if (all || !strcmp(sel, "dict")) sect_dict();
    if (all || !strcmp(sel, "blocks")) sect_blocks();
    if (all || !strcmp(sel, "header")) sect_header();
    if (all || !strcmp(sel, "back")) sect_back();
    if (all || !strcmp(sel, "gz")) sect_gz();
    return 0;
}
