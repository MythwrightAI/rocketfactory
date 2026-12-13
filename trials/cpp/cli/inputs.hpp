// The trial's inputs, exactly as the brief defines them: the test image and the composite's layers.
#pragma once

#include "rocketfactory/rf.h"

#include <cstdint>
#include <memory>
#include <vector>

namespace trial {

constexpr std::uint32_t hash32(std::uint32_t x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    x ^= x >> 16;
    return x;
}
constexpr std::uint32_t H(std::uint32_t a, std::uint32_t b) { return hash32(a * 16u + b); }

using Buffer = std::unique_ptr<std::uint16_t[]>;

// The test image, straight RGBA16, row-major.
Buffer make_test_image(std::uint32_t S, unsigned threads);

struct Document {
    std::vector<Buffer> pixels, masks;
    std::vector<rf_layer> layers;
};

// The composite's twenty layers, each holding only the tiles of its rectangle.
Document make_document(std::uint32_t S, unsigned threads);

// Linear sRGB to linear Display P3, row-major.
extern const double srgb_to_p3[9];

// The colour-lut kernel's 33^3 LUT, built in f64 from the colour transform as the brief says, stored as f32.
std::vector<float> make_lut();

// The path kernel's scene file, as rf_paths over the points it holds.
struct Scene {
    std::uint32_t size = 0;
    std::vector<float> points;
    std::vector<rf_path> paths;
};
Scene read_scene(const char *file); // throws std::runtime_error with a sentence

} // namespace trial
