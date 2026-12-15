/* Headless driver for the readpng.c / readppm.c API (the same four functions rpng-x calls):
 * usage: driver <display_exponent> <file> */
#include <stdio.h>
#include <stdlib.h>
#include "readpng.h"

int main(int argc, char **argv)
{
    double exponent;
    FILE *f;
    ulg w = 0, h = 0, rowbytes = 0;
    int rc, channels = 0;
    uch r, g, b, *img;

    if (argc < 3) return 99;
    exponent = atof(argv[1]);
    f = fopen(argv[2], "rb");
    if (!f) { printf("cannot open\n"); return 98; }
    readpng_version_info();
    rc = readpng_init(f, &w, &h);
    printf("init rc=%d w=%lu h=%lu\n", rc, rc ? 0UL : w, rc ? 0UL : h);
    if (rc) return rc;
    rc = readpng_get_bgcolor(&r, &g, &b);
    if (rc == 0)
        printf("bgcolor rc=0 r=%d g=%d b=%d\n", r, g, b);
    else
        printf("bgcolor rc=%d\n", rc);
    img = readpng_get_image(exponent, &channels, &rowbytes);
    if (!img) {
        printf("image NULL\n");
    } else {
        printf("image channels=%d rowbytes=%lu\n", channels, rowbytes);
        fwrite(img, 1, rowbytes * h, stdout);
    }
    readpng_cleanup(1);
    return 0;
}
