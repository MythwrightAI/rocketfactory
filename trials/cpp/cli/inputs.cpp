#include "inputs.hpp"

#include "pool.hpp"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <memory>
#include <stdexcept>
#include <string>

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

const double srgb_to_p3[9] = {0.8224621, 0.1775380, 0.0000000, 0.0331941, 0.9668058,
                              0.0000000, 0.0170827, 0.0723974, 0.9105199};

std::vector<float> make_lut() {
    constexpr int n = 33;
    auto lin = [](double v) { return v <= 0.04045 ? v / 12.92 : std::pow((v + 0.055) / 1.055, 2.4); };
    auto enc = [](double v) { return v <= 0.0031308 ? 12.92 * v : 1.055 * std::pow(v, 1 / 2.4) - 0.055; };
    auto clamp01 = [](double v) { return std::clamp(v, 0.0, 1.0); };
    std::vector<float> lut(std::size_t(n) * n * n * 3);
    for (int ri = 0; ri < n; ++ri)
        for (int gi = 0; gi < n; ++gi)
            for (int bi = 0; bi < n; ++bi) {
                const double l[3] = {lin(ri / 32.0), lin(gi / 32.0), lin(bi / 32.0)};
                double o[3];
                for (int r = 0; r < 3; ++r)
                    o[r] = enc(clamp01(srgb_to_p3[3 * r] * l[0] + srgb_to_p3[3 * r + 1] * l[1] + srgb_to_p3[3 * r + 2] * l[2]));
                const double y = 0.2126 * o[0] + 0.7152 * o[1] + 0.0722 * o[2];
                float *e = lut.data() + ((std::size_t(ri) * n + gi) * n + bi) * 3;
                for (int c = 0; c < 3; ++c) e[c] = float(clamp01(y + 1.25 * (o[c] - y)));
            }
    return lut;
}

Scene read_scene(const char *file) {
    std::unique_ptr<std::FILE, int (*)(std::FILE *)> f(std::fopen(file, "rb"), std::fclose);
    if (!f) throw std::runtime_error(std::string("could not open the scene ") + file);
    auto read = [&](void *p, std::size_t bytes) {
        if (std::fread(p, 1, bytes, f.get()) != bytes) throw std::runtime_error("the scene file is short");
    };
    std::uint32_t head[3];
    read(head, sizeof head);
    if (head[0] != 0x43534652u) throw std::runtime_error("that is not a scene file");
    Scene s;
    s.size = head[1];
    s.paths.resize(head[2]);
    std::vector<std::size_t> at(head[2]);
    for (std::uint32_t j = 0; j < head[2]; ++j) {
        read(s.paths[j].colour, 8);
        read(&s.paths[j].count, 4);
        at[j] = s.points.size();
        s.points.resize(at[j] + std::size_t(s.paths[j].count) * 2);
        read(s.points.data() + at[j], std::size_t(s.paths[j].count) * 8);
    }
    for (std::uint32_t j = 0; j < head[2]; ++j) s.paths[j].points = s.points.data() + at[j];
    return s;
}

} // namespace trial
