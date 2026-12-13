#pragma once

#include "pool.hpp"

#include <cstdint>
#include <span>

namespace rf {

// `weights` holds 2r + 1 taps; the radius r is read from its size.
void blur(Pool &pool, std::uint32_t width, std::uint32_t height, const std::uint16_t *in, std::uint16_t *out,
          std::span<const float> weights);

} // namespace rf
