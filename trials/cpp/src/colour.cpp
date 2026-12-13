// Kernel 3: the colour transform (sRGB-encoded in, a linear 3 x 3 matrix, sRGB-encoded out) and the 3D LUT.
//
// As an ICC engine does, the transform's input curve is a table of every 16-bit value (exact), and its output curve
// a table of 4,096 steps read with linear interpolation; both are made once, with the transform. Eight pixels at a
// time: the tables are read with a gather (one instruction on AVX2, lane by lane on wasm). The LUT is read the same
// way, its tetrahedron chosen per lane by selects rather than branches.
#include "colour.hpp"

#include "simd.hpp"

#include <algorithm>
#include <cmath>
#include <stdexcept>

namespace rf {
namespace {

using namespace simd;

double srgb_decode(double v) { return v <= 0.04045 ? v / 12.92 : std::pow((v + 0.055) / 1.055, 2.4); }
double srgb_encode(double v) { return v <= 0.0031308 ? 12.92 * v : 1.055 * std::pow(v, 1 / 2.4) - 0.055; }

inline std::uint16_t round16(float v) { return std::uint16_t(std::clamp(v, 0.f, 1.f) * 65535.f + 0.5f); }

// Rows of a row-major image handed out in items of about 64K pixels.
template <class Row>
void for_rows(Pool &pool, std::uint32_t width, std::uint32_t height, Row &&row) {
    const std::uint32_t per = std::max<std::uint32_t>(1, (1u << 16) / width);
    pool.for_each((height + per - 1) / per, [&](std::size_t item, unsigned) {
        const std::uint32_t y0 = std::uint32_t(item) * per, y1 = std::min(height, y0 + per);
        for (std::uint32_t y = y0; y < y1; ++y) row(y);
    });
}

} // namespace

Colour::Colour(const double matrix[9]) : lin(65536), enc(enc_steps + 1) {
    for (int i = 0; i < 9; ++i) m[i] = float(matrix[i]);
    for (std::size_t i = 0; i < lin.size(); ++i) lin[i] = float(srgb_decode(double(i) / 65535.0));
    for (std::size_t i = 0; i < enc.size(); ++i) enc[i] = float(srgb_encode(double(i) / enc_steps));
}

float Colour::encode(float v) const {
    const float x = std::clamp(v, 0.f, 1.f) * float(enc_steps);
    const int i = std::min(int(x), enc_steps - 1);
    return enc[i] + (x - float(i)) * (enc[i + 1] - enc[i]);
}

void colour(Pool &pool, const Colour &t, std::uint32_t width, std::uint32_t height, const std::uint16_t *in,
            std::uint16_t *out) {
    const float *lin = t.lin.data(), *enc = t.enc.data(), *m = t.m;
    for_rows(pool, width, height, [&](std::uint32_t y) {
        const std::uint16_t *src = in + std::size_t(y) * width * 4;
        std::uint16_t *dst = out + std::size_t(y) * width * 4;
        std::uint32_t x = 0;
        for (; x + lanes <= width; x += lanes, src += 4 * lanes, dst += 4 * lanes) {
            const Rgba32 p = load_rgba16_i32(src);
            const f32x8 r = gather(lin, p.r), g = gather(lin, p.g), b = gather(lin, p.b);
            auto encode = [enc](f32x8 v) {
                const f32x8 x = clamp01(v) * float(Colour::enc_steps);
                const i32x8 i = to_i32(min(x, splat(float(Colour::enc_steps - 1))));
                const f32x8 lo = gather(enc, i), hi = gather(enc, i + 1);
                return round16(lo + (x - to_f32(i)) * (hi - lo));
            };
            store_rgba16(dst, encode(m[0] * r + m[1] * g + m[2] * b), encode(m[3] * r + m[4] * g + m[5] * b),
                         encode(m[6] * r + m[7] * g + m[8] * b), p.a);
        }
        for (; x < width; ++x, src += 4, dst += 4) {
            const float r = lin[src[0]], g = lin[src[1]], b = lin[src[2]];
            for (int c = 0; c < 3; ++c) dst[c] = round16(t.encode(m[3 * c] * r + m[3 * c + 1] * g + m[3 * c + 2] * b));
            dst[3] = src[3];
        }
    });
}

void lut3d(Pool &pool, const float *lut, std::uint32_t n, std::uint32_t width, std::uint32_t height,
           const std::uint16_t *in, std::uint16_t *out) {
    if (n < 2) throw std::invalid_argument("a 3D LUT needs at least two entries a side");
    const std::int32_t sb = 3, sg = 3 * std::int32_t(n), sr = sg * std::int32_t(n), last = std::int32_t(n) - 2;
    const float scale = float(n - 1) / 65535.f;
    for_rows(pool, width, height, [&](std::uint32_t y) {
        const std::uint16_t *src = in + std::size_t(y) * width * 4;
        std::uint16_t *dst = out + std::size_t(y) * width * 4;
        std::uint32_t x = 0;
        for (; x + lanes <= width; x += lanes, src += 4 * lanes, dst += 4 * lanes) {
            const Rgba32 p = load_rgba16_i32(src);
            const f32x8 vr = to_f32(p.r) * scale, vg = to_f32(p.g) * scale, vb = to_f32(p.b) * scale;
            const i32x8 top = i32x8{} + last;
            const i32x8 ir = min(to_i32(vr), top), ig = min(to_i32(vg), top), ib = min(to_i32(vb), top);
            const f32x8 fr = vr - to_f32(ir), fg = vg - to_f32(ig), fb = vb - to_f32(ib);
            // The tetrahedron, as the reference branches (ties to the later cases): the corner A after c000 along
            // the largest fraction, B along the two largest, with f1 >= f2 >= f3 their weights.
            const i32x8 m1 = fr > fg, m2 = fg > fb, m3 = fr > fb, m4 = fb > fg, m5 = fb > fr;
            const i32x8 oa = m1 ? ((m2 | m3) ? sr : sb) : (m4 ? sb : sg);
            const i32x8 ob = m1 ? (m2 ? sr + sg : sr + sb) : ((m4 | m5) ? sg + sb : sr + sg);
            const f32x8 f1 = m1 ? ((m2 | m3) ? fr : fb) : (m4 ? fb : fg);
            const f32x8 f2 = m1 ? (m2 ? fg : (m3 ? fb : fr)) : (m4 ? fg : (m5 ? fb : fr));
            const f32x8 f3 = m1 ? (m2 ? fb : fg) : ((m4 | m5) ? fr : fb);
            const i32x8 base = ir * sr + ig * sg + ib * sb;
            auto channel = [&](int c) {
                const float *l = lut + c;
                const f32x8 c000 = gather(l, base), ca = gather(l, base + oa), cb = gather(l, base + ob),
                            c111 = gather(l, base + (sr + sg + sb));
                return round16(c000 + f1 * (ca - c000) + f2 * (cb - ca) + f3 * (c111 - cb));
            };
            store_rgba16(dst, channel(0), channel(1), channel(2), p.a);
        }
        for (; x < width; ++x, src += 4, dst += 4) {
            float f[3];
            std::int32_t i[3];
            for (int c = 0; c < 3; ++c) {
                const float v = float(src[c]) * scale;
                i[c] = std::min(std::int32_t(v), last);
                f[c] = v - float(i[c]);
            }
            const float fr = f[0], fg = f[1], fb = f[2];
            std::int32_t oa, ob;
            float f1, f2, f3;
            if (fr > fg) {
                if (fg > fb) oa = sr, ob = sr + sg, f1 = fr, f2 = fg, f3 = fb;
                else if (fr > fb) oa = sr, ob = sr + sb, f1 = fr, f2 = fb, f3 = fg;
                else oa = sb, ob = sr + sb, f1 = fb, f2 = fr, f3 = fg;
            } else {
                if (fb > fg) oa = sb, ob = sg + sb, f1 = fb, f2 = fg, f3 = fr;
                else if (fb > fr) oa = sg, ob = sg + sb, f1 = fg, f2 = fb, f3 = fr;
                else oa = sg, ob = sr + sg, f1 = fg, f2 = fr, f3 = fb;
            }
            const float *e = lut + i[0] * sr + i[1] * sg + i[2] * sb;
            for (int c = 0; c < 3; ++c) {
                const float c000 = e[c], ca = e[oa + c], cb = e[ob + c], c111 = e[sr + sg + sb + c];
                dst[c] = round16(c000 + f1 * (ca - c000) + f2 * (cb - ca) + f3 * (c111 - cb));
            }
            dst[3] = src[3];
        }
    });
}

} // namespace rf
