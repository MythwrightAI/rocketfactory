#pragma once

#include "pool.hpp"

#include <cstdint>
#include <vector>

namespace rf {

// sRGB-encoded RGB to sRGB-encoded RGB through a linear matrix (row-major), with its curves as tables.
struct Colour {
    static constexpr int enc_steps = 4096;
    explicit Colour(const double matrix[9]);
    float encode(float linear) const; // the output curve as the table reads it
    float m[9];
    std::vector<float> lin; // 65,536 entries: every 16-bit value, decoded
    std::vector<float> enc; // enc_steps + 1 entries over [0, 1]
};

void colour(Pool &pool, const Colour &transform, std::uint32_t width, std::uint32_t height, const std::uint16_t *in,
            std::uint16_t *out);

// lut: n x n x n entries of RGB f32, red slowest; tetrahedral interpolation.
void lut3d(Pool &pool, const float *lut, std::uint32_t n, std::uint32_t width, std::uint32_t height,
           const std::uint16_t *in, std::uint16_t *out);

} // namespace rf
