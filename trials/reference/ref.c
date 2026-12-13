/* The trials' reference: every kernel of trials/BRIEF.md written to be read, not to be fast.
 * Scalar, one thread, f64 throughout. Its outputs are the golden files every language is checked against.
 *
 *   ref <composite|blur|colour|colour-lut|path> --size S --out FILE [--scene FILE]
 *   ref scene --size S --out FILE      writes the path kernel's scene
 *   ref selftest                       checks the coverage rasteriser against polygon areas
 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint32_t hash32(uint32_t x) {
    x ^= x >> 16; x *= 0x7feb352dU; x ^= x >> 15; x *= 0x846ca68bU; x ^= x >> 16;
    return x;
}
static uint32_t H(uint32_t a, uint32_t b) { return hash32(a * 16u + b); }
static double clamp01(double v) { return v < 0 ? 0 : (v > 1 ? 1 : v); }
static uint16_t to16(double v) { return (uint16_t)floor(clamp01(v) * 65535.0 + 0.5); }

static void die(const char *m) { fprintf(stderr, "ref: %s\n", m); exit(2); }

static void write_out(const char *path, const uint16_t *img, size_t n) {
    FILE *f = fopen(path, "wb");
    if (!f || fwrite(img, 2, n, f) != n) die("could not write the output");
    fclose(f);
}

/* ---------- the test image (blur and colour) ---------- */

static void test_pixel(uint32_t S, uint32_t x, uint32_t y, uint16_t o[4]) {
    o[0] = (uint16_t)(((uint64_t)x * 65535) / (S - 1));
    o[1] = (uint16_t)(((uint64_t)y * 65535) / (S - 1));
    o[2] = (uint16_t)(hash32(y * S + x) & 0xFFFF);
    o[3] = (((x / 64) + (y / 64)) % 2 == 0) ? 65535 : 32768;
}

/* ---------- kernel 1: composite ---------- */

typedef struct { uint32_t x0, y0, w, h, a; int mode; double op; uint32_t base[3]; } Layer;

static Layer layer_params(uint32_t S, uint32_t i) {
    const uint32_t T = 256, G = S / T;
    Layer L;
    if (i == 0) {
        L.x0 = 0; L.y0 = 0; L.w = S; L.h = S; L.mode = 0; L.op = 1.0; L.a = 65535;
    } else {
        uint32_t wt = G * (8 + H(i, 2) % 17) / 32; if (wt < 1) wt = 1;
        uint32_t ht = G * (8 + H(i, 3) % 17) / 32; if (ht < 1) ht = 1;
        uint32_t xt = H(i, 0) % (G - wt + 1), yt = H(i, 1) % (G - ht + 1);
        L.x0 = xt * T; L.y0 = yt * T; L.w = wt * T; L.h = ht * T;
        L.mode = (int)(i % 8);
        L.op = (32768 + H(i, 8) % 32768) / 65535.0;
        L.a = 16384 + H(i, 7) % 49152;
    }
    for (int c = 0; c < 3; c++) L.base[c] = H(i, 4 + c) & 0xFFFF;
    return L;
}

/* The layer's premultiplied pixel and its mask at document coordinates inside its rectangle. */
static void layer_pixel(const Layer *L, uint32_t i, uint32_t x, uint32_t y, uint32_t P[4], uint32_t *m) {
    uint32_t p = hash32((x >> 3) + (y >> 3) * 1024u + i * 1048576u);
    uint32_t apx = i == 0 ? 65535 : (L->a * (128 + ((p >> 24) & 127))) / 255;
    for (int c = 0; c < 3; c++) {
        uint32_t u = (L->base[c] + ((p >> (8 * c)) & 0xFF) * 97) & 0xFFFF;
        P[c] = (uint32_t)(((uint64_t)u * apx + 32767) / 65535);
    }
    P[3] = apx;
    if (i == 0) *m = 65535;
    else if (i % 2 == 1) *m = (uint32_t)(((uint64_t)(x - L->x0) * 65535) / (L->w - 1));
    else *m = (uint32_t)(((uint64_t)(y - L->y0) * 65535) / (L->h - 1));
}

