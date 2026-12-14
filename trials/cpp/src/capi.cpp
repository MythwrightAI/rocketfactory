// The C surface: argument checks, and every C++ exception made a status at the border.
#include "blur.hpp"
#include "colour.hpp"
#include "path.hpp"
#include "composite.hpp"
#include "pool.hpp"
#include "twins.hpp"
#include "rocketfactory/rf.h"

#include <cmath>
#include <new>
#include <stdexcept>

struct rf_colour {
    rf::Colour colour;
    explicit rf_colour(const double matrix[9]) : colour(matrix) {}
};

struct rf_pool {
    rf::Pool pool;
    explicit rf_pool(unsigned threads) : pool(threads) {}
};

namespace {

template <class Fn> rf_status guarded(Fn &&fn) noexcept {
    try {
        fn();
        return RF_OK;
    } catch (const std::bad_alloc &) {
        return RF_OUT_OF_MEMORY;
    } catch (const std::invalid_argument &) {
        return RF_INVALID_ARGUMENT;
    } catch (...) {
        return RF_FAILED;
    }
}

} // namespace

extern "C" {

const char *rf_status_text(rf_status status) {
    switch (status) {
    case RF_OK: return "done";
    case RF_INVALID_ARGUMENT: return "an argument was out of range: check sizes, pointers and modes";
    case RF_OUT_OF_MEMORY: return "there was not enough memory for the kernel's working buffers";
    case RF_FAILED: return "the kernel failed unexpectedly";
    }
    return "unknown status";
}

rf_pool *rf_pool_create(uint32_t threads) {
    try {
        return new rf_pool(threads);
    } catch (...) {
        return nullptr;
    }
}

void rf_pool_destroy(rf_pool *pool) { delete pool; }

uint32_t rf_pool_threads(const rf_pool *pool) { return pool ? pool->pool.threads() : 0; }

rf_status rf_composite(rf_pool *pool, uint32_t tiles_w, uint32_t tiles_h, const rf_layer *layers, size_t count,
                       uint16_t *out) {
    if (!pool || !out || (count && !layers) || tiles_w == 0 || tiles_h == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::composite(pool->pool, tiles_w, tiles_h, {layers, count}, out); });
}

rf_status rf_gaussian_weights(uint32_t radius, double sigma, float *weights) {
    if (!weights || !(sigma > 0)) return RF_INVALID_ARGUMENT;
    const int r = int(radius);
    double sum = 0;
    for (int k = -r; k <= r; ++k) sum += std::exp(-double(k * k) / (2 * sigma * sigma));
    for (int k = -r; k <= r; ++k) weights[k + r] = float(std::exp(-double(k * k) / (2 * sigma * sigma)) / sum);
    return RF_OK;
}

rf_status rf_blur(rf_pool *pool, uint32_t width, uint32_t height, const uint16_t *in, uint16_t *out,
                  const float *weights, uint32_t radius) {
    if (!pool || !in || !out || !weights || width == 0 || height == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::blur(pool->pool, width, height, in, out, {weights, 2 * std::size_t(radius) + 1}); });
}

rf_colour *rf_colour_create(const double matrix[9]) {
    if (!matrix) return nullptr;
    try {
        return new rf_colour(matrix);
    } catch (...) {
        return nullptr;
    }
}

void rf_colour_destroy(rf_colour *colour) { delete colour; }

rf_status rf_colour_apply(rf_pool *pool, const rf_colour *colour, uint32_t width, uint32_t height, const uint16_t *in,
                          uint16_t *out) {
    if (!pool || !colour || !in || !out || width == 0 || height == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::colour(pool->pool, colour->colour, width, height, in, out); });
}

rf_status rf_lut3d_apply(rf_pool *pool, const float *lut, uint32_t n, uint32_t width, uint32_t height,
                         const uint16_t *in, uint16_t *out) {
    if (!pool || !lut || n < 2 || n > 256 || !in || !out || width == 0 || height == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::lut3d(pool->pool, lut, n, width, height, in, out); });
}

rf_status rf_fill_paths(rf_pool *pool, uint32_t width, uint32_t height, const rf_path *paths, size_t count,
                        const uint16_t background[4], uint16_t *out) {
    if (!pool || !out || !background || (count && !paths) || width == 0 || height == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::fill_paths(pool->pool, width, height, {paths, count}, background, out); });
}

} // extern "C"

rf_status rf_twin_hdr(rf_pool *pool, uint32_t size, const uint16_t *in, uint16_t *out) {
    if (!pool || !in || !out || size == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::twin_hdr(pool->pool, size, in, out); });
}

rf_status rf_twin_delta_e(rf_pool *pool, uint32_t size, uint16_t *out) {
    if (!pool || !out || size == 0) return RF_INVALID_ARGUMENT;
    return guarded([&] { rf::twin_delta_e(pool->pool, size, out); });
}
