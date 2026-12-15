// Corpus driver for the original oss-fuzz harnesses (no libFuzzer): runs LLVMFuzzerTestOneInput on every file
// argument, printing "== <path>" to stderr before each input (the libpng default handlers print the rest).
#include <stdint.h>
#include <stdio.h>
#include <vector>

extern "C" int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size);

int main(int argc, char **argv)
{
    for (int i = 1; i < argc; i++) {
        FILE *f = fopen(argv[i], "rb");
        if (!f) continue;
        std::vector<uint8_t> v;
        uint8_t buf[65536];
        size_t n;
        while ((n = fread(buf, 1, sizeof buf, f)) > 0) v.insert(v.end(), buf, buf + n);
        fclose(f);
        fprintf(stderr, "== %s\n", argv[i]);
        LLVMFuzzerTestOneInput(v.data(), v.size());
    }
    return 0;
}
