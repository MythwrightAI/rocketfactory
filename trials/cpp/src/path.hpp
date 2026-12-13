#pragma once

#include "pool.hpp"
#include "rocketfactory/rf.h"

#include <cstdint>
#include <span>

namespace rf {

// Fills each path in order, src-over with its exact-area coverage, onto a canvas of `background`; out is row-major.
void fill_paths(Pool &pool, std::uint32_t width, std::uint32_t height, std::span<const rf_path> paths,
                const std::uint16_t background[4], std::uint16_t *out);

} // namespace rf
