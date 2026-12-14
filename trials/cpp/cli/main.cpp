// The trial's program: makes a kernel's inputs, times the kernel through the C surface, writes its output.
//
//   run <composite|blur|colour|colour-lut|path> --size S --threads N [--reps R] [--out FILE] [--scene FILE]
//
// Standard output holds one JSON line a run and nothing else; errors go to standard error.
#include "inputs.hpp"
#include "pool.hpp"
#include "rocketfactory/rf.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

namespace {

struct Args {
    std::string kernel, out, scene;
    std::uint32_t size = 0, threads = 1, reps = 1;
};

[[noreturn]] void fail(const std::string &message) {
    std::fprintf(stderr, "run: %s\n", message.c_str());
    std::exit(2);
}

std::uint32_t number(const char *flag, const char *text) {
    char *end = nullptr;
    unsigned long v = std::strtoul(text, &end, 10);
    if (!*text || *end || v == 0 || v > 1u << 20) fail(std::string(flag) + " takes a positive whole number");
    return std::uint32_t(v);
}

Args parse(int argc, char **argv) {
    if (argc < 2)
        fail("usage: run <composite|blur|colour|colour-lut|path> --size S --threads N [--reps R] [--out FILE] "
             "[--scene FILE]");
    Args a;
    a.kernel = argv[1];
    for (int i = 2; i < argc; i += 2) {
        std::string_view flag = argv[i];
        if (i + 1 >= argc) fail(std::string(flag) + " needs a value");
        const char *v = argv[i + 1];
        if (flag == "--size") a.size = number("--size", v);
        else if (flag == "--threads") a.threads = number("--threads", v);
        else if (flag == "--reps") a.reps = number("--reps", v);
        else if (flag == "--out") a.out = v;
        else if (flag == "--scene") a.scene = v;
        else fail("unknown option " + std::string(flag));
    }
    if (a.size < 256 || a.size % 256) fail("--size must be a multiple of 256");
    return a;
}

void check(rf_status s) {
    if (s != RF_OK) fail(rf_status_text(s));
}

template <class Kernel> void timed(const Args &a, Kernel &&kernel) {
    for (std::uint32_t rep = 0; rep < a.reps; ++rep) {
        auto t0 = std::chrono::steady_clock::now();
        kernel();
        auto t1 = std::chrono::steady_clock::now();
        double ms = std::chrono::duration<double, std::milli>(t1 - t0).count();
        std::printf("{\"lang\":\"cpp\",\"kernel\":\"%s\",\"size\":%u,\"threads\":%u,\"rep\":%u,\"ms\":%.3f}\n",
                    a.kernel.c_str(), a.size, a.threads, rep, ms);
        std::fflush(stdout);
    }
}

struct File {
    std::FILE *f;
    explicit File(const std::string &path) : f(std::fopen(path.c_str(), "wb")) {
        if (!f) fail("could not open " + path + " to write");
    }
    void write(const void *p, std::size_t bytes) {
        if (std::fwrite(p, 1, bytes, f) != bytes) fail("could not write the output");
    }
    ~File() {
        if (std::fclose(f) != 0) fail("could not finish writing the output");
    }
};

void write_rows(const std::string &path, const std::uint16_t *img, std::uint32_t S) {
    File(path).write(img, std::size_t(S) * S * 8);
}

// The tiled document written as row-major rows, a row of tiles at a time.
void write_tiled(const std::string &path, const std::uint16_t *tiles, std::uint32_t S) {
    const std::uint32_t G = S / RF_TILE;
    std::vector<std::uint16_t> band(std::size_t(S) * RF_TILE * 4);
    File f(path);
    for (std::uint32_t ty = 0; ty < G; ++ty) {
        for (std::uint32_t tx = 0; tx < G; ++tx) {
            const std::uint16_t *t = tiles + (std::size_t(ty) * G + tx) * RF_TILE * RF_TILE * 4;
            for (std::uint32_t y = 0; y < RF_TILE; ++y)
                std::memcpy(band.data() + (std::size_t(y) * S + std::size_t(tx) * RF_TILE) * 4,
                            t + std::size_t(y) * RF_TILE * 4, RF_TILE * 8);
        }
        f.write(band.data(), band.size() * 2);
    }
}

// An output buffer, its pages touched before the clock starts, as a buffer an application reuses would be.
std::unique_ptr<std::uint16_t[]> output(std::uint32_t S) {
    std::size_t n = std::size_t(S) * S * 4;
    auto p = std::make_unique_for_overwrite<std::uint16_t[]>(n);
    std::memset(p.get(), 0, n * 2);
    return p;
}

} // namespace