static double blend(int mode, double b, double s) {
    switch (mode) {
    case 1: return b * s;
    case 2: return b + s - b * s;
    case 3: return b <= 0.5 ? 2 * b * s : 1 - 2 * (1 - b) * (1 - s);
    case 4: return b < s ? b : s;
    case 5: return b > s ? b : s;
    case 6: return fabs(b - s);
    case 7: return b + s > 1 ? 1 : b + s;
    default: return s;
    }
}

static void composite(uint32_t S, uint16_t *out) {
    enum { NL = 20 };
    Layer L[NL];
    for (uint32_t i = 0; i < NL; i++) L[i] = layer_params(S, i);
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++) {
            double cb[3] = {0, 0, 0}, ab = 0;
            for (uint32_t i = 0; i < NL; i++) {
                const Layer *l = &L[i];
                if (x < l->x0 || x >= l->x0 + l->w || y < l->y0 || y >= l->y0 + l->h) continue;
                uint32_t P[4], m;
                layer_pixel(l, i, x, y, P, &m);
                double k = m / 65535.0 * l->op;
                double as = P[3] / 65535.0 * k, cs[3];
                for (int c = 0; c < 3; c++) cs[c] = P[c] / 65535.0 * k;
                for (int c = 0; c < 3; c++) {
                    if (l->mode == 0) {
                        cb[c] = cs[c] + cb[c] * (1 - as);
                    } else {
                        double Cs = as > 0 ? clamp01(cs[c] / as) : 0;
                        double Cb = ab > 0 ? clamp01(cb[c] / ab) : 0;
                        cb[c] = cs[c] * (1 - ab) + cb[c] * (1 - as) + as * ab * blend(l->mode, Cb, Cs);
                    }
                }
                ab = as + ab - as * ab;
            }
            uint16_t *o = out + ((size_t)y * S + x) * 4;
            for (int c = 0; c < 3; c++) o[c] = to16(cb[c]);
            o[3] = to16(ab);
        }
}

/* ---------- kernel 2: blur ---------- */

static void blur(uint32_t S, uint16_t *out) {
    enum { R = 20 };
    double w[2 * R + 1], sum = 0, sigma = R / 3.0;
    for (int k = -R; k <= R; k++) sum += w[k + R] = exp(-(double)(k * k) / (2 * sigma * sigma));
    for (int k = 0; k <= 2 * R; k++) w[k] /= sum;
    size_t n = (size_t)S * S * 4;
    uint16_t *in = malloc(n * 2), *tmp = malloc(n * 2);
    if (!in || !tmp) die("out of memory");
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++) test_pixel(S, x, y, in + ((size_t)y * S + x) * 4);
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++)
            for (int c = 0; c < 4; c++) {
                double a = 0;
                for (int k = -R; k <= R; k++) {
                    int64_t xx = (int64_t)x + k; xx = xx < 0 ? 0 : (xx >= S ? S - 1 : xx);
                    a += w[k + R] * in[((size_t)y * S + xx) * 4 + c];
                }
                tmp[((size_t)y * S + x) * 4 + c] = (uint16_t)floor(a + 0.5);
            }
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++)
            for (int c = 0; c < 4; c++) {
                double a = 0;
                for (int k = -R; k <= R; k++) {
                    int64_t yy = (int64_t)y + k; yy = yy < 0 ? 0 : (yy >= S ? S - 1 : yy);
                    a += w[k + R] * tmp[((size_t)yy * S + x) * 4 + c];
                }
                out[((size_t)y * S + x) * 4 + c] = (uint16_t)floor(a + 0.5);
            }
    free(in); free(tmp);
}

/* ---------- kernel 3: colour ---------- */

