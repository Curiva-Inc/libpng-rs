/* gzprintf.c -- the only non-Rust file of zlib-capi.
 *
 * gzprintf() is C-variadic and gzvprintf() takes a va_list, neither of which can be defined in stable Rust. This
 * shim does exactly the part of gzwrite.c:gzvprintf() that needs the C varargs machinery (the vsnprintf() call into
 * the stream's input buffer); everything before (state checks, gz_init, seek handling, buffer selection) and after
 * (length check, buffer/position update, flushing the first half) is done by the Rust functions below, which are a
 * faithful port of the rest of gzvprintf().
 *
 * The shim's functions are named zcapi_gzprintf / zcapi_gzvprintf; the exported zlib names `gzprintf` / `gzvprintf` are
 * Rust `#[naked]` tail-call trampolines in src/gz.rs (a Rust cdylib only exports symbols Rust itself defines, and the
 * trampoline forwards the argument registers/stack untouched, which is exactly what a C-variadic call needs).
 */
#include <stdarg.h>
#include <stdio.h>

typedef struct gzFile_s *gzFile;

/* Rust side (crates/zlib-capi/src/gz.rs). begin returns 1 when printing may proceed (then *next / *size describe the
   free space and next[size - 1] has been zeroed), otherwise 0 with the value gzvprintf() must return in *ret. */
extern int zcapi_gzprintf_begin(gzFile file, char **next, unsigned *size, int *ret);
extern int zcapi_gzprintf_end(gzFile file, char *next, unsigned size, int len);

int zcapi_gzvprintf(gzFile file, const char *format, va_list va) {
    char *next;
    unsigned size;
    int ret, len;

    if (!zcapi_gzprintf_begin(file, &next, &size, &ret))
        return ret;
    len = vsnprintf(next, size, format, va);
    return zcapi_gzprintf_end(file, next, size, len);
}

int zcapi_gzprintf(gzFile file, const char *format, ...) {
    va_list va;
    int ret;

    va_start(va, format);
    ret = zcapi_gzvprintf(file, format, va);
    va_end(va);
    return ret;
}
