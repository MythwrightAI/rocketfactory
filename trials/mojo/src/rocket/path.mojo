"""Kernel 4: the anti-aliased path fill (BRIEF.md, kernel 4).

Coverage is the exact area, by signed-area accumulation as the reference does it:
each edge deposits, row by row, the area it leaves to its right in the cells it
crosses, and a running sum along a row gives each pixel's coverage.

The canvas is worked in 256 x 256 tiles, each in strips of rows, in parallel.
The paths are binned to the tiles their bounds touch, in order. For a strip, each
of its tile's paths is rasterised into the strip's rows only: a deposit left of
the tile is added into the tile's first column (a running sum only needs their
total) and one right of it is dropped, so the coverage is the same as the whole
path's. Then the running sum, the coverage and the src-over blend are done eight
pixels at a time on a planar f32 canvas, rounded once at the end.

The edge walk is scalar and in f64, as in the reference: positions reach 8,192,
where f32 has a thousandth of a pixel left, and the walk is a small part of the
time beside the per-pixel work.
"""

from std.collections import List
from std.math import floor, ceil
from std.memory.alloc import unsafe_alloc

from .common import U16Ptr, F32Ptr, to16
from .pool import Work, parallel_for


comptime TILE = 256
comptime STRIP = 64  # rows of a tile worked together
comptime STRIP_PX = STRIP * TILE
comptime W = 8
comptime V = SIMD[DType.float32, W]
comptime SCRATCH = 5 * STRIP_PX  # f32 a worker: four canvas planes, then the accumulation rows

comptime MAGIC = UInt32(0x43534652)


struct Scene(Movable):
    """The path kernel's scene as read from its file: colours, and every path's points one after another."""

    var size: Int
    var count: Int
    var colours: List[UInt16]  # count * 4, premultiplied RGBA
    var starts: List[Int]  # count + 1: path j's points are starts[j] ..< starts[j + 1]
    var points: List[Float32]  # x, y

    def __init__(out self, path: String) raises:
        var f = open(path, "r")
        var b = f.read_bytes()
        f.close()
        var at: Int

        def u32(at: Int) {imm b} -> UInt32:
            return UInt32(b[at]) | (UInt32(b[at + 1]) << 8) | (UInt32(b[at + 2]) << 16) | (UInt32(b[at + 3]) << 24)

        if len(b) < 12 or u32(0) != MAGIC:
            raise Error("could not read the scene " + path)
        self.size = Int(u32(4))
        self.count = Int(u32(8))
        self.colours = List[UInt16]()
        self.starts = List[Int]()
        self.points = List[Float32]()
        at = 12
        self.starts.append(0)
        for _ in range(self.count):
            if at + 12 > len(b):
                raise Error("the scene is short")
            for c in range(4):
                self.colours.append(UInt16(b[at + 2 * c]) | (UInt16(b[at + 2 * c + 1]) << 8))
            var n = Int(u32(at + 8))
            at += 12
            if at + n * 8 > len(b):
                raise Error("the scene is short")
            for k in range(2 * n):
                self.points.append(Float32(from_bits=u32(at + 4 * k)))
            at += n * 8
            self.starts.append(self.starts[len(self.starts) - 1] + n)


@fieldwise_init
struct _Box(Copyable, Movable):
    """A path's pixel box, as the reference's `path_coverage` takes it."""

    var x: Int
    var y: Int
    var w: Int
    var h: Int