static const double M[3][3] = {
    {0.8224621, 0.1775380, 0.0000000},
    {0.0331941, 0.9668058, 0.0000000},
    {0.0170827, 0.0723974, 0.9105199},
};
static double lin(double v) { return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4); }
static double enc(double v) { return v <= 0.0031308 ? 12.92 * v : 1.055 * pow(v, 1 / 2.4) - 0.055; }

static void transform(const double in[3], double o[3]) {
    double l[3];
    for (int c = 0; c < 3; c++) l[c] = lin(in[c]);
    for (int r = 0; r < 3; r++) o[r] = enc(clamp01(M[r][0] * l[0] + M[r][1] * l[1] + M[r][2] * l[2]));
}

static void colour(uint32_t S, uint16_t *out) {
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++) {
            uint16_t p[4]; test_pixel(S, x, y, p);
            double in[3] = {p[0] / 65535.0, p[1] / 65535.0, p[2] / 65535.0}, o[3];
            transform(in, o);
            uint16_t *d = out + ((size_t)y * S + x) * 4;
            for (int c = 0; c < 3; c++) d[c] = to16(o[c]);
            d[3] = p[3];
        }
}

enum { N3 = 33 };
static void build_lut(float *lut) {
    for (int ri = 0; ri < N3; ri++)
        for (int gi = 0; gi < N3; gi++)
            for (int bi = 0; bi < N3; bi++) {
                double in[3] = {ri / 32.0, gi / 32.0, bi / 32.0}, o[3];
                transform(in, o);
                double l = 0.2126 * o[0] + 0.7152 * o[1] + 0.0722 * o[2];
                float *e = lut + ((size_t)(ri * N3 + gi) * N3 + bi) * 3;
                for (int c = 0; c < 3; c++) e[c] = (float)clamp01(l + 1.25 * (o[c] - l));
            }
}

static void colour_lut(uint32_t S, uint16_t *out) {
    static float lut[N3 * N3 * N3 * 3];
    build_lut(lut);
#define C(i, j, k, c) ((double)lut[((size_t)((i) * N3 + (j)) * N3 + (k)) * 3 + (c)])
    for (uint32_t y = 0; y < S; y++)
        for (uint32_t x = 0; x < S; x++) {
            uint16_t p[4]; test_pixel(S, x, y, p);
            int i[3]; double f[3];
            for (int c = 0; c < 3; c++) {
                double v = p[c] / 65535.0 * 32.0;
                int fl = (int)floor(v); if (fl > 31) fl = 31;
                i[c] = fl; f[c] = v - fl;
            }
            int r = i[0], g = i[1], b = i[2];
            double fr = f[0], fg = f[1], fb = f[2];
            uint16_t *d = out + ((size_t)y * S + x) * 4;
            for (int c = 0; c < 3; c++) {
                double c000 = C(r, g, b, c), c111 = C(r + 1, g + 1, b + 1, c), v;
                if (fr > fg) {
                    if (fg > fb)      v = c000 + fr * (C(r + 1, g, b, c) - c000) + fg * (C(r + 1, g + 1, b, c) - C(r + 1, g, b, c)) + fb * (c111 - C(r + 1, g + 1, b, c));
                    else if (fr > fb) v = c000 + fr * (C(r + 1, g, b, c) - c000) + fb * (C(r + 1, g, b + 1, c) - C(r + 1, g, b, c)) + fg * (c111 - C(r + 1, g, b + 1, c));
                    else              v = c000 + fb * (C(r, g, b + 1, c) - c000) + fr * (C(r + 1, g, b + 1, c) - C(r, g, b + 1, c)) + fg * (c111 - C(r + 1, g, b + 1, c));
                } else {
                    if (fb > fg)      v = c000 + fb * (C(r, g, b + 1, c) - c000) + fg * (C(r, g + 1, b + 1, c) - C(r, g, b + 1, c)) + fr * (c111 - C(r, g + 1, b + 1, c));
                    else if (fb > fr) v = c000 + fg * (C(r, g + 1, b, c) - c000) + fb * (C(r, g + 1, b + 1, c) - C(r, g + 1, b, c)) + fr * (c111 - C(r, g + 1, b + 1, c));
                    else              v = c000 + fg * (C(r, g + 1, b, c) - c000) + fr * (C(r + 1, g + 1, b, c) - C(r, g + 1, b, c)) + fb * (c111 - C(r + 1, g + 1, b, c));
                }
                d[c] = to16(v);
            }
            d[3] = p[3];
        }
#undef C
}

