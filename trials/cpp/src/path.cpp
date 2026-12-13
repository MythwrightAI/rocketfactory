// Kernel 4: anti-aliased path fill, by exact area.
//
// Paths are binned to the 256 x 256 tiles their bounds touch, in order; tiles run in parallel, each keeping its
// canvas in f32 (planar, so the blend is eight pixels a vector) and rounding once at the end. A path's coverage
// in a tile is found by signed-area accumulation, as font rasterisers do: each edge deposits, row by row, the area
// it leaves to its right in the cells it crosses, and a running sum along a row gives each pixel's covered area.
//
// An edge is cut to the tile: parts above or below it deposit nothing in its rows, parts to its right touch no
// pixel of it, and parts to its left are moved onto its left side (x = 0), where they deposit their whole area in
// the first column, as they would have by the time the running sum reached it. So the coverage is exact in every
// tile, whatever crosses it.
#include "path.hpp"

#include "simd.hpp"

#include <algorithm>
#include <cmath>
#include <stdexcept>
#include <vector>

namespace rf {
namespace {

using namespace simd;
constexpr int T = RF_TILE;

struct Scratch {
    std::vector<float> canvas; // 4 planes of T * T
    std::vector<float> acc;    // T rows of T + 2 cells, kept zero between paths
    std::vector<float> cov;    // one row's coverage
};

// What one path's edges touched in a tile's accumulation buffer.
struct Touched {
    int y0 = T, y1 = 0, x0 = T;
};

// The reference's draw_line, in f32, into a buffer `w` + 2 cells wide; x is held to [0, w].
void draw_line(float *acc, int w, int h, float x0p, float y0p, float x1p, float y1p, Touched &t) {
    if (y0p == y1p) return;
    float dir = 1, px0 = x0p, py0 = y0p, px1 = x1p, py1 = y1p;
    if (py0 > py1) {
        dir = -1;
        px0 = x1p, py0 = y1p, px1 = x0p, py1 = y0p;
    }
    const float dxdy = (px1 - px0) / (py1 - py0), fw = float(w);
    // x where the edge meets each row's boundary, from its start each time: stepping x row by row in f32 drifts by
    // an ulp a row, which over a long steep edge reaches a visible part of a pixel.
    auto x_at = [&](float y) { return y >= py1 ? px1 : px0 + dxdy * (y - py0); };
    const int ystart = std::max(int(std::floor(py0)), 0);
    const int yend = std::min(int(std::ceil(py1)), h);
    if (ystart >= yend) return;
    t.y0 = std::min(t.y0, ystart);
    t.y1 = std::max(t.y1, yend);
    for (int y = ystart; y < yend; ++y) {
        float *row = acc + std::size_t(y) * (w + 2);
        const float top = std::max(float(y), py0), bottom = std::min(float(y + 1), py1);
        const float dy = bottom - top, d = dy * dir;
        const float x = x_at(top), xnext = x_at(bottom);
        const float xc = std::clamp(x, 0.f, fw), xn = std::clamp(xnext, 0.f, fw);
        const float xa = std::min(xc, xn), xb = std::max(xc, xn);
        const float xaf = std::floor(xa), xbc = std::ceil(xb);
        const int xai = int(xaf), xbi = int(xbc);
        t.x0 = std::min(t.x0, xai);
        if (xbi <= xai + 1) {
            const float xmf = 0.5f * (xc + xn) - xaf;
            row[xai] += d - d * xmf;
            row[xai + 1] += d * xmf;
        } else {
            const float s = 1.f / (xb - xa), xa_f = xa - xaf;
            const float a0 = 0.5f * s * (1 - xa_f) * (1 - xa_f);
            const float xb_f = xb - xbc + 1.f, am = 0.5f * s * xb_f * xb_f;
            row[xai] += d * a0;
            if (xbi == xai + 2) {
                row[xai + 1] += d * (1 - a0 - am);
            } else {
                const float a1 = s * (1.5f - xa_f);
                row[xai + 1] += d * (a1 - a0);
                for (int xi = xai + 2; xi < xbi - 1; ++xi) row[xi] += d * s;
                const float a2 = a1 + float(xbi - xai - 3) * s;
                row[xbi - 1] += d * (1 - a2 - am);
            }
            row[xbi] += d * am;
        }
    }
}

// One edge in tile coordinates, cut where it crosses x = 0 and x = w, the parts left of the tile moved onto x = 0
// and the parts right of it dropped.
void draw_edge(float *acc, int w, int h, float x0, float y0, float x1, float y1, Touched &t) {
    if ((y0 <= 0 && y1 <= 0) || (y0 >= float(h) && y1 >= float(h))) return;
    const float fw = float(w);
    if (x0 >= fw && x1 >= fw) return;
    if (x0 >= 0 && x1 >= 0 && x0 <= fw && x1 <= fw) {
        draw_line(acc, w, h, x0, y0, x1, y1, t);
        return;
    }
    float cuts[4] = {0, 0, 0, 1};
    int n = 1;
    for (float edge : {0.f, fw}) {
        if ((x0 < edge) != (x1 < edge)) {
            const float u = (edge - x0) / (x1 - x0);
            if (u > 0 && u < 1) cuts[n++] = u;
        }
    }
    if (n == 3 && cuts[1] > cuts[2]) std::swap(cuts[1], cuts[2]);
    cuts[n] = 1;
    for (int i = 0; i < n; ++i) {
        const float ua = cuts[i], ub = cuts[i + 1];
        const float xa = x0 + (x1 - x0) * ua, ya = y0 + (y1 - y0) * ua;
        const float xb = i + 1 == n ? x1 : x0 + (x1 - x0) * ub, yb = i + 1 == n ? y1 : y0 + (y1 - y0) * ub;
        if (0.5f * (xa + xb) >= fw) continue;
        draw_line(acc, w, h, std::clamp(xa, 0.f, fw), ya, std::clamp(xb, 0.f, fw), yb, t);
    }
}

} // namespace

void fill_paths(Pool &pool, std::uint32_t width, std::uint32_t height, std::span<const rf_path> paths,
                const std::uint16_t background[4], std::uint16_t *out) {
    const std::uint32_t gw = (width + T - 1) / T, gh = (height + T - 1) / T;

    // Bin each path, in order, to the tiles its bounds touch.
    std::vector<std::vector<std::uint32_t>> bins(std::size_t(gw) * gh);
    for (std::size_t j = 0; j < paths.size(); ++j) {
        const rf_path &p = paths[j];
        if (p.count < 2 || !p.points) continue;
        float minx = p.points[0], maxx = minx, miny = p.points[1], maxy = miny;
        for (std::uint32_t k = 1; k < p.count; ++k) {
            minx = std::min(minx, p.points[2 * k]), maxx = std::max(maxx, p.points[2 * k]);
            miny = std::min(miny, p.points[2 * k + 1]), maxy = std::max(maxy, p.points[2 * k + 1]);
        }
        if (!(maxx >= 0 && maxy >= 0 && minx < float(width) && miny < float(height))) continue; // also NaN
        const auto tile = [](float v, std::uint32_t g) {
            return std::uint32_t(std::clamp(std::floor(v / T), 0.f, float(g - 1)));
        };
        for (std::uint32_t ty = tile(miny, gh); ty <= tile(maxy, gh); ++ty)
            for (std::uint32_t tx = tile(minx, gw); tx <= tile(maxx, gw); ++tx)
                bins[std::size_t(ty) * gw + tx].push_back(std::uint32_t(j));
    }

    std::vector<Scratch> scratch(pool.threads());
    for (Scratch &s : scratch) {
        s.canvas.resize(std::size_t(4) * T * T);
        s.acc.assign(std::size_t(T + 2) * T, 0.f);
        s.cov.resize(T);
    }
    float bg[4];
    for (int c = 0; c < 4; ++c) bg[c] = float(background[c]) / 65535.f;

    pool.for_each(bins.size(), [&](std::size_t item, unsigned worker) {
        Scratch &s = scratch[worker];
        const std::uint32_t ox = std::uint32_t(item % gw) * T, oy = std::uint32_t(item / gw) * T;
        const int w = int(std::min<std::uint32_t>(T, width - ox)), h = int(std::min<std::uint32_t>(T, height - oy));
        float *plane[4];
        for (int c = 0; c < 4; ++c) {
            plane[c] = s.canvas.data() + std::size_t(c) * T * T;
            std::fill_n(plane[c], std::size_t(T) * T, bg[c]);
        }
        float *acc = s.acc.data(), *cov = s.cov.data();

        for (std::uint32_t j : bins[item]) {
            const rf_path &p = paths[j];
            Touched t;
            for (std::uint32_t k = 0; k < p.count; ++k) {
                const std::uint32_t k1 = k + 1 == p.count ? 0 : k + 1;
                draw_edge(acc, w, h, p.points[2 * k] - float(ox), p.points[2 * k + 1] - float(oy),
                          p.points[2 * k1] - float(ox), p.points[2 * k1 + 1] - float(oy), t);
            }
            if (t.y0 >= t.y1) continue;
            float src[4];
            for (int c = 0; c < 4; ++c) src[c] = float(p.colour[c]) / 65535.f;
            const int x0 = std::min(t.x0, w) & ~(lanes - 1); // the blend starts on a vector boundary
            for (int y = t.y0; y < t.y1; ++y) {
                float *row = acc + std::size_t(y) * (w + 2);
                float sum = 0;
                for (int x = x0; x < w; ++x) {
                    sum += row[x];
                    row[x] = 0;
                    cov[x] = std::min(std::fabs(sum), 1.f);
                }
                row[w] = row[w + 1] = 0;
                const std::size_t at = std::size_t(y) * T;
                int x = x0;
                for (; x + lanes <= w; x += lanes) {
                    const f32x8 cv = load<f32x8>(cov + x), keep = 1.f - src[3] * cv;
                    for (int c = 0; c < 4; ++c) store(plane[c] + at + x, src[c] * cv + load<f32x8>(plane[c] + at + x) * keep);
                }
                for (; x < w; ++x)
                    for (int c = 0; c < 4; ++c) plane[c][at + x] = src[c] * cov[x] + plane[c][at + x] * (1 - src[3] * cov[x]);
            }
        }

        for (int y = 0; y < h; ++y) {
            const std::size_t at = std::size_t(y) * T;
            std::uint16_t *dst = out + (std::size_t(oy + y) * width + ox) * 4;
            int x = 0;
            for (; x + lanes <= w; x += lanes)
                store_rgba16(dst + 4 * x, round16(load<f32x8>(plane[0] + at + x)), round16(load<f32x8>(plane[1] + at + x)),
                             round16(load<f32x8>(plane[2] + at + x)), round16(load<f32x8>(plane[3] + at + x)));
            for (; x < w; ++x)
                for (int c = 0; c < 4; ++c)
                    dst[4 * x + c] = std::uint16_t(std::clamp(plane[c][at + x], 0.f, 1.f) * 65535.f + 0.5f);
        }
    });
}

} // namespace rf
