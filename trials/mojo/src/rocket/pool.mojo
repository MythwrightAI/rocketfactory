"""Running a kernel's items on exactly N threads.

Mojo 1.2's standard library has no public `parallelize`: it moved to the MAX
package (`max.algorithm`), which is not part of the standard library, and the
runtime's task primitives (`std.runtime._asyncrt`) are private and documented as
not to be built on. So the kernels run on threads of their own, made with the
system's pthreads through `external_call`: N - 1 threads are started for a
parallel region and the calling thread is the N-th, and every thread takes the
next item from one atomic counter until none are left. With N = 1 no thread is
started and the items run in order on the caller.

This also keeps the kernels free of the Mojo runtime, so they can be called from
a host program that never started it.
"""

from std.atomic import Atomic
from std.ffi import external_call, c_int
from std.memory.alloc import unsafe_alloc


comptime RawPtr = Pointer[NoneType, MutUntrackedOrigin]


trait Work:
    """A parallel region's body: `run(item, worker)` for every item, where
    `worker` in [0, threads) names the thread, for per-thread scratch."""

    def run(self, item: Int, worker: Int):
        ...


struct _Job[T: Work]:
    var work: Pointer[Self.T, MutUntrackedOrigin]
    var next: Atomic[Int64]
    var started: Atomic[Int64]
    var items: Int

    def __init__(out self, work: Pointer[Self.T, MutUntrackedOrigin], items: Int):
        self.work = work
        self.next = Atomic[Int64](0)
        self.started = Atomic[Int64](0)
        self.items = items


def _drain[T: Work](job: Pointer[_Job[T], MutUntrackedOrigin], worker: Int):
    while True:
        var item = Int(job[].next.fetch_add(1))
        if item >= job[].items:
            return
        job[].work[].run(item, worker)


def _thread_main[T: Work](arg: RawPtr) abi("C") -> RawPtr:
    var job = arg.unsafe_bitcast[_Job[T]]()
    # Worker 0 is the caller; the threads number themselves 1, 2, ... in the order they start.
    var worker = Int(job[].started.fetch_add(1)) + 1
    _drain[T](job, worker)
    return arg


def parallel_for[T: Work](items: Int, threads: Int, work: T):
    """Runs `work.run(i, w)` for i in [0, items) on `threads` threads and
    returns when every item is done."""
    if threads <= 1 or items <= 1:
        for i in range(items):
            work.run(i, 0)
        return
    var n = min(threads, items)
    var job = _Job[T](
        Pointer(to=work).unsafe_mut_cast[True]().unsafe_origin_cast[MutUntrackedOrigin](), items
    )
    var jp = Pointer(to=job).unsafe_bitcast[NoneType]().unsafe_origin_cast[MutUntrackedOrigin]()
    var tids = unsafe_alloc[UInt64](n)
    var entry = _thread_main[T]
    for t in range(1, n):
        var rc = external_call["pthread_create", c_int](tids.unsafe_offset(t), Int(0), entry, jp)
        if rc != 0:
            # A thread that could not be started is simply not there: the others take its items.
            tids[unsafe_offset=t] = 0
    _drain[T](Pointer(to=job).unsafe_origin_cast[MutUntrackedOrigin](), 0)
    for t in range(1, n):
        if tids[unsafe_offset=t] != 0:
            _ = external_call["pthread_join", c_int](tids[unsafe_offset=t], Int(0))
    tids.unsafe_free()
    # The threads reach `job` only through a raw pointer, which the compiler does
    # not follow: without this, `job` ends at its last visible use, before the
    # threads are joined, and its stores are dropped.
    _ = job^