/* ---------- kernel 4: path fill ---------- */

typedef struct { uint16_t col[4]; uint32_t n; float *pts; } Path;
typedef struct { uint32_t size, count; Path *paths; } Scene;

static void write_scene(uint32_t S, const char *file) {
    enum { NP = 500, NV = 20 };
    FILE *f = fopen(file, "wb");
    if (!f) die("could not write the scene");
    uint32_t head[3] = {0x43534652u, S, NP};
    fwrite(head, 4, 3, f);
    for (uint32_t j = 0; j < NP; j++) {
        double R = S * (0.004 + 0.125 * (H(j, 2) % 1000) / 1000.0);
        double cx = H(j, 0) % S, cy = H(j, 1) % S;
        double phase = (H(j, 3) % 1000) / 1000.0 * 2 * M_PI / NV;
        uint32_t a = 26214 + H(j, 4) % 39322;
        uint16_t col[4];
        for (int c = 0; c < 3; c++) col[c] = (uint16_t)(((uint64_t)(H(j, 5 + c) & 0xFFFF) * a + 32767) / 65535);
        col[3] = (uint16_t)a;
        uint32_t n = NV;
        fwrite(col, 2, 4, f);
        fwrite(&n, 4, 1, f);
        for (uint32_t k = 0; k < NV; k++) {
            double th = 2 * M_PI * k / NV + phase;
            double r = k % 2 == 0 ? R : R * (0.35 + 0.3 * (H(j * 32 + k, 9) % 1000) / 1000.0);
            float p[2] = {(float)(cx + r * cos(th)), (float)(cy + r * sin(th))};
            fwrite(p, 4, 2, f);
        }
    }
    fclose(f);
}

static Scene read_scene(const char *file) {
    Scene s;
    FILE *f = fopen(file, "rb");
    uint32_t head[3];
    if (!f || fread(head, 4, 3, f) != 3 || head[0] != 0x43534652u) die("could not read the scene");
    s.size = head[1]; s.count = head[2];
    s.paths = calloc(s.count, sizeof(Path));
    for (uint32_t j = 0; j < s.count; j++) {
        Path *p = &s.paths[j];
        if (fread(p->col, 2, 4, f) != 4 || fread(&p->n, 4, 1, f) != 1) die("short scene");
        p->pts = malloc(p->n * 8);
        if (fread(p->pts, 4, p->n * 2, f) != p->n * 2) die("short scene");
    }
    fclose(f);
    return s;
}

/* Exact-area coverage by signed-area accumulation: each line deposits, row by row, the area it leaves to its right
 * in the cells it crosses; a running sum along a row then gives each pixel's covered area. Buffer is w+2 wide. */
