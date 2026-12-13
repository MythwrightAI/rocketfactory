#pragma once

#include "pool.hpp"
#include "rocketfactory/rf.h"

#include <cstdint>
#include <span>

namespace rf {

// Throws std::invalid_argument for a layer outside the document or of an unknown mode.
void composite(Pool &pool, std::uint32_t tiles_w, std::uint32_t tiles_h, std::span<const rf_layer> layers,
               std::uint16_t *out);

} // namespace rf
