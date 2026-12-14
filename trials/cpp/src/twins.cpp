// The re-run's twins (card rocketfactory-2): rocketfactory-colour's PQ and HLG transfer functions and its ΔE2000,
// written out in C++ line for line from crates/colour/src/transfer.rs and lab.rs, the same f64 arithmetic in the
// same order, so their times stand beside the Rust crate's with nothing but the language between them.
#include "twins.hpp"

#include <algorithm>
#include <cmath>
#include <numbers>

namespace rf {
namespace {

constexpr std::uint32_t rows = 16; // a piece of work, as the Rust kernels share theirs

template <class Row> void for_rows(Pool &pool, std::uint32_t size, Row &&row) {
    pool.for_each((size + rows - 1) / rows, [&](std::size_t item, unsigned) {
        const std::uint32_t y0 = std::uint32_t(item) * rows, y1 = std::min(size, y0 + rows);
        for (std::uint32_t y = y0; y < y1; ++y) row(y);
    });
}

std::uint16_t round16(double v) { return std::uint16_t(std::clamp(v, 0.0, 1.0) * 65535.0 + 0.5); }

// SMPTE ST 2084's constants, exact as it states them.
constexpr double pq_m1 = 2610.0 / 16384.0, pq_m2 = 2523.0 / 4096.0 * 128.0, pq_c1 = 3424.0 / 4096.0,
                 pq_c2 = 2413.0 / 4096.0 * 32.0, pq_c3 = 2392.0 / 4096.0 * 32.0;
// ARIB STD-B67's, as BT.2100 states them.
constexpr double hlg_a = 0.17883277, hlg_b = 1.0 - 4.0 * hlg_a, hlg_c = 0.55991073;

double unit(double x) { return x > 0.0 ? std::min(x, 1.0) : 0.0; }
double non_negative(double x) { return x > 0.0 ? x : 0.0; }

double pq_to_linear(double signal) {
    const double p = std::pow(unit(signal), 1.0 / pq_m2);
    return std::pow(std::max(p - pq_c1, 0.0) / (pq_c2 - pq_c3 * p), 1.0 / pq_m1);
}

double linear_to_hlg(double linear) {
    const double e = non_negative(linear);
    return e <= 1.0 / 12.0 ? std::sqrt(3.0 * e) : hlg_a * std::log(12.0 * e - hlg_b) + hlg_c;
}

std::uint32_t hash32(std::uint32_t x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    x ^= x >> 16;
    return x;
}

struct Lab {
    double l, a, b;
};

// Rust's powi with a constant exponent is repeated multiplication; so is this.
double pow7(double x) {
    const double x2 = x * x, x3 = x2 * x;
    return x3 * x3 * x;
}

double delta_e_2000(Lab left, Lab right) {
    constexpr double pow25_7 = 6103515625.0, pi = std::numbers::pi;
    auto degrees = [](double r) { return r * 180.0 / pi; };
    auto radians = [](double d) { return d * pi / 180.0; };
    auto hue = [&](double b, double a) {
        if (a == 0.0 && b == 0.0) return 0.0;
        const double h = degrees(std::atan2(b, a));
        return h < 0.0 ? h + 360.0 : h;
    };

    double c1 = std::hypot(left.a, left.b), c2 = std::hypot(right.a, right.b);
    double c_mean7 = pow7((c1 + c2) / 2.0);
    const double g = 0.5 * (1.0 - std::sqrt(c_mean7 / (c_mean7 + pow25_7)));
    const double a1 = (1.0 + g) * left.a, a2 = (1.0 + g) * right.a;
    c1 = std::hypot(a1, left.b);
    c2 = std::hypot(a2, right.b);
    const double h1 = hue(left.b, a1), h2 = hue(right.b, a2);

    const double delta_l = right.l - left.l, delta_c = c2 - c1, chroma_product = c1 * c2;
    double delta_h = 0.0;
    if (chroma_product != 0.0) {
        const double d = h2 - h1;
        delta_h = d > 180.0 ? d - 360.0 : d < -180.0 ? d + 360.0 : d;
    }
    const double delta_big_h = 2.0 * std::sqrt(chroma_product) * std::sin(radians(delta_h) / 2.0);

    const double l_mean = (left.l + right.l) / 2.0, c_mean = (c1 + c2) / 2.0;
    double h_mean;
    if (chroma_product == 0.0) h_mean = h1 + h2;
    else if (std::abs(h1 - h2) <= 180.0) h_mean = (h1 + h2) / 2.0;
    else if (h1 + h2 < 360.0) h_mean = (h1 + h2 + 360.0) / 2.0;
    else h_mean = (h1 + h2 - 360.0) / 2.0;

    const double t = 1.0 - 0.17 * std::cos(radians(h_mean - 30.0)) + 0.24 * std::cos(radians(2.0 * h_mean)) +
                     0.32 * std::cos(radians(3.0 * h_mean + 6.0)) - 0.20 * std::cos(radians(4.0 * h_mean - 63.0));
    const double q = (h_mean - 275.0) / 25.0;
    const double delta_theta = 30.0 * std::exp(-(q * q));
    c_mean7 = pow7(c_mean);
    const double r_c = 2.0 * std::sqrt(c_mean7 / (c_mean7 + pow25_7));
    const double l50 = (l_mean - 50.0) * (l_mean - 50.0);
    const double s_l = 1.0 + 0.015 * l50 / std::sqrt(20.0 + l50), s_c = 1.0 + 0.045 * c_mean,
                 s_h = 1.0 + 0.015 * c_mean * t;
    const double r_t = -std::sin(radians(2.0 * delta_theta)) * r_c;

    const double l = delta_l / s_l, c = delta_c / s_c, h = delta_big_h / s_h;
    return std::sqrt(std::max(l * l + c * c + h * h + r_t * c * h, 0.0));
}

// The pair at pixel i, as production.rs's lab_pair makes it.
void lab_pair(std::uint32_t i, Lab &left, Lab &right) {
    const std::uint32_t h1 = hash32(i * 2u), h2 = hash32(i * 2u + 1u);
    left.l = double(h1 & 0x3FFu) * 100.0 / 1023.0;
    left.a = double((h1 >> 10) & 0x7FFu) / 8.0 - 128.0;
    left.b = double((h1 >> 21) & 0x7FFu) / 8.0 - 128.0;
    auto step = [h2](unsigned shift) { return (double((h2 >> shift) & 0xFFu) - 128.0) / 32.0; };
    right = {left.l + step(0), left.a + step(8), left.b + step(16)};
}

} // namespace

void twin_hdr(Pool &pool, std::uint32_t size, const std::uint16_t *in, std::uint16_t *out) {
    for_rows(pool, size, [&](std::uint32_t y) {
        const std::uint16_t *src = in + std::size_t(y) * size * 4;
        std::uint16_t *dst = out + std::size_t(y) * size * 4;
        for (std::uint32_t x = 0; x < size; ++x, src += 4, dst += 4) {
            for (int c = 0; c < 3; ++c) dst[c] = round16(linear_to_hlg(pq_to_linear(double(src[c]) / 65535.0) * 10.0));
            dst[3] = src[3];
        }
    });
}

void twin_delta_e(Pool &pool, std::uint32_t size, std::uint16_t *out) {
    for_rows(pool, size, [&](std::uint32_t y) {
        std::uint16_t *dst = out + std::size_t(y) * size * 4;
        for (std::uint32_t x = 0; x < size; ++x, dst += 4) {
            Lab left, right;
            lab_pair(y * size + x, left, right);
            const std::uint16_t v = round16(delta_e_2000(left, right) / 10.0);
            dst[0] = dst[1] = dst[2] = v;
            dst[3] = 65535;
        }
    });
}

} // namespace rf
