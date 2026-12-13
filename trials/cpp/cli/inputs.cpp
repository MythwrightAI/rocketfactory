#include "inputs.hpp"

#include "pool.hpp"

#include <algorithm>

namespace trial {

Buffer make_test_image(std::uint32_t S, unsigned threads) {
    auto img = std::make_unique_for_overwrite<std::uint16_t[]>(std::size_t(S) * S * 4);
    rf::Pool(threads).for_each(S, [&](std::size_t yi, unsigned) {
        const std::uint32_t y = std::uint32_t(yi);
        std::uint16_t *o = img.get() + yi * S * 4;
        for (std::uint32_t x = 0; x < S; ++x, o += 4) {
            o[0] = std::uint16_t(std::uint64_t(x) * 65535 / (S - 1));
            o[1] = std::uint16_t(std::uint64_t(y) * 65535 / (S - 1));
            o[2] = std::uint16_t(hash32(y * S + x) & 0xFFFF);
            o[3] = (x / 64 + y / 64) % 2 == 0 ? 65535 : 32768;
        }
    });
    return img;
}

Document make_document(std::uint32_t S, unsigned threads) {
    constexpr std::uint32_t layers = 20, T = RF_TILE;
    const std::uint32_t G = S / T;
    Document doc;
    rf::Pool pool(threads);
    for (std::uint32_t i = 0; i < layers; ++i) {
        rf_layer l{};
        std::uint32_t a = 65535;
        if (i == 0) {
            l.tiles_w = l.tiles_h = G;
            l.mode = RF_BLEND_NORMAL;
            l.opacity = 1.f;
        } else {
            l.tiles_w = std::max(1u, G * (8 + H(i, 2) % 17) / 32);
            l.tiles_h = std::max(1u, G * (8 + H(i, 3) % 17) / 32);
            l.tile_x = H(i, 0) % (G - l.tiles_w + 1);
            l.tile_y = H(i, 1) % (G - l.tiles_h + 1);
            l.mode = rf_blend_mode(i % 8);
            l.opacity = float((32768 + H(i, 8) % 32768) / 65535.0);
            a = 16384 + H(i, 7) % 49152;
        }
        std::uint32_t base[3];
        for (std::uint32_t c = 0; c < 3; ++c) base[c] = H(i, 4 + c) & 0xFFFF;

        const std::size_t tiles = std::size_t(l.tiles_w) * l.tiles_h;
        auto px = std::make_unique_for_overwrite<std::uint16_t[]>(tiles * T * T * 4);
        Buffer mask = i == 0 ? nullptr : std::make_unique_for_overwrite<std::uint16_t[]>(tiles * T * T);
        const std::uint32_t x0 = l.tile_x * T, y0 = l.tile_y * T, w = l.tiles_w * T, h = l.tiles_h * T;
        pool.for_each(tiles * T, [&](std::size_t r, unsigned) { // one row of one tile
            const std::size_t t = r / T;
            const std::uint32_t ty = std::uint32_t(t / l.tiles_w), tx = std::uint32_t(t % l.tiles_w);
            const std::uint32_t y = y0 + ty * T + std::uint32_t(r % T);
            std::uint16_t *o = px.get() + r * T * 4;
            std::uint16_t *m = mask ? mask.get() + r * T : nullptr;
            for (std::uint32_t xi = 0; xi < T; ++xi) {
                const std::uint32_t x = x0 + tx * T + xi;
                const std::uint32_t p = hash32((x >> 3) + (y >> 3) * 1024u + i * 1048576u);
                const std::uint32_t apx = i == 0 ? 65535 : a * (128 + ((p >> 24) & 127)) / 255;
                for (std::uint32_t c = 0; c < 3; ++c) {
                    const std::uint32_t u = (base[c] + ((p >> (8 * c)) & 0xFF) * 97) & 0xFFFF;
                    o[4 * xi + c] = std::uint16_t((std::uint64_t(u) * apx + 32767) / 65535);
                }
                o[4 * xi + 3] = std::uint16_t(apx);
                if (m)
                    m[xi] = std::uint16_t(i % 2 == 1 ? std::uint64_t(x - x0) * 65535 / (w - 1)
                                                     : std::uint64_t(y - y0) * 65535 / (h - 1));
            }
        });
        l.pixels = px.get();
        l.mask = mask.get();
        doc.pixels.push_back(std::move(px));
        doc.masks.push_back(std::move(mask));
        doc.layers.push_back(l);
    }
    return doc;
}

} // namespace trial
