"""Kernel 2: the separable Gaussian blur, radius 20 (BRIEF.md, kernel 2).

Both passes are done together, a block at a time, so the image between them is
never written out: the image is cut into blocks of STRIP columns by BAND rows,
in parallel. A block walks its rows top to bottom; each source row's horizontal
pass (rounded to 16 bits, kept as f32) goes into a ring of the last 41 rows, and
as soon as the ring holds every row an output row needs, its vertical pass is
made from the ring. The ring and the row being filtered stay in the core's L2.
Channels are interleaved, so a pixel's horizontal neighbour is four values on,
and thirty-two values (eight pixels) are filtered together.
"""

from std.collections import Array
from std.math import exp, floor
from std.memory.alloc import unsafe_alloc

from .common import U16Ptr, F32Ptr
from .pool import Work, parallel_for


comptime R = 20
comptime TAPS = 2 * R + 1
comptime STRIP = 256  # pixels across a block
comptime BAND = 512  # rows down a block
comptime ROW = STRIP * 4  # values across a block
comptime LINE = (STRIP + 2 * R) * 4  # values of a source row the horizontal pass reads
comptime VW = 64  # values filtered together: sixteen pixels, eight AVX2 vectors, enough sums in flight to cover the FMA's latency
comptime CW = 32  # values widened from u16 to f32 together
comptime SCRATCH = TAPS * ROW + LINE  # f32 a worker: the ring, then the line

comptime V = SIMD[DType.float32, VW]


def blur_weights(w: F32Ptr):
    """`exp(-k^2 / (2 sigma^2))` for k = -R .. R, sigma = R / 3, normalised to sum 1 in f64, stored as f32."""
    var sigma = Float64(R) / 3.0
    var sum = 0.0
    for k in range(-R, R + 1):
        sum += exp(-Float64(k * k) / (2 * sigma * sigma))
    for k in range(-R, R + 1):
        w[unsafe_offset=k + R] = Float32(exp(-Float64(k * k) / (2 * sigma * sigma)) / sum)


struct _Blocks(Work):
    var src: U16Ptr
    var dst: U16Ptr
    var size: Int
    var weights: F32Ptr
    var scratch: F32Ptr

    def __init__(out self, src: U16Ptr, dst: U16Ptr, size: Int, weights: F32Ptr, scratch: F32Ptr):
        self.src = src
        self.dst = dst
        self.size = size
        self.weights = weights
        self.scratch = scratch

    def _horizontal(self, r: Int, x0: Int, line: F32Ptr, into: F32Ptr):
        """Row `r`'s pixels x0 .. x0 + STRIP, filtered across and rounded, into `into`."""
        var s = self.size
        var row = self.src.unsafe_offset(r * s * 4)
        if x0 >= R and x0 + STRIP + R <= s:
            var from_ = row.unsafe_offset((x0 - R) * 4)
            comptime assert LINE % CW == 0
            for v in range(0, LINE, CW):
                line.unsafe_store(v, from_.unsafe_load[width=CW](v).cast[DType.float32]())
        else:
            # A block at the image's edge: the pixels past it are the edge's.
            for i in range(STRIP + 2 * R):
                var x = min(max(x0 - R + i, 0), s - 1)
                line.unsafe_store(i * 4, row.unsafe_load[width=4](x * 4).cast[DType.float32]())
        var w = self.weights
        for j in range(0, ROW, VW):
            var acc = V(0)
            comptime for k in range(TAPS):
                acc = line.unsafe_load[width=VW](j + 4 * k).fma(V(w[unsafe_offset=k]), acc)
            into.unsafe_store(j, floor(acc + 0.5))

    def run(self, item: Int, worker: Int):
        var s = self.size
        var strips = s // STRIP
        var x0 = (item % strips) * STRIP
        var y0 = (item // strips) * BAND
        var y1 = min(y0 + BAND, s)
        var ring = self.scratch.unsafe_offset(worker * SCRATCH)
        var line = ring.unsafe_offset(TAPS * ROW)
        var w = self.weights
        var pending = max(y0 - R, 0)  # the next source row to filter across
        var rows = Array[Int, TAPS](fill=0)
        for y in range(y0, y1):
            var need = min(y + R, s - 1)
            while pending <= need:
                self._horizontal(pending, x0, line, ring.unsafe_offset((pending % TAPS) * ROW))
                pending += 1
            comptime for k in range(TAPS):
                rows[k] = (min(max(y + k - R, 0), s - 1) % TAPS) * ROW
            var dst_row = self.dst.unsafe_offset((y * s + x0) * 4)
            for j in range(0, ROW, VW):
                var acc = V(0)
                comptime for k in range(TAPS):
                    acc = ring.unsafe_load[width=VW](rows[k] + j).fma(V(w[unsafe_offset=k]), acc)
                dst_row.unsafe_store(j, floor(acc + 0.5).cast[DType.uint16]())


def blur(src: U16Ptr, dst: U16Ptr, size: Int, weights: F32Ptr, threads: Int):
    """Blurs `src` (RGBA16, row-major, size * size) into `dst` with the TAPS `weights` of `blur_weights`."""
    var workers = max(1, threads)
    var scratch = unsafe_alloc[Float32](workers * SCRATCH, alignment=64)
    var blocks = (size // STRIP) * ((size + BAND - 1) // BAND)
    parallel_for(blocks, threads, _Blocks(src, dst, size, weights, scratch))
    scratch.unsafe_free()
