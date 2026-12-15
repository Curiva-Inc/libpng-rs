/* Scripted driver over the ORIGINAL libpng (one copy per variant, see ../build.rs). Unity build: the .inc files
 * below are part of this translation unit. Transcript format and op semantics: docs/difftest.md. */
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>

#include "png.h"
#include "drv.h"

enum {
#define OP(n) OP_##n,
#include "ops.def"
#undef OP
   OP_COUNT_
};

#include "drv_common.inc"
#include "drv_ops.inc"
#include "drv_dump.inc"
#include "drv_read.inc"
#include "drv_write.inc"
#include "drv_simple.inc"
