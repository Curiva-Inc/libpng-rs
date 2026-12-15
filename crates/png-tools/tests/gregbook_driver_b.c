/* Headless driver for readpng2.c (progressive reader): the flow of rpng2-x without the X11 window.
 * usage: driver <chunk_size> <file> */
#include <stdio.h>
#include <stdlib.h>
#include <setjmp.h>
#include "readpng2.h"

static mainprog_info mp;
static int done = 0;

static void mainprog_init(void)
{
    mp.image_data = (uch *)calloc(1, (size_t)mp.rowbytes * mp.height + 1);
    mp.row_pointers = (uch **)malloc(mp.height * sizeof(uch *) + 1);
    {
        ulg i;
        for (i = 0; i < mp.height; ++i)
            mp.row_pointers[i] = mp.image_data + i * mp.rowbytes;
    }
    printf("init w=%lu h=%lu rowbytes=%d channels=%d passes=%d bg=%d,%d,%d\n", mp.width, mp.height, mp.rowbytes,
           mp.channels, mp.passes, mp.bg_red, mp.bg_green, mp.bg_blue);
}

static void mainprog_display_row(ulg row_num)
{
    printf("row %lu pass %d\n", row_num, mp.pass);
}

static void mainprog_finish_display(void)
{
    printf("finish\n");
    done = 1;
}

int main(int argc, char **argv)
{
    size_t chunk;
    FILE *f;
    uch *buf;
    size_t n;
    int rc, first = 1;

    if (argc < 3) return 99;
    chunk = (size_t)atol(argv[1]);
    if (chunk == 0) chunk = 1;
    f = fopen(argv[2], "rb");
    if (!f) return 98;
    readpng2_version_info();

    mp.display_exponent = 2.2;
    mp.need_bgcolor = 1;
    mp.mainprog_init = mainprog_init;
    mp.mainprog_display_row = mainprog_display_row;
    mp.mainprog_finish_display = mainprog_finish_display;

    rc = readpng2_init(&mp);
    printf("init rc=%d\n", rc);
    if (rc) return rc;

    buf = (uch *)malloc(chunk);
    while ((n = fread(buf, 1, chunk, f)) > 0) {
        if (first) {
            first = 0;
            if (n >= 8) printf("sig %s\n", readpng2_check_sig(buf, 8) ? "ok" : "bad");
        }
        rc = readpng2_decode_data(&mp, buf, (ulg)n);
        if (rc) {
            printf("decode rc=%d\n", rc);
            return rc;
        }
        if (done) break;
    }
    printf("done=%d\n", done);
    if (mp.image_data) fwrite(mp.image_data, 1, (size_t)mp.rowbytes * mp.height, stdout);
    readpng2_cleanup(&mp);
    return 0;
}
