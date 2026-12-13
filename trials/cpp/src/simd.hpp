// Eight-lane vectors on the compiler's vector extensions (GCC and Clang alike).
//
// One source for every target: on x86-64-v3 a vector is one AVX2 register, on wasm32 with simd128 Clang splits it
// into two v128 values, and on anything else it is lowered to scalar code. Arithmetic, comparisons (lane masks of
// 0 / -1) and `mask ? a : b` are the language's own; the helpers here are only what the extensions leave out.
#pragma once

#include <cstdint>
#include <cstring>

#if defined(__AVX2__)
#include <immintrin.h>
#endif

namespace rf::simd {

inline constexpr int lanes = 8;

using f32x8 = float __attribute__((vector_size(32)));
using i32x8 = std::int32_t __attribute__((vector_size(32)));
using u32x8 = std::uint32_t __attribute__((vector_size(32)));
using u16x8 = std::uint16_t __attribute__((vector_size(16)));

template <class V> inline V load(const void *p) {
    V v;
    std::memcpy(&v, p, sizeof v);
    return v;
}
template <class V> inline void store(void *p, V v) { std::memcpy(p, &v, sizeof v); }

inline f32x8 splat(float x) { return f32x8{} + x; }
inline f32x8 min(f32x8 a, f32x8 b) { return a < b ? a : b; }
inline f32x8 max(f32x8 a, f32x8 b) { return a > b ? a : b; }
inline i32x8 min(i32x8 a, i32x8 b) { return a < b ? a : b; }
inline f32x8 clamp01(f32x8 v) { return min(max(v, splat(0.f)), splat(1.f)); }

inline f32x8 to_f32(i32x8 v) { return __builtin_convertvector(v, f32x8); }
inline f32x8 to_f32(u16x8 v) { return __builtin_convertvector(__builtin_convertvector(v, i32x8), f32x8); }
// Truncates towards zero, which is floor for the non-negative values it is given.
inline i32x8 to_i32(f32x8 v) { return __builtin_convertvector(v, i32x8); }
inline u16x8 to_u16(i32x8 v) { return __builtin_convertvector(v, u16x8); }

// Eight RGBA16 pixels (64 bytes, interleaved) as four channel vectors, and back.
struct Rgba {
    f32x8 r, g, b, a;
};

inline Rgba load_rgba16(const std::uint16_t *p) {
    u32x8 lo = load<u32x8>(p), hi = load<u32x8>(p + 16);
    u32x8 rg = __builtin_shufflevector(lo, hi, 0, 2, 4, 6, 8, 10, 12, 14);
    u32x8 ba = __builtin_shufflevector(lo, hi, 1, 3, 5, 7, 9, 11, 13, 15);
    auto low = [](u32x8 v) { return to_f32(i32x8(v & 0xFFFFu)); };
    auto high = [](u32x8 v) { return to_f32(i32x8(v >> 16)); };
    return {low(rg), high(rg), low(ba), high(ba)};
}

// The same as integers, for indexing tables.
struct Rgba32 {
    i32x8 r, g, b, a;
};

inline Rgba32 load_rgba16_i32(const std::uint16_t *p) {
    u32x8 lo = load<u32x8>(p), hi = load<u32x8>(p + 16);
    u32x8 rg = __builtin_shufflevector(lo, hi, 0, 2, 4, 6, 8, 10, 12, 14);
    u32x8 ba = __builtin_shufflevector(lo, hi, 1, 3, 5, 7, 9, 11, 13, 15);
    return {i32x8(rg & 0xFFFFu), i32x8(rg >> 16), i32x8(ba & 0xFFFFu), i32x8(ba >> 16)};
}

// table[i] for each lane: one instruction where the target has a gather (AVX2), lane by lane where it has none
// (wasm simd128).
inline f32x8 gather(const float *table, i32x8 i) {
#if defined(__AVX2__)
    return f32x8(_mm256_i32gather_ps(table, __m256i(i), 4));
#else
    return f32x8{table[i[0]], table[i[1]], table[i[2]], table[i[3]], table[i[4]], table[i[5]], table[i[6]], table[i[7]]};
#endif
}

// Stores four channel vectors already rounded to integers in [0, 65535].
inline void store_rgba16(std::uint16_t *p, i32x8 r, i32x8 g, i32x8 b, i32x8 a) {
    u32x8 rg = u32x8(r) | (u32x8(g) << 16), ba = u32x8(b) | (u32x8(a) << 16);
    store(p, __builtin_shufflevector(rg, ba, 0, 8, 1, 9, 2, 10, 3, 11));
    store(p + 16, __builtin_shufflevector(rg, ba, 4, 12, 5, 13, 6, 14, 7, 15));
}

// floor(clamp(v, 0, 1) * 65535 + 0.5)
inline i32x8 round16(f32x8 v) { return to_i32(clamp01(v) * 65535.f + 0.5f); }

} // namespace rf::simd