static void draw_line(double *a, int w, int h, double x0p, double y0p, double x1p, double y1p) {
    if (y0p == y1p) return;
    double dir = 1, px0 = x0p, py0 = y0p, px1 = x1p, py1 = y1p;
    if (py0 > py1) { dir = -1; px0 = x1p; py0 = y1p; px1 = x0p; py1 = y0p; }
    double dxdy = (px1 - px0) / (py1 - py0), x = px0;
    int ystart = (int)floor(py0); if (ystart < 0) { x -= py0 * dxdy; ystart = 0; }
    int yend = (int)ceil(py1); if (yend > h) yend = h;
    for (int y = ystart; y < yend; y++) {
        double *row = a + (size_t)y * (w + 2);
        double dy = fmin(y + 1.0, py1) - fmax((double)y, py0);
        double xnext = x + dxdy * dy, d = dy * dir;
        double xa = x < xnext ? x : xnext, xb = x < xnext ? xnext : x;
        double xaf = floor(xa); int xai = (int)xaf;
        double xbc = ceil(xb); int xbi = (int)xbc;
        if (xbi <= xai + 1) {
            double xmf = 0.5 * (x + xnext) - xaf;
            row[xai] += d - d * xmf;
            row[xai + 1] += d * xmf;
        } else {
            double s = 1.0 / (xb - xa), xa_f = xa - xaf;
            double a0 = 0.5 * s * (1 - xa_f) * (1 - xa_f);
            double xb_f = xb - xbc + 1.0, am = 0.5 * s * xb_f * xb_f;
            row[xai] += d * a0;
            if (xbi == xai + 2) {
                row[xai + 1] += d * (1 - a0 - am);
            } else {
                double a1 = s * (1.5 - xa_f);
                row[xai + 1] += d * (a1 - a0);
                for (int xi = xai + 2; xi < xbi - 1; xi++) row[xi] += d * s;
                double a2 = a1 + (xbi - xai - 3) * s;
                row[xbi - 1] += d * (1 - a2 - am);
            }
            row[xbi] += d * am;
        }
        x = xnext;
    }
}

/* Coverage of one path over its bounding box (bx, by, bw, bh), into cov[bh][bw]. */
static double *path_coverage(const Path *p, int *bx, int *by, int *bw, int *bh) {
    double minx = 1e30, miny = 1e30, maxx = -1e30, maxy = -1e30;
    for (uint32_t k = 0; k < p->n; k++) {
        double x = p->pts[2 * k], y = p->pts[2 * k + 1];
        minx = fmin(minx, x); maxx = fmax(maxx, x); miny = fmin(miny, y); maxy = fmax(maxy, y);
    }
    *bx = (int)floor(minx); *by = (int)floor(miny);
    *bw = (int)ceil(maxx) - *bx + 1; *bh = (int)ceil(maxy) - *by + 1;
    int w = *bw, h = *bh;
    double *acc = calloc((size_t)(w + 2) * h, sizeof(double));
    for (uint32_t k = 0; k < p->n; k++) {
        uint32_t k1 = (k + 1) % p->n;
        draw_line(acc, w, h, p->pts[2 * k] - *bx, p->pts[2 * k + 1] - *by, p->pts[2 * k1] - *bx, p->pts[2 * k1 + 1] - *by);
    }
    double *cov = malloc((size_t)w * h * sizeof(double));
    for (int y = 0; y < h; y++) {
        double s = 0;
        for (int x = 0; x < w; x++) {
            s += acc[(size_t)y * (w + 2) + x];
            double c = fabs(s);
            cov[(size_t)y * w + x] = c > 1 ? 1 : c;
        }
    }
    free(acc);
    return cov;
}

static void path(uint32_t S, const char *scene_file, uint16_t *out) {
    Scene sc = read_scene(scene_file);
    if (sc.size != S) die("the scene was made for another size");
    size_t n = (size_t)S * S * 4;
    double *img = malloc(n * sizeof(double));
    for (size_t i = 0; i < n; i++) img[i] = 1.0;
    for (uint32_t j = 0; j < sc.count; j++) {
        const Path *p = &sc.paths[j];
        int bx, by, bw, bh;
        double *cov = path_coverage(p, &bx, &by, &bw, &bh);
        double src[4];
        for (int c = 0; c < 4; c++) src[c] = p->col[c] / 65535.0;
        for (int y = 0; y < bh; y++) {
            int Y = by + y; if (Y < 0 || Y >= (int)S) continue;
            for (int x = 0; x < bw; x++) {
                int X = bx + x; if (X < 0 || X >= (int)S) continue;
                double cv = cov[(size_t)y * bw + x];
                if (cv == 0) continue;
                double *d = img + ((size_t)Y * S + X) * 4;
                for (int c = 0; c < 4; c++) d[c] = src[c] * cv + d[c] * (1 - src[3] * cv);
            }
        }
        free(cov);
    }
    for (size_t i = 0; i < n; i++) out[i] = to16(img[i]);
    free(img);
}

