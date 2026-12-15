/* Shared helpers of the zlib-capi differential C programs (test side only): a deterministic PRNG, data generators
 * and an FNV-1a hash used to print compact fingerprints of buffers and call traces. The programs are compiled once
 * against the original C zlib and once against the Rust zlib-capi library; their stdout must be identical. */
#ifndef COMMON_H
#define COMMON_H
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zlib.h"

static unsigned long long rs_state = 88172645463325252ULL;
static unsigned rnd(void) {
    rs_state ^= rs_state << 13;
    rs_state ^= rs_state >> 7;
    rs_state ^= rs_state << 17;
    return (unsigned)(rs_state >> 11);
}
static unsigned rndn(unsigned n) { return n ? rnd() % n : 0; }

static unsigned long long fnv(unsigned long long h, const void *p, size_t n) {
    const unsigned char *q = (const unsigned char *)p;
    while (n--) { h ^= *q++; h *= 1099511628211ULL; }
    return h;
}
#define FNV0 14695981039346656037ULL
static unsigned long long fnvi(unsigned long long h, long long v) { return fnv(h, &v, sizeof v); }

/* kind: 0 zeros, 1 random, 2 text-like, 3 repeating pattern, 4 mixed runs, 5 low-entropy bytes */
static unsigned char *gen(int kind, size_t n) {
    static const char *words[] = {"the ", "quick ", "brown ", "fox ", "jumps ", "over ", "lazy ", "dog ", "zlib ",
                                  "deflate ", "inflate ", "stream ", "window ", "huffman ", "\n", "libpng ", "rust "};
    unsigned char *b = (unsigned char *)calloc(n ? n : 1, 1);
    size_t i = 0;
    switch (kind) {
    case 0: break;
    case 1: for (i = 0; i < n; i++) b[i] = (unsigned char)rnd(); break;
    case 2:
        while (i < n) {
            const char *w = words[rndn(17)];
            size_t l = strlen(w);
            for (size_t j = 0; j < l && i < n; j++) b[i++] = (unsigned char)w[j];
        }
        break;
    case 3: {
        unsigned pl = 1 + rndn(40);
        unsigned char pat[40];
        for (unsigned j = 0; j < pl; j++) pat[j] = (unsigned char)rnd();
        for (i = 0; i < n; i++) b[i] = pat[i % pl];
        break;
    }
    case 4:
        while (i < n) {
            unsigned run = 1 + rndn(300);
            int k = rndn(3);
            unsigned char v = (unsigned char)rnd();
            for (unsigned j = 0; j < run && i < n; j++, i++)
                b[i] = k == 0 ? v : k == 1 ? (unsigned char)rnd() : (unsigned char)(v + j);
        }
        break;
    default: for (i = 0; i < n; i++) b[i] = (unsigned char)(rnd() & 3); break;
    }
    return b;
}
#endif