int main(int argc, char **argv) {
    const Args a = parse(argc, argv);
    std::unique_ptr<rf_pool, decltype(&rf_pool_destroy)> pool(rf_pool_create(a.threads), rf_pool_destroy);
    if (!pool) fail("could not start the threads");
    const std::uint32_t S = a.size;
    try {
        if (a.kernel == "composite") {
            trial::Document doc = trial::make_document(S, std::max(a.threads, 8u));
            auto out = output(S);
            timed(a, [&] { check(rf_composite(pool.get(), S / RF_TILE, S / RF_TILE, doc.layers.data(),
                                              doc.layers.size(), out.get())); });
            if (!a.out.empty()) write_tiled(a.out, out.get(), S);
        } else if (a.kernel == "blur") {
            auto in = trial::make_test_image(S, std::max(a.threads, 8u));
            constexpr std::uint32_t radius = 20;
            float weights[2 * radius + 1];
            check(rf_gaussian_weights(radius, radius / 3.0, weights));
            auto out = output(S);
            timed(a, [&] { check(rf_blur(pool.get(), S, S, in.get(), out.get(), weights, radius)); });
            if (!a.out.empty()) write_rows(a.out, out.get(), S);
        } else if (a.kernel == "colour" || a.kernel == "colour-lut") {
            auto in = trial::make_test_image(S, std::max(a.threads, 8u));
            auto out = output(S);
            if (a.kernel == "colour") {
                std::unique_ptr<rf_colour, decltype(&rf_colour_destroy)> t(rf_colour_create(trial::srgb_to_p3),
                                                                            rf_colour_destroy);
                if (!t) fail("could not make the colour transform");
                timed(a, [&] { check(rf_colour_apply(pool.get(), t.get(), S, S, in.get(), out.get())); });
            } else {
                const std::vector<float> lut = trial::make_lut();
                timed(a, [&] { check(rf_lut3d_apply(pool.get(), lut.data(), 33, S, S, in.get(), out.get())); });
            }
            if (!a.out.empty()) write_rows(a.out, out.get(), S);
        } else if (a.kernel == "hdr" || a.kernel == "delta-e") {
            // The twins of rocketfactory-colour's scalar kernels (card rocketfactory-2).
            auto out = output(S);
            if (a.kernel == "hdr") {
                auto in = trial::make_test_image(S, std::max(a.threads, 8u));
                timed(a, [&] { check(rf_twin_hdr(pool.get(), S, in.get(), out.get())); });
            } else {
                timed(a, [&] { check(rf_twin_delta_e(pool.get(), S, out.get())); });
            }
            if (!a.out.empty()) write_rows(a.out, out.get(), S);
        } else if (a.kernel == "path") {
            if (a.scene.empty()) fail("path needs --scene FILE");
            const trial::Scene scene = trial::read_scene(a.scene.c_str());
            if (scene.size != S) fail("the scene was made for another size");
            const std::uint16_t white[4] = {65535, 65535, 65535, 65535};
            auto out = output(S);
            timed(a, [&] { check(rf_fill_paths(pool.get(), S, S, scene.paths.data(), scene.paths.size(), white,
                                               out.get())); });
            if (!a.out.empty()) write_rows(a.out, out.get(), S);
        } else {
            fail("no kernel " + a.kernel + ": composite, blur, colour, colour-lut, path, hdr or delta-e");
        }
    } catch (const std::bad_alloc &) {
        fail("out of memory making the inputs");
    } catch (const std::runtime_error &e) {
        fail(e.what());
    }
    return 0;
}