/* The rasteriser against the shoelace area of polygons wholly inside their box, and a unit square's pixels. */
static int selftest(void) {
    int bad = 0;
    for (uint32_t j = 0; j < 200; j++) {
        Path p; p.n = 20; p.pts = malloc(p.n * 8);
        double R = 3 + (H(j, 2) % 1000) / 10.0, cx = 500.3, cy = 400.7;
        for (uint32_t k = 0; k < p.n; k++) {
            double th = 2 * M_PI * k / p.n + 0.1 * j, r = k % 2 ? R * 0.5 : R;
            p.pts[2 * k] = (float)(cx + r * cos(th)); p.pts[2 * k + 1] = (float)(cy + r * sin(th));
        }
        double area = 0;
        for (uint32_t k = 0; k < p.n; k++) {
            uint32_t k1 = (k + 1) % p.n;
            area += (double)p.pts[2 * k] * p.pts[2 * k1 + 1] - (double)p.pts[2 * k1] * p.pts[2 * k + 1];
        }
        area = fabs(area) / 2;
        int bx, by, bw, bh;
        double *cov = path_coverage(&p, &bx, &by, &bw, &bh), sum = 0;
        for (size_t i = 0; i < (size_t)bw * bh; i++) sum += cov[i];
        if (fabs(sum - area) > 1e-6 * area) { fprintf(stderr, "path %u: coverage %f, area %f\n", j, sum, area); bad++; }
        free(cov); free(p.pts);
    }
    Path sq; sq.n = 4; float pts[8] = {10.25f, 10.5f, 12.25f, 10.5f, 12.25f, 11.5f, 10.25f, 11.5f}; sq.pts = pts;
    int bx, by, bw, bh;
    double *cov = path_coverage(&sq, &bx, &by, &bw, &bh);
    /* Row 10 holds y in [10.5, 11.5): half of rows 10 and 11. Columns 10..12: 0.75, 1, 0.25 of x. */
    double want[3] = {0.375, 0.5, 0.125};
    for (int x = 0; x < 3; x++)
        if (fabs(cov[(size_t)0 * bw + x] - want[x]) > 1e-9) { fprintf(stderr, "square: %d is %f not %f\n", x, cov[x], want[x]); bad++; }
    free(cov);
    printf("{\"selftest\":%s}\n", bad ? "false" : "true");
    return bad ? 1 : 0;
}

int main(int argc, char **argv) {
    if (argc >= 2 && !strcmp(argv[1], "selftest")) return selftest();
    if (argc < 2) die("usage: ref <composite|blur|colour|colour-lut|path|scene|selftest> --size S --out FILE [--scene FILE]");
    const char *kernel = argv[1], *outp = NULL, *scene = NULL;
    uint32_t S = 8192;
    for (int i = 2; i + 1 < argc; i += 2) {
        if (!strcmp(argv[i], "--size")) S = (uint32_t)atoi(argv[i + 1]);
        else if (!strcmp(argv[i], "--out")) outp = argv[i + 1];
        else if (!strcmp(argv[i], "--scene")) scene = argv[i + 1];
        else die("unknown option");
    }
    if (S < 256 || S % 256) die("the size must be a multiple of 256");
    if (!outp) die("--out is needed");
    if (!strcmp(kernel, "scene")) { write_scene(S, outp); return 0; }
    size_t n = (size_t)S * S * 4;
    uint16_t *out = calloc(n, 2);
    if (!out) die("out of memory");
    if (!strcmp(kernel, "composite")) composite(S, out);
    else if (!strcmp(kernel, "blur")) blur(S, out);
    else if (!strcmp(kernel, "colour")) colour(S, out);
    else if (!strcmp(kernel, "colour-lut")) colour_lut(S, out);
    else if (!strcmp(kernel, "path")) { if (!scene) die("--scene is needed"); path(S, scene, out); }
    else die("unknown kernel");
    write_out(outp, out, n);
    return 0;
}
