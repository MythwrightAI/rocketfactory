/* Compares two raw RGBA16 outputs value by value: compare A B TOLERANCE.
 * Prints one JSON line (largest difference, mean difference, how many values are over the tolerance) and exits 0
 * only when every value is within it. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 4) { fprintf(stderr, "usage: compare A B TOLERANCE\n"); return 2; }
    FILE *a = fopen(argv[1], "rb"), *b = fopen(argv[2], "rb");
    if (!a || !b) { printf("{\"ok\":false,\"error\":\"missing file\"}\n"); return 1; }
    long tol = atol(argv[3]);
    enum { N = 1 << 16 };
    static uint16_t x[N], y[N];
    uint64_t count = 0, over = 0, sum = 0, first_over = 0;
    long maxd = 0;
    for (;;) {
        size_t na = fread(x, 2, N, a), nb = fread(y, 2, N, b);
        if (na != nb) { printf("{\"ok\":false,\"error\":\"sizes differ\"}\n"); return 1; }
        if (na == 0) break;
        for (size_t i = 0; i < na; i++) {
            long d = (long)x[i] - (long)y[i]; if (d < 0) d = -d;
            if (d > maxd) maxd = d;
            if (d > tol && over++ == 0) first_over = count + i;
            sum += (uint64_t)d;
        }
        count += na;
    }
    int ok = count > 0 && maxd <= tol;
    printf("{\"ok\":%s,\"values\":%llu,\"max_diff\":%ld,\"mean_diff\":%.6f,\"over\":%llu,\"first_over\":%llu,\"tolerance\":%ld}\n",
           ok ? "true" : "false", (unsigned long long)count, maxd, count ? (double)sum / count : 0.0,
           (unsigned long long)over, (unsigned long long)first_over, tol);
    return ok ? 0 : 1;
}
