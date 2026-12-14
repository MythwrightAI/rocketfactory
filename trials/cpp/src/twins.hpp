// The re-run's twins of rocketfactory-colour's scalar kernels (card rocketfactory-2): see twins.cpp.
#pragma once

#include "pool.hpp"

#include <cstdint>

namespace rf {

// Each channel of a row-major RGBA16 image read as a PQ signal, decoded, 1,000 cd/m² scaled to 1.0, HLG encoded.
void twin_hdr(Pool &pool, std::uint32_t size, const std::uint16_t *in, std::uint16_t *out);

// ΔE2000 of the hashed Lab pair at each pixel, as grey RGBA16 of ΔE / 10.
void twin_delta_e(Pool &pool, std::uint32_t size, std::uint16_t *out);

} // namespace rf
