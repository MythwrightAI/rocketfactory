// A fixed pool of threads that runs one parallel loop at a time, the calling thread taking part.
//
// std::thread, a mutex and a condition variable only, so the same code runs natively and under Emscripten's
// pthreads. Indices are handed out one at a time from an atomic counter: the kernels give it items big enough
// (a tile, a block of rows) that the counter costs nothing, and uneven items balance by themselves.
#pragma once

#include <atomic>
#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <mutex>
#include <thread>
#include <utility>
#include <vector>

namespace rf {

class Pool {
public:
    explicit Pool(unsigned threads);
    ~Pool();
    Pool(const Pool &) = delete;
    Pool &operator=(const Pool &) = delete;

    unsigned threads() const { return unsigned(workers_.size()) + 1; }

    // Calls fn(index, worker) for every index in [0, count), worker in [0, threads()), and returns when all are
    // done. The first exception thrown by fn is rethrown here, after every thread has stopped taking work.
    template <class Fn>
    void for_each(std::size_t count, Fn &&fn) {
        if (count == 0) return;
        if (workers_.empty() || count == 1) {
            for (std::size_t i = 0; i < count; ++i) fn(i, 0u);
            return;
        }
        run(count, &fn, [](void *f, std::size_t i, unsigned w) { (*static_cast<Fn *>(f))(i, w); });
    }

private:
    using Body = void (*)(void *, std::size_t, unsigned);
    void run(std::size_t count, void *ctx, Body body);
    void work(unsigned worker);
    void drain(unsigned worker);

    std::vector<std::thread> workers_;
    std::mutex mutex_;
    std::condition_variable wake_, done_;
    std::uint64_t generation_ = 0;
    unsigned busy_ = 0;
    bool stopping_ = false;

    void *ctx_ = nullptr;
    Body body_ = nullptr;
    std::size_t count_ = 0;
    std::atomic<std::size_t> next_{0};
    std::exception_ptr error_;
};

} // namespace rf
