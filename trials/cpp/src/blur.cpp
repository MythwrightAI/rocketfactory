// Kernel 2: the separable Gaussian blur.
//
// The image is cut into blocks of `block_w` columns by `block_h` rows, run in parallel. For a block, the horizontal
// pass is made for its rows and `r` rows above and below (rounded to 16 bits, kept as f32 in a buffer of the
// worker's that stays in L2), then the vertical pass reads that buffer and writes the block's output. So the input
// is read once and the output written once, and the passes' intermediate image never reaches memory. Both passes
// run on the interleaved channels directly: a pixel's channel c at x is element 4x + c of a row, so a tap is a
// stride of four floats and eight outputs (two pixels) are one vector.
#include "blur.hpp"

#include "simd.hpp"

#include <algorithm>
#include <memory>
#include <stdexcept>
#include <vector>

namespace rf {
namespace {

using namespace simd;

constexpr std::uint32_t block_w = 128; // pixels: a buffer row is 2 KB
constexpr std::uint32_t block_h = 256; // rows: the buffer is (256 + 2r) rows, about 600 KB at r = 20
// A buffer row is one cache line longer than its 2 KB: rows a power of two apart fall in the same few L1 sets, and the
// 2r + 1 rows the vertical pass reads at once would evict each other from its eight ways.
constexpr std::uint32_t pitch = block_w * 4 + 16;

struct Scratch {
    std::vector<float> line; // one input row of the block, with r pixels clamped each side
    std::vector<float> rows; // the horizontal pass of the block's rows and r more each side
    std::vector<const float *> taps;
};

inline float round16(float v) { return float(std::int32_t(std::min(v, 65535.f) + 0.5f)); }

// Sums of `taps` weighted inputs, U vectors at a time: U independent accumulators keep both FMA pipes busy past
// the FMA's latency (8 on x86-64-v3: two pipes, four cycles), which the order of the sums otherwise forbids.
template <int U, class Src, class Put>
inline void accumulate(std::uint32_t j, const float *w, std::uint32_t taps, Src src, Put put) {
    f32x8 a[U];
    for (int u = 0; u < U; ++u) a[u] = splat(0.f);
    for (std::uint32_t k = 0; k < taps; ++k) {
        const f32x8 wk = splat(w[k]);
        const float *p = src(k) + j;
        for (int u = 0; u < U; ++u) a[u] += wk * load<f32x8>(p + u * lanes);
    }
    for (int u = 0; u < U; ++u) put(j + u * lanes, to_i32(min(a[u], splat(65535.f)) + 0.5f));
}

// The same over n floats: eight vectors at a time, then one, then one float.
template <class Src, class Put, class PutOne>
void convolve(std::uint32_t n, const float *w, std::uint32_t taps, Src src, Put put, PutOne put_one) {
    std::uint32_t j = 0;
    for (; j + 8 * lanes <= n; j += 8 * lanes) accumulate<8>(j, w, taps, src, put);
    for (; j + lanes <= n; j += lanes) accumulate<1>(j, w, taps, src, put);
    for (; j < n; ++j) {
        float a = 0;
        for (std::uint32_t k = 0; k < taps; ++k) a += w[k] * src(k)[j];
        put_one(j, round16(a));
    }
}

// The horizontal pass of one row: out[j] = sum over k of w[k] * line[j + 4k], rounded to 16 bits.
void horizontal(const float *line, float *out, std::uint32_t n, const float *w, std::uint32_t taps) {
    convolve(
        n, w, taps, [line](std::uint32_t k) { return line + 4 * k; },
        [out](std::uint32_t at, i32x8 v) { store(out + at, to_f32(v)); },
        [out](std::uint32_t at, float v) { out[at] = v; });
}

// The vertical pass of a block, a strip of 64 floats at a time down all its rows, so that the 2r + 1 rows a strip
// reads stay in L1: out row y, float j = sum over k of w[k] * rows[y + k][j], rounded to 16 bits.
void vertical(const float *const *rows, std::uint32_t height, std::uint16_t *out, std::size_t stride, std::uint32_t n,
              const float *w, std::uint32_t taps) {
    std::uint32_t j = 0;
    auto strip = [&]<int U>(std::uint32_t j) {
        for (std::uint32_t y = 0; y < height; ++y) {
            std::uint16_t *o = out + y * stride;
            accumulate<U>(
                j, w, taps, [rows, y](std::uint32_t k) { return rows[y + k]; },
                [o](std::uint32_t at, i32x8 v) { store(o + at, to_u16(v)); });
        }
    };
    for (; j + 8 * lanes <= n; j += 8 * lanes) strip.template operator()<8>(j);
    for (; j + lanes <= n; j += lanes) strip.template operator()<1>(j);
    for (; j < n; ++j)
        for (std::uint32_t y = 0; y < height; ++y) {
            float a = 0;
            for (std::uint32_t k = 0; k < taps; ++k) a += w[k] * rows[y + k][j];
            out[y * stride + j] = std::uint16_t(round16(a));
        }
}

} // namespace

void blur(Pool &pool, std::uint32_t width, std::uint32_t height, const std::uint16_t *in, std::uint16_t *out,
          std::span<const float> weights) {
    if (weights.size() % 2 == 0) throw std::invalid_argument("a blur takes an odd number of weights");
    const std::uint32_t taps = std::uint32_t(weights.size()), r = taps / 2;
    const float *w = weights.data();
    const std::uint32_t cols = (width + block_w - 1) / block_w, bands = (height + block_h - 1) / block_h;

    std::vector<Scratch> scratch(pool.threads());
    for (Scratch &s : scratch) {
        s.line.resize(std::size_t(block_w + 2 * r) * 4);
        s.rows.resize(std::size_t(block_h + 2 * r) * pitch);
        s.taps.resize(block_h + 2 * r);
    }

    pool.for_each(std::size_t(cols) * bands, [&](std::size_t item, unsigned worker) {
        Scratch &s = scratch[worker];
        const std::uint32_t x0 = std::uint32_t(item % cols) * block_w, y0 = std::uint32_t(item / cols) * block_h;
        const std::uint32_t bw = std::min(block_w, width - x0), y1 = std::min(y0 + block_h, height);
        const std::uint32_t n = bw * 4; // floats in a block row
        // Rows the vertical pass reaches, clamped to the image.
        const std::uint32_t ya = y0 >= r ? y0 - r : 0, yb = std::min(y1 + r, height);

        for (std::uint32_t y = ya; y < yb; ++y) {
            const std::uint16_t *src = in + std::size_t(y) * width * 4;
            float *line = s.line.data();
            // line[i] is pixel x0 + i - r: clamped below lo and from hi on, a straight conversion between.
            const std::uint32_t lo = x0 >= r ? 0 : r - x0, hi = std::min(bw + 2 * r, width - x0 + r);
            for (std::uint32_t i = 0; i < lo; ++i)
                for (int c = 0; c < 4; ++c) line[4 * i + c] = src[c];
            const std::uint16_t *from = src + std::size_t(x0 + lo - r) * 4;
            for (std::uint32_t j = 0; j < 4 * (hi - lo); ++j) line[4 * lo + j] = from[j];
            for (std::uint32_t i = hi; i < bw + 2 * r; ++i)
                for (int c = 0; c < 4; ++c) line[4 * i + c] = src[std::size_t(width - 1) * 4 + c];
            horizontal(line, s.rows.data() + std::size_t(y - ya) * pitch, n, w, taps);
        }
        // The rows the vertical pass reads for output rows y0..y1, edges clamped: y0 + i - r for i in [0, h + 2r).
        for (std::uint32_t i = 0; i < y1 - y0 + 2 * r; ++i) {
            const std::int64_t yy = std::clamp<std::int64_t>(std::int64_t(y0) + i - r, 0, height - 1);
            s.taps[i] = s.rows.data() + std::size_t(yy - ya) * pitch;
        }
        vertical(s.taps.data(), y1 - y0, out + (std::size_t(y0) * width + x0) * 4, std::size_t(width) * 4, n, w, taps);
    });
}

} // namespace rf
