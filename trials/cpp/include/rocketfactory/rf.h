/* rocketfactory's compute kernels: the C surface.
 *
 * Every image is RGBA, 16 bits a channel, interleaved. A tiled image keeps each 256 x 256 tile's pixels contiguous
 * (row-major inside the tile), the tiles themselves in row-major order. Work runs on a pool made once and reused;
 * a pool of one thread runs everything on the caller's thread.
 *
 * Functions return RF_OK or a status; none throws, none keeps a pointer it was given after it returns.
 */
#ifndef ROCKETFACTORY_RF_H
#define ROCKETFACTORY_RF_H

#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32) && defined(RF_SHARED)
#  if defined(RF_BUILDING)
#    define RF_API __declspec(dllexport)
#  else
#    define RF_API __declspec(dllimport)
#  endif
#elif defined(__GNUC__) || defined(__clang__)
#  define RF_API __attribute__((visibility("default")))
#else
#  define RF_API
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define RF_TILE 256

typedef enum rf_status {
    RF_OK = 0,
    RF_INVALID_ARGUMENT = 1,
    RF_OUT_OF_MEMORY = 2,
    RF_FAILED = 3
} rf_status;

/* A sentence for a status, for whoever reads the error. */
RF_API const char *rf_status_text(rf_status status);

/* ---- the pool ---- */

typedef struct rf_pool rf_pool;

/* A pool of `threads` threads, the caller's among them (0: one a processor). NULL when it cannot be made. */
RF_API rf_pool *rf_pool_create(uint32_t threads);
RF_API void rf_pool_destroy(rf_pool *pool);
RF_API uint32_t rf_pool_threads(const rf_pool *pool);

/* ---- kernel 1: tiled composite ---- */

typedef enum rf_blend_mode {
    RF_BLEND_NORMAL = 0,
    RF_BLEND_MULTIPLY = 1,
    RF_BLEND_SCREEN = 2,
    RF_BLEND_OVERLAY = 3,
    RF_BLEND_DARKEN = 4,
    RF_BLEND_LIGHTEN = 5,
    RF_BLEND_DIFFERENCE = 6,
    RF_BLEND_ADD = 7
} rf_blend_mode;

/* A layer holds only the tiles of its rectangle: `pixels` is tiles_w * tiles_h tiles of premultiplied RGBA16 in
 * row-major tile order, `mask` the same tiles of one 16-bit value a pixel, or NULL for a mask of 65535. */
typedef struct rf_layer {
    uint32_t tile_x, tile_y;   /* the rectangle's first tile, in tiles */
    uint32_t tiles_w, tiles_h; /* its size, in tiles */
    rf_blend_mode mode;
    float opacity;             /* 0 to 1 */
    const uint16_t *pixels;
    const uint16_t *mask;
} rf_layer;

/* Composites `count` layers, the first at the bottom, onto transparent, into `out`: a tiled document of
 * tiles_w x tiles_h tiles of premultiplied RGBA16. Each tile is kept in f32 until its last layer, then rounded. */
RF_API rf_status rf_composite(rf_pool *pool, uint32_t tiles_w, uint32_t tiles_h, const rf_layer *layers,
                              size_t count, uint16_t *out);

/* ---- kernel 2: separable Gaussian blur ---- */

/* The 2 * radius + 1 weights of a Gaussian of `sigma`, normalised to sum 1 (computed in double). */
RF_API rf_status rf_gaussian_weights(uint32_t radius, double sigma, float *weights);

/* Blurs a row-major RGBA16 image, each channel on its own, with edges clamped: a horizontal pass rounded to 16 bits,
 * then a vertical pass over it, rounded the same way. `in` and `out` must not overlap. */
RF_API rf_status rf_blur(rf_pool *pool, uint32_t width, uint32_t height, const uint16_t *in, uint16_t *out,
                         const float *weights, uint32_t radius);

#ifdef __cplusplus
}
#endif

#endif