struct _Strips(Work):
    var points: Pointer[Float32, MutUntrackedOrigin]
    var starts: Pointer[Int, MutUntrackedOrigin]
    var colours: Pointer[UInt16, MutUntrackedOrigin]
    var boxes: Pointer[_Box, MutUntrackedOrigin]
    var bin_starts: Pointer[Int, MutUntrackedOrigin]
    var bins: Pointer[Int, MutUntrackedOrigin]
    var size: Int
    var dst: U16Ptr
    var scratch: F32Ptr

    def __init__(
        out self,
        points: Pointer[Float32, MutUntrackedOrigin],
        starts: Pointer[Int, MutUntrackedOrigin],
        colours: Pointer[UInt16, MutUntrackedOrigin],
        boxes: Pointer[_Box, MutUntrackedOrigin],
        bin_starts: Pointer[Int, MutUntrackedOrigin],
        bins: Pointer[Int, MutUntrackedOrigin],
        size: Int,
        dst: U16Ptr,
        scratch: F32Ptr,
    ):
        self.points = points
        self.starts = starts
        self.colours = colours
        self.boxes = boxes
        self.bin_starts = bin_starts
        self.bins = bins
        self.size = size
        self.dst = dst
        self.scratch = scratch

    def run(self, item: Int, worker: Int):
        comptime strips = TILE // STRIP
        var g = self.size // TILE
        var tile = item // strips
        var tx0 = (tile % g) * TILE
        var sy0 = (tile // g) * TILE + (item % strips) * STRIP
        var canvas = self.scratch.unsafe_offset(worker * SCRATCH)
        var acc = canvas.unsafe_offset(4 * STRIP_PX)
        for p in range(0, 4 * STRIP_PX, W):
            canvas.unsafe_store(p, V(1))
        for p in range(0, STRIP_PX, W):
            acc.unsafe_store(p, V(0))
        for b in range(self.bin_starts[unsafe_offset=tile], self.bin_starts[unsafe_offset=tile + 1]):
            var j = self.bins[unsafe_offset=b]
            ref box = self.boxes[unsafe_offset=j]
            var ry0 = max(box.y, sy0)
            var ry1 = min(box.y + box.h, sy0 + STRIP)
            if ry0 >= ry1:
                continue
            var first = self.starts[unsafe_offset=j]
            var n = self.starts[unsafe_offset=j + 1] - first
            for k in range(n):
                var a = first + k
                var e = first + (k + 1) % n
                _edge(
                    acc, tx0, sy0, ry0, ry1,
                    Float64(self.points[unsafe_offset=2 * a]), Float64(self.points[unsafe_offset=2 * a + 1]),
                    Float64(self.points[unsafe_offset=2 * e]), Float64(self.points[unsafe_offset=2 * e + 1]),
                )
            # The box's columns in this tile; the sum runs one column past them so every deposit is cleared.
            var c0 = max(box.x - tx0, 0)
            var c1 = min(box.x + box.w - tx0, TILE)
            if c0 >= c1:
                for y in range(ry0 - sy0, ry1 - sy0):
                    for c in range(0, TILE, W):
                        acc.unsafe_store(y * TILE + c, V(0))
                continue
            _blend_rows(canvas, acc, ry0 - sy0, ry1 - sy0, c0, c1, self.colours.unsafe_offset(4 * j))
        var dst = self.dst
        var s = self.size
        for y in range(STRIP):
            var row = dst.unsafe_offset(((sy0 + y) * s + tx0) * 4)
            for c in range(0, TILE, W):
                var p = y * TILE + c
                var r = to16(canvas.unsafe_load[width=W](p))
                var gg = to16(canvas.unsafe_load[width=W](STRIP_PX + p))
                var bb = to16(canvas.unsafe_load[width=W](2 * STRIP_PX + p))
                var aa = to16(canvas.unsafe_load[width=W](3 * STRIP_PX + p))
                row.unsafe_store(c * 4, r.interleave(bb).interleave(gg.interleave(aa)))


@always_inline
def _put(row: F32Ptr, cell: Int, v: Float64):
    """A deposit into the strip's row at tile column `cell`: those left of the tile go into column 0."""
    if cell < TILE:
        var c = max(cell, 0)
        row[unsafe_offset=c] = row[unsafe_offset=c] + Float32(v)


def _edge(acc: F32Ptr, tx0: Int, sy0: Int, ry0: Int, ry1: Int, x0p: Float64, y0p: Float64, x1p: Float64, y1p: Float64):
    """One edge's deposits into rows ry0 ..< ry1 (document rows) of the strip that starts at row sy0.

    The reference's `draw_line`, in document coordinates, clipped to the rows and the tile's columns."""
    if y0p == y1p:
        return
    var dir = 1.0
    var px0 = x0p
    var py0 = y0p
    var px1 = x1p
    var py1 = y1p
    if py0 > py1:
        dir = -1.0
        px0 = x1p
        py0 = y1p
        px1 = x0p
        py1 = y0p
    if py1 <= Float64(ry0) or py0 >= Float64(ry1):
        return
    if Int(floor(min(px0, px1))) >= tx0 + TILE:
        return  # every deposit would be right of the tile
    var dxdy = (px1 - px0) / (py1 - py0)
    var ystart = Int(floor(py0))
    var x = px0
    if ystart < ry0:
        ystart = ry0
        x = px0 + (Float64(ry0) - py0) * dxdy
    var yend = min(Int(ceil(py1)), ry1)
    for y in range(ystart, yend):
        var row = acc.unsafe_offset((y - sy0) * TILE)
        var dy = min(Float64(y) + 1.0, py1) - max(Float64(y), py0)
        var xnext = x + dxdy * dy
        var d = dy * dir
        var xa = min(x, xnext)
        var xb = max(x, xnext)
        var xaf = floor(xa)
        var xai = Int(xaf) - tx0
        var xbc = ceil(xb)
        var xbi = Int(xbc) - tx0
        if xbi <= xai + 1:
            var xmf = 0.5 * (x + xnext) - xaf
            _put(row, xai, d - d * xmf)
            _put(row, xai + 1, d * xmf)
        else:
            var s = 1.0 / (xb - xa)
            var xa_f = xa - xaf
            var a0 = 0.5 * s * (1 - xa_f) * (1 - xa_f)
            var xb_f = xb - xbc + 1.0
            var am = 0.5 * s * xb_f * xb_f
            _put(row, xai, d * a0)
            if xbi == xai + 2:
                _put(row, xai + 1, d * (1 - a0 - am))
            else:
                var a1 = s * (1.5 - xa_f)
                _put(row, xai + 1, d * (a1 - a0))
                # Cells xai + 2 ..< xbi - 1 each take d * s: those left of the tile together, those in it one by one.
                var lo = xai + 2
                var hi = xbi - 1
                if lo < 0:
                    _put(row, 0, d * s * Float64(min(hi, 0) - lo))
                    lo = 0
                var ds = Float32(d * s)
                for xi in range(lo, min(hi, TILE)):
                    row[unsafe_offset=xi] = row[unsafe_offset=xi] + ds
                var a2 = a1 + Float64(xbi - xai - 3) * s
                _put(row, xbi - 1, d * (1 - a2 - am))
            _put(row, xbi, d * am)
        x = xnext


def _blend_rows(canvas: F32Ptr, acc: F32Ptr, y0: Int, y1: Int, c0: Int, c1: Int, colour: Pointer[UInt16, MutUntrackedOrigin]):
    """Rows y0 ..< y1 of the strip: the running sum of the deposits, the coverage, and the
    src-over blend for columns c0 ..< c1; the deposits are cleared as they are read."""
    var sr = V(Float32(colour[unsafe_offset=0]) / 65535)
    var sg = V(Float32(colour[unsafe_offset=1]) / 65535)
    var sb = V(Float32(colour[unsafe_offset=2]) / 65535)
    var sa = V(Float32(colour[unsafe_offset=3]) / 65535)
    var start = c0 - c0 % W
    var stop = min(TILE, (c1 + W) - (c1 + W) % W)  # one column past c1, rounded up
    var lane = SIMD[DType.int32, W](0, 1, 2, 3, 4, 5, 6, 7)
    for y in range(y0, y1):
        var row = acc.unsafe_offset(y * TILE)
        var carry = V(0)
        for c in range(start, stop, W):
            var v = row.unsafe_load[width=W](c)
            row.unsafe_store(c, V(0))
            v += v.shift_right[1]()
            v += v.shift_right[2]()
            v += v.shift_right[4]()
            v += carry
            carry = V(v[W - 1])
            var col = lane + Int32(c)
            var inside = col.ge(Int32(c0)) & col.lt(Int32(c1))
            var cov = inside.select(min(abs(v), V(1)), V(0))
            var keep = 1 - sa * cov
            var p = y * TILE + c
            canvas.unsafe_store(p, sr.fma(cov, canvas.unsafe_load[width=W](p) * keep))
            canvas.unsafe_store(STRIP_PX + p, sg.fma(cov, canvas.unsafe_load[width=W](STRIP_PX + p) * keep))
            canvas.unsafe_store(2 * STRIP_PX + p, sb.fma(cov, canvas.unsafe_load[width=W](2 * STRIP_PX + p) * keep))
            canvas.unsafe_store(3 * STRIP_PX + p, sa.fma(cov, canvas.unsafe_load[width=W](3 * STRIP_PX + p) * keep))


def path_fill(scene: Scene, dst: U16Ptr, threads: Int):
    """Fills `scene`'s paths in order onto an opaque white canvas, into `dst` (RGBA16, row-major)."""
    var s = scene.size
    var g = s // TILE
    # Each path's box, and the paths binned to the tiles their boxes touch, in order.
    var boxes = List[_Box]()
    var counts = List[Int](length=g * g + 1, fill=0)
    for j in range(scene.count):
        var minx = 1e30
        var miny = 1e30
        var maxx = -1e30
        var maxy = -1e30
        for k in range(scene.starts[j], scene.starts[j + 1]):
            var x = Float64(scene.points[2 * k])
            var y = Float64(scene.points[2 * k + 1])
            minx = min(minx, x)
            maxx = max(maxx, x)
            miny = min(miny, y)
            maxy = max(maxy, y)
        var bx = Int(floor(minx))
        var by = Int(floor(miny))
        var box = _Box(bx, by, Int(ceil(maxx)) - bx + 1, Int(ceil(maxy)) - by + 1)
        boxes.append(box^)
    var spans = List[Int]()  # tx0, tx1, ty0, ty1 a path, inclusive; empty when off the canvas
    for j in range(scene.count):
        ref b = boxes[j]
        var tx0 = max(b.x, 0) // TILE
        var tx1 = min(b.x + b.w - 1, s - 1) // TILE
        var ty0 = max(b.y, 0) // TILE
        var ty1 = min(b.y + b.h - 1, s - 1) // TILE
        if b.x + b.w <= 0 or b.y + b.h <= 0 or b.x >= s or b.y >= s:
            tx1 = tx0 - 1
        spans.append(tx0)
        spans.append(tx1)
        spans.append(ty0)
        spans.append(ty1)
        for ty in range(ty0, ty1 + 1):
            for tx in range(tx0, tx1 + 1):
                counts[ty * g + tx + 1] += 1
    for t in range(g * g):
        counts[t + 1] += counts[t]
    var fill = List[Int](length=g * g, fill=0)
    var bins = List[Int](length=max(counts[g * g], 1), fill=0)
    for j in range(scene.count):
        for ty in range(spans[4 * j + 2], spans[4 * j + 3] + 1):
            for tx in range(spans[4 * j], spans[4 * j + 1] + 1):
                var t = ty * g + tx
                bins[counts[t] + fill[t]] = j
                fill[t] += 1
    var workers = max(1, threads)
    var scratch = unsafe_alloc[Float32](workers * SCRATCH, alignment=64)
    parallel_for(
        g * g * (TILE // STRIP),
        threads,
        _Strips(
            _raw(scene.points), _raw(scene.starts), _raw(scene.colours), _raw(boxes), _raw(counts), _raw(bins),
            s, dst, scratch,
        ),
    )
    scratch.unsafe_free()
    _ = boxes^
    _ = counts^
    _ = bins^


@always_inline
def _raw[T: Copyable](list: List[T]) -> Pointer[T, MutUntrackedOrigin]:
    return list.unsafe_ptr().unsafe_mut_cast[True]().unsafe_origin_cast[MutUntrackedOrigin]()
