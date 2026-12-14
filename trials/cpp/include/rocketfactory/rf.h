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

/* ---- kernel 3: colour ---- */

typedef struct rf_colour rf_colour;

/* A transform from sRGB-encoded RGB to sRGB-encoded RGB through `matrix` (3 x 3, row-major) between the linear
 * values: its curves made into tables once, here (65,536 entries in, 4,096 steps out, linearly interpolated). */
RF_API rf_colour *rf_colour_create(const double matrix[9]);
RF_API void rf_colour_destroy(rf_colour *colour);

/* Transforms a row-major RGBA16 image's RGB; alpha passes through. */
RF_API rf_status rf_colour_apply(rf_pool *pool, const rf_colour *colour, uint32_t width, uint32_t height,
                                 const uint16_t *in, uint16_t *out);

/* Maps a row-major RGBA16 image's RGB through a 3D LUT of n x n x n RGB f32 entries, entry (r, g, b) at
 * ((r * n + g) * n + b) * 3, by tetrahedral interpolation; alpha passes through. */
RF_API rf_status rf_lut3d_apply(rf_pool *pool, const float *lut, uint32_t n, uint32_t width, uint32_t height,
                                const uint16_t *in, uint16_t *out);

/* ---- kernel 4: anti-aliased path fill ---- */

/* A closed polygon (the last point joins the first) of `count` points, x then y in pixels, and its premultiplied
 * RGBA16 colour. */
typedef struct rf_path {
    uint16_t colour[4];
    uint32_t count;
    const float *points;
} rf_path;

/* Fills `count` paths in order onto a canvas of `background` (premultiplied RGBA16), each src-over with the exact
 * area of each pixel it covers, into a row-major RGBA16 image. Works in 256 x 256 tiles kept in f32. */
RF_API rf_status rf_fill_paths(rf_pool *pool, uint32_t width, uint32_t height, const rf_path *paths, size_t count,
                               const uint16_t background[4], uint16_t *out);

/* ---- the re-run's twins of rocketfactory-colour (card rocketfactory-2) ---- */

/* Each channel of a row-major S x S RGBA16 image read as a PQ signal, decoded, 1,000 cd/m2 scaled to 1.0, HLG
 * encoded; alpha passes through. */
RF_API rf_status rf_twin_hdr(rf_pool *pool, uint32_t size, const uint16_t *in, uint16_t *out);

/* CIEDE2000 of each pixel's hashed pair of Lab colours, as grey RGBA16 of dE / 10. */
RF_API rf_status rf_twin_delta_e(rf_pool *pool, uint32_t size, uint16_t *out);

#ifdef __cplusplus
}
#endif

#endif
