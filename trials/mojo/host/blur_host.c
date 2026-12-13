/* A C host calling the Mojo blur through librocket.so: makes the brief's test image, blurs it, writes the raw output.
 *   blur_host SIZE THREADS OUT */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern int32_t rocket_blur(const uint16_t *src, uint16_t *dst, int64_t size, int64_t threads);

static uint32_t hash32(uint32_t x) {
    x ^= x >> 16; x *= 0x7feb352dU; x ^= x >> 15; x *= 0x846ca68bU; x ^= x >> 16;
    return x;
}

int main(int argc, char **argv) {
    if (argc != 4) { fprintf(stderr, "usage: blur_host SIZE THREADS OUT\n"); return 2; }
    uint32_t S = (uint32_t)atoi(argv[1]);
    size_t n = (size_t)S * S * 4;
    uint16_t *src = malloc(n * 2), *dst = malloc(n * 2);
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++) {
            uint16_t *o = src + ((size_t)y * S + x) * 4;
            o[0] = (uint16_t)(((uint64_t)x * 65535) / (S - 1));
            o[1] = (uint16_t)(((uint64_t)y * 65535) / (S - 1));
            o[2] = (uint16_t)(hash32(y * S + x) & 0xFFFF);
            o[3] = ((x / 64 + y / 64) % 2 == 0) ? 65535 : 32768;
        }
    if (rocket_blur(src, dst, S, atoi(argv[2])) != 0) { fprintf(stderr, "blur_host: rocket_blur refused\n"); return 1; }
    FILE *f = fopen(argv[3], "wb");
    if (!f || fwrite(dst, 2, n, f) != n) { fprintf(stderr, "blur_host: could not write\n"); return 1; }
    fclose(f);
    free(src); free(dst);
    return 0;
}
