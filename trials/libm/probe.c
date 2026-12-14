/* The same loops as libm_probe in trials/rust/wasm/src/lib.rs, through Emscripten's libc (musl's math). */
#include <math.h>
#include <stdint.h>
#include <emscripten/emscripten.h>

static double arg(uint32_t i) { return (double)(i % 1000 + 1) / 1000.0; }

#define PROBE(name, body)                                                                                              \
    EMSCRIPTEN_KEEPALIVE double name(uint32_t n) {                                                                     \
        double sum = 0.0;                                                                                              \
        for (uint32_t i = 0; i < n; ++i) {                                                                             \
            double x = arg(i);                                                                                         \
            sum += (body);                                                                                             \
        }                                                                                                              \
        return sum;                                                                                                    \
    }

PROBE(probe_pow, pow(x, 2.4))
PROBE(probe_powf32, (double)powf((float)x, 1.0f / 2.4f))
PROBE(probe_exp, exp(x * 4.0))
PROBE(probe_ln, log(x))
PROBE(probe_sqrt, sqrt(x))
PROBE(probe_cbrt, cbrt(x))
PROBE(probe_atan2, atan2(x, 1.0 - x))
PROBE(probe_cos, cos(x * 6.0))
PROBE(probe_sin, sin(x * 6.0))
PROBE(probe_hypot, hypot(x, 1.0 - x))
