// Kernel 1: the tiled composite.
//
// Tiles run in parallel. Inside a tile, each row of 256 pixels is carried through every layer that covers the tile
// in f32 (planar, 4 KB, so it never leaves L1) and rounded once after the last; the layers' rows are read once,
// in order, so the whole composite is one streaming pass over the layers' memory. A layer's blend mode is chosen
// once a tile, as a function made for that mode and for whether it has a mask.
#include "composite.hpp"

#include "simd.hpp"

#include <algorithm>
#include <array>
#include <stdexcept>
#include <vector>

namespace rf {
namespace {

using namespace simd;
constexpr int T = RF_TILE;
constexpr std::size_t tile_pixels = std::size_t(T) * T;

struct Row {
    alignas(32) float r[T], g[T], b[T], a[T];
};

// The separable blend function B(Cb, Cs) of each mode but normal.
template <int Mode> inline f32x8 blend(f32x8 cb, f32x8 cs) {
    if constexpr (Mode == RF_BLEND_MULTIPLY) return cb * cs;
    else if constexpr (Mode == RF_BLEND_SCREEN) return cb + cs - cb * cs;
    else if constexpr (Mode == RF_BLEND_OVERLAY)
        return cb <= 0.5f ? 2.f * cb * cs : 1.f - 2.f * (1.f - cb) * (1.f - cs);
    else if constexpr (Mode == RF_BLEND_DARKEN) return min(cb, cs);
    else if constexpr (Mode == RF_BLEND_LIGHTEN) return max(cb, cs);
    else if constexpr (Mode == RF_BLEND_DIFFERENCE) return max(cb - cs, cs - cb);
    else return min(cb + cs, splat(1.f));
}

// Blends one row of a layer's tile onto the row's backdrop. `scale` is opacity / 65535, and with a mask also
// divided by 65535 again, so that k * P / 65535 is one multiply.
template <int Mode, bool Masked>
void blend_row(Row &row, const std::uint16_t *px, const std::uint16_t *mask, float scale) {
    const f32x8 one = splat(1.f), zero = splat(0.f);
    for (int x = 0; x < T; x += lanes, px += 4 * lanes) {
        Rgba p = load_rgba16(px);
        f32x8 s = splat(scale);
        if constexpr (Masked) s *= to_f32(load<u16x8>(mask + x));
        f32x8 as = p.a * s;
        f32x8 cb_r = load<f32x8>(row.r + x), cb_g = load<f32x8>(row.g + x), cb_b = load<f32x8>(row.b + x);
        f32x8 ab = load<f32x8>(row.a + x);
        f32x8 keep = one - as;
        if constexpr (Mode == RF_BLEND_NORMAL) {
            cb_r = p.r * s + cb_r * keep;
            cb_g = p.g * s + cb_g * keep;
            cb_b = p.b * s + cb_b * keep;
        } else {
            f32x8 cs_r = p.r * s, cs_g = p.g * s, cs_b = p.b * s;
            f32x8 inv_as = as > zero ? one / as : zero;
            f32x8 inv_ab = ab > zero ? one / ab : zero;
            f32x8 under = one - ab, both = as * ab;
            auto channel = [&](f32x8 cs, f32x8 cb) {
                f32x8 Cs = min(cs * inv_as, one), Cb = min(cb * inv_ab, one);
                return cs * under + cb * keep + both * blend<Mode>(Cb, Cs);
            };
            cb_r = channel(cs_r, cb_r);
            cb_g = channel(cs_g, cb_g);
            cb_b = channel(cs_b, cb_b);
        }
        store(row.r + x, cb_r);
        store(row.g + x, cb_g);
        store(row.b + x, cb_b);
        store(row.a + x, as + ab * keep);
    }
}

using BlendRow = void (*)(Row &, const std::uint16_t *, const std::uint16_t *, float);

template <int Mode> constexpr std::array<BlendRow, 2> both_masks = {blend_row<Mode, false>, blend_row<Mode, true>};
constexpr std::array<std::array<BlendRow, 2>, 8> blend_rows = {
    both_masks<0>, both_masks<1>, both_masks<2>, both_masks<3>,
    both_masks<4>, both_masks<5>, both_masks<6>, both_masks<7>};

// One layer as it covers one tile.
struct Cover {
    BlendRow fn;
    const std::uint16_t *px, *mask;
    float scale;
};

void write_row(const Row &row, std::uint16_t *out) {
    for (int x = 0; x < T; x += lanes)
        store_rgba16(out + 4 * x, round16(load<f32x8>(row.r + x)), round16(load<f32x8>(row.g + x)),
                     round16(load<f32x8>(row.b + x)), round16(load<f32x8>(row.a + x)));
}

} // namespace

void composite(Pool &pool, std::uint32_t tiles_w, std::uint32_t tiles_h, std::span<const rf_layer> layers,
               std::uint16_t *out) {
    for (const rf_layer &l : layers) {
        if (unsigned(l.mode) > RF_BLEND_ADD || !l.pixels || l.tiles_w == 0 || l.tiles_h == 0 ||
            l.tile_x + std::uint64_t(l.tiles_w) > tiles_w || l.tile_y + std::uint64_t(l.tiles_h) > tiles_h)
            throw std::invalid_argument("a layer's rectangle or mode is outside the document");
    }
    pool.for_each(std::size_t(tiles_w) * tiles_h, [&](std::size_t t, unsigned) {
        const std::uint32_t tx = std::uint32_t(t % tiles_w), ty = std::uint32_t(t / tiles_w);
        std::vector<Cover> covers;
        covers.reserve(layers.size());
        for (const rf_layer &l : layers) {
            if (tx < l.tile_x || tx >= l.tile_x + l.tiles_w || ty < l.tile_y || ty >= l.tile_y + l.tiles_h) continue;
            const std::size_t i = std::size_t(ty - l.tile_y) * l.tiles_w + (tx - l.tile_x);
            const bool masked = l.mask != nullptr;
            const float scale = masked ? l.opacity / (65535.f * 65535.f) : l.opacity / 65535.f;
            covers.push_back({blend_rows[l.mode][masked], l.pixels + i * tile_pixels * 4, masked ? l.mask + i * tile_pixels : nullptr,
                              scale});
        }
        std::uint16_t *dst = out + t * tile_pixels * 4;
        Row row;
        for (int y = 0; y < T; ++y) {
            std::fill(std::begin(row.r), std::end(row.r), 0.f);
            std::fill(std::begin(row.g), std::end(row.g), 0.f);
            std::fill(std::begin(row.b), std::end(row.b), 0.f);
            std::fill(std::begin(row.a), std::end(row.a), 0.f);
            for (const Cover &c : covers)
                c.fn(row, c.px + std::size_t(y) * T * 4, c.mask ? c.mask + std::size_t(y) * T : nullptr, c.scale);
            write_row(row, dst + std::size_t(y) * T * 4);
        }
    });
}

} // namespace rf
