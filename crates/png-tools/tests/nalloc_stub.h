/* Stand-in for contrib/oss-fuzz/nalloc.h: the allocation-failure injection (libFuzzer only) is out of scope. */
#ifndef NALLOC_STUB_H
#define NALLOC_STUB_H
#include <stddef.h>
#include <stdint.h>
static inline void nalloc_init(const char *prog) { (void)prog; }
static inline void nalloc_start(const uint8_t *data, size_t size) { (void)data; (void)size; }
static inline void nalloc_end(void) {}
#endif
