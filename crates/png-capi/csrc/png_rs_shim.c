/* png_rs_shim.c - the only non-Rust code of the port: setjmp/longjmp plumbing for the C ABI of png-capi.
 *
 * Contract (PORTING.md "setjmp / longjmp contract"):
 *  - The Rust core never longjmps; it returns Err up to the exported C function, which drops every local with a
 *    destructor and then calls png_rs_raise(), which longjmps to the application's jmp_buf (or abort()s).
 *  - Every user callback is invoked through one of the png_rs_call_* wrappers below.  A wrapper pushes a guard
 *    (a jmp_buf on this C frame, kept on a thread-local list) around the call.  If the callback (or png_error() /
 *    png_longjmp() called inside it) longjmps, png_rs_raise() finds the guard of the same png_struct and jumps to
 *    it instead of the application's jmp_buf; the wrapper then returns non-zero with the longjmp value and the Rust
 *    caller turns that into an error value that is propagated normally.  A longjmp therefore only ever skips C
 *    frames and Rust frames without destructors.
 */
#include <setjmp.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

struct png_rs_guard {
   const void *png;
   size_t idx; /* position in the thread's guard stack */
   jmp_buf jb;
};

/* The guard stack lives in thread-local heap memory (not linked through the C frames), so that guards whose frames
 * were skipped by an application longjmp can be recognised and dropped without reading their dead frames. */
struct png_rs_entry {
   const void *png;
   struct png_rs_guard *g;
};
static __thread struct png_rs_entry *png_rs_stack;
static __thread size_t png_rs_depth, png_rs_cap;

/* A callback may longjmp straight to the application's jmp_buf (longjmp(png_jmpbuf(png_ptr), v)), skipping the
 * wrapper frame that owns its guard.  Such a guard is dead: its frame lies below (the stack grows down) the frame
 * of whoever runs now.  Dead guards are dropped before the guard stack is used or extended. */
void png_rs_trim(const void *sp)
{
   while (png_rs_depth > 0 && (const char *)png_rs_stack[png_rs_depth - 1].g <= (const char *)sp)
      png_rs_depth--;
}

static void png_rs_push(struct png_rs_guard *g)
{
   if (png_rs_depth == png_rs_cap)
   {
      size_t nc = png_rs_cap ? png_rs_cap * 2 : 16;
      struct png_rs_entry *n = (struct png_rs_entry *)realloc(png_rs_stack, nc * sizeof *n);
      if (n == NULL)
         abort();
      png_rs_stack = n;
      png_rs_cap = nc;
   }
   g->idx = png_rs_depth;
   png_rs_stack[png_rs_depth].png = g->png;
   png_rs_stack[png_rs_depth].g = g;
   png_rs_depth++;
}

/* GUARD_BEGIN/GUARD_END: `png` identifies the png_struct, `jv` receives the longjmp value. */
#define GUARD_BEGIN(png_) \
   struct png_rs_guard g; \
   volatile int v; \
   png_rs_trim(__builtin_frame_address(0)); \
   g.png = (png_); \
   if ((v = setjmp(g.jb)) != 0) { \
      png_rs_depth = g.idx; \
      *jv = v; \
      return 1; \
   } \
   png_rs_push(&g);

#define GUARD_END() \
   png_rs_depth = g.idx; \
   *jv = 0; \
   return 0;

/* png_longjmp() semantics: jump to the guard of this png_struct if a callback is running, else to the
 * application's jmp_buf through its longjmp function, else abort() (PNG_ABORT). */
void png_rs_raise(void *png, void (*longjmp_fn)(void *, int), void *buf, int val)
{
   size_t i;
   png_rs_trim(__builtin_frame_address(0));
   for (i = png_rs_depth; i > 0; i--)
   {
      if (png_rs_stack[i - 1].png == png)
         longjmp(png_rs_stack[i - 1].g->jb, val != 0 ? val : 1);
   }
   if (longjmp_fn != NULL && buf != NULL)
      longjmp_fn(buf, val);
   abort();
}

/* sizeof(jmp_buf) of this C library (diagnostic only). */
size_t png_rs_jmp_buf_size(void)
{
   return sizeof(jmp_buf);
}

/* png_error_ptr: error and warning handlers. */
int png_rs_call_error(void *png, void (*fn)(void *, const char *), const char *msg, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, msg);
   GUARD_END()
}

/* png_rw_ptr: read and write data callbacks. */
int png_rs_call_rw(void *png, void (*fn)(void *, unsigned char *, size_t), unsigned char *buf, size_t n, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, buf, n);
   GUARD_END()
}

/* png_flush_ptr */
int png_rs_call_flush(void *png, void (*fn)(void *), int *jv)
{
   GUARD_BEGIN(png)
   fn(png);
   GUARD_END()
}

/* png_read_status_ptr / png_write_status_ptr */
int png_rs_call_status(void *png, void (*fn)(void *, uint32_t, int), uint32_t row, int pass, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, row, pass);
   GUARD_END()
}

/* png_user_transform_ptr */
int png_rs_call_transform(void *png, void (*fn)(void *, void *, unsigned char *), void *row_info,
    unsigned char *row, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, row_info, row);
   GUARD_END()
}

/* png_user_chunk_ptr: *ret receives the callback's return value. */
int png_rs_call_chunk(void *png, int (*fn)(void *, void *), void *chunk, int *ret, int *jv)
{
   volatile int r = 0;
   GUARD_BEGIN(png)
   r = fn(png, chunk);
   *ret = r;
   GUARD_END()
}

/* png_progressive_info_ptr / png_progressive_end_ptr */
int png_rs_call_info(void *png, void (*fn)(void *, void *), void *info, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, info);
   GUARD_END()
}

/* png_progressive_row_ptr */
int png_rs_call_row(void *png, void (*fn)(void *, unsigned char *, uint32_t, int), unsigned char *row,
    uint32_t row_num, int pass, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, row, row_num, pass);
   GUARD_END()
}

/* png_malloc_ptr / png_free_ptr */
int png_rs_call_malloc(void *png, void *(*fn)(void *, size_t), size_t n, void **ret, int *jv)
{
   GUARD_BEGIN(png)
   *ret = fn(png, n);
   GUARD_END()
}

int png_rs_call_free(void *png, void (*fn)(void *, void *), void *p, int *jv)
{
   GUARD_BEGIN(png)
   fn(png, p);
   GUARD_END()
}
