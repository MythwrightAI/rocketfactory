"""Kernel 1: the tiled composite of twenty layers (BRIEF.md, kernel 1).

Every layer is stored as 256 x 256 tiles of premultiplied RGBA16, interleaved,
only where it is, and every layer above the first has a tiled 16-bit mask. The
document is composited tile by tile, in parallel over tiles. Within a tile the
layers are applied one after another to an f32 accumulator, rounded to 16 bits
once after the last; the accumulator is planar (R, G, B, A planes) so eight
pixels are one AVX2 vector per channel. A tile is worked in strips of rows so the
accumulator stays in the core's L2 while the twenty layers pass over it.
"""

from std.collections import List
from std.memory.alloc import unsafe_alloc

from .common import U16Ptr, F32Ptr, hash32, hash2, to16
from .pool import Work, parallel_for


comptime TILE = 256
comptime TILE_PX = TILE * TILE
comptime LAYERS = 20
comptime W = 8  # pixels a vector: eight f32 lanes
comptime STRIP = 32  # rows of a tile composited together
comptime STRIP_PX = STRIP * TILE

comptime V = SIMD[DType.float32, W]


@fieldwise_init
struct Layer(Copyable, Movable):
    var xt: Int
    var yt: Int
    var wt: Int
    var ht: Int
    var alpha: UInt32
    var mode: Int
    var opacity: Float64
    var base0: UInt32
    var base1: UInt32
    var base2: UInt32
    var pixels: U16Ptr  # wt * ht tiles of TILE_PX * 4 values
    var mask: U16Ptr  # wt * ht tiles of TILE_PX values; none for layer 0

    def covers(self, tx: Int, ty: Int) -> Bool:
        return tx >= self.xt and tx < self.xt + self.wt and ty >= self.yt and ty < self.yt + self.ht

    def tile_index(self, tx: Int, ty: Int) -> Int:
        return (ty - self.yt) * self.wt + (tx - self.xt)


def layer_params(size: Int, i: Int) -> Layer:
    var g = UInt32(size // TILE)
    var n = UInt32(i)
    var base0 = hash2(n, 4) & 0xFFFF
    var base1 = hash2(n, 5) & 0xFFFF
    var base2 = hash2(n, 6) & 0xFFFF
    var none = U16Ptr.unsafe_dangling()
    if i == 0:
        return Layer(0, 0, Int(g), Int(g), 65535, 0, 1.0, base0, base1, base2, none, none)
    var wt = max(UInt32(1), g * (8 + hash2(n, 2) % 17) // 32)
    var ht = max(UInt32(1), g * (8 + hash2(n, 3) % 17) // 32)
    var xt = hash2(n, 0) % (g - wt + 1)
    var yt = hash2(n, 1) % (g - ht + 1)
    var opacity = Float64(32768 + hash2(n, 8) % 32768) / 65535.0
    var alpha = 16384 + hash2(n, 7) % 49152
    return Layer(Int(xt), Int(yt), Int(wt), Int(ht), alpha, i % 8, opacity, base0, base1, base2, none, none)


struct _MakeLayerTiles(Work):
    """Writes one layer's tiles (pixels and mask) from the brief's formulas."""

    var layer: Layer
    var index: Int

    def __init__(out self, layer: Layer, index: Int):
        self.layer = layer.copy()
        self.index = index

    def run(self, item: Int, worker: Int):
        ref L = self.layer
        var i = UInt32(self.index)
        var lx = item % L.wt
        var ly = item // L.wt
        var pix = L.pixels.unsafe_offset(item * TILE_PX * 4)
        var x0 = UInt64(L.xt * TILE)
        var y0 = UInt64(L.yt * TILE)
        var wm1 = UInt64(L.wt * TILE - 1)
        var hm1 = UInt64(L.ht * TILE - 1)
        for py in range(TILE):
            var y = UInt32((L.yt + ly) * TILE + py)
            for px in range(TILE):
                var x = UInt32((L.xt + lx) * TILE + px)
                var p = hash32((x >> 3) + (y >> 3) * 1024 + i * 1048576)
                var apx: UInt64 = 65535
                if self.index != 0:
                    apx = UInt64(L.alpha * (128 + ((p >> 24) & 127)) // 255)
                var o = pix.unsafe_offset((py * TILE + px) * 4)
                var u0 = UInt64((L.base0 + (p & 0xFF) * 97) & 0xFFFF)
                var u1 = UInt64((L.base1 + ((p >> 8) & 0xFF) * 97) & 0xFFFF)
                var u2 = UInt64((L.base2 + ((p >> 16) & 0xFF) * 97) & 0xFFFF)
                o[unsafe_offset=0] = UInt16((u0 * apx + 32767) // 65535)
                o[unsafe_offset=1] = UInt16((u1 * apx + 32767) // 65535)
                o[unsafe_offset=2] = UInt16((u2 * apx + 32767) // 65535)
                o[unsafe_offset=3] = UInt16(apx)
                if self.index != 0:
                    var m: UInt64
                    if self.index % 2 == 1:
                        m = (UInt64(x) - x0) * 65535 // wm1
                    else:
                        m = (UInt64(y) - y0) * 65535 // hm1
                    L.mask[unsafe_offset=item * TILE_PX + py * TILE + px] = UInt16(m)


struct Document:
    """The composite's inputs: twenty layers, each with its tiles (and mask) allocated where it is."""

    var size: Int
    var layers: List[Layer]

    def __init__(out self, size: Int, threads: Int):
        self.size = size
        self.layers = List[Layer]()
        for i in range(LAYERS):
            var L = layer_params(size, i)
            var tiles = L.wt * L.ht
            L.pixels = unsafe_alloc[UInt16](tiles * TILE_PX * 4, alignment=64)
            if i != 0:
                L.mask = unsafe_alloc[UInt16](tiles * TILE_PX, alignment=64)
            parallel_for(tiles, threads, _MakeLayerTiles(L, i))
            self.layers.append(L^)

    def __deinit__(deinit self):
        for i in range(len(self.layers)):
            self.layers[i].pixels.unsafe_free()
            if i != 0:
                self.layers[i].mask.unsafe_free()


@always_inline
def _blend_fn[mode: Int](b: V, s: V) -> V:
    comptime if mode == 1:
        return b * s
    elif mode == 2:
        return b + s - b * s
    elif mode == 3:
        return b.le(0.5).select(2 * b * s, 1 - 2 * (1 - b) * (1 - s))
    elif mode == 4:
        return min(b, s)
    elif mode == 5:
        return max(b, s)
    elif mode == 6:
        return abs(b - s)
    elif mode == 7:
        return min(V(1), b + s)
    else:
        return s


def _blend_strip[mode: Int, masked: Bool](acc: F32Ptr, pix: U16Ptr, mask: U16Ptr, opacity: Float32):
    """One layer onto STRIP_PX pixels of the accumulator: `pix` and `mask` point at the strip's first pixel."""
    var kscale = opacity / 65535
    comptime inv = Float32(1.0 / 65535.0)
    for p in range(0, STRIP_PX, W):
        var px = pix.unsafe_load[width = W * 4](p * 4)
        var rb_ga = px.deinterleave()
        var r_b = rb_ga[0].deinterleave()
        var g_a = rb_ga[1].deinterleave()
        var k: V
        comptime if masked:
            k = mask.unsafe_load[width=W](p).cast[DType.float32]() * kscale
        else:
            k = V(65535) * kscale
        var kk = k * inv
        var as_ = g_a[1].cast[DType.float32]() * kk
        var cs0 = r_b[0].cast[DType.float32]() * kk
        var cs1 = g_a[0].cast[DType.float32]() * kk
        var cs2 = r_b[1].cast[DType.float32]() * kk
        var ab = acc.unsafe_load[width=W](3 * STRIP_PX + p)
        var cb0 = acc.unsafe_load[width=W](p)
        var cb1 = acc.unsafe_load[width=W](STRIP_PX + p)
        var cb2 = acc.unsafe_load[width=W](2 * STRIP_PX + p)
        var one_as = 1 - as_
        comptime if mode == 0:
            cb0 = cb0.fma(one_as, cs0)
            cb1 = cb1.fma(one_as, cs1)
            cb2 = cb2.fma(one_as, cs2)
        else:
            var s_pos = as_.gt(0)
            var b_pos = ab.gt(0)
            var rs = 1 / as_
            var rb = 1 / ab
            var one_ab = 1 - ab
            var asab = as_ * ab
            var Cs0 = s_pos.select((cs0 * rs).clamp(0, 1), V(0))
            var Cs1 = s_pos.select((cs1 * rs).clamp(0, 1), V(0))
            var Cs2 = s_pos.select((cs2 * rs).clamp(0, 1), V(0))
            var Cb0 = b_pos.select((cb0 * rb).clamp(0, 1), V(0))
            var Cb1 = b_pos.select((cb1 * rb).clamp(0, 1), V(0))
            var Cb2 = b_pos.select((cb2 * rb).clamp(0, 1), V(0))
            cb0 = cs0 * one_ab + cb0 * one_as + asab * _blend_fn[mode](Cb0, Cs0)
            cb1 = cs1 * one_ab + cb1 * one_as + asab * _blend_fn[mode](Cb1, Cs1)
            cb2 = cs2 * one_ab + cb2 * one_as + asab * _blend_fn[mode](Cb2, Cs2)
        acc.unsafe_store(p, cb0)
        acc.unsafe_store(STRIP_PX + p, cb1)
        acc.unsafe_store(2 * STRIP_PX + p, cb2)
        acc.unsafe_store(3 * STRIP_PX + p, ab.fma(one_as, as_))


def _blend_layer(mode: Int, masked: Bool, acc: F32Ptr, pix: U16Ptr, mask: U16Ptr, opacity: Float32):
    """Dispatches the layer's mode to a version compiled for it."""
    comptime for m in range(8):
        if mode == m:
            if masked:
                _blend_strip[m, True](acc, pix, mask, opacity)
            else:
                _blend_strip[m, False](acc, pix, mask, opacity)


struct _CompositeTiles(Work):
    var layers: Pointer[Layer, MutUntrackedOrigin]
    var count: Int
    var g: Int
    var dst: U16Ptr
    var scratch: F32Ptr  # one accumulator (4 * STRIP_PX) a worker

    def __init__(out self, layers: Pointer[Layer, MutUntrackedOrigin], count: Int, g: Int, dst: U16Ptr, scratch: F32Ptr):
        self.layers = layers
        self.count = count
        self.g = g
        self.dst = dst
        self.scratch = scratch

    def run(self, item: Int, worker: Int):
        var tx = item % self.g
        var ty = item // self.g
        var acc = self.scratch.unsafe_offset(worker * 4 * STRIP_PX)
        var dst = self.dst.unsafe_offset(item * TILE_PX * 4)
        for strip in range(0, TILE_PX, STRIP_PX):
            for p in range(0, 4 * STRIP_PX, W):
                acc.unsafe_store(p, V(0))
            for i in range(self.count):
                ref L = self.layers[unsafe_offset=i]
                if not L.covers(tx, ty):
                    continue
                var t = L.tile_index(tx, ty)
                var pix = L.pixels.unsafe_offset((t * TILE_PX + strip) * 4)
                var mask = L.mask.unsafe_offset(t * TILE_PX + strip) if i != 0 else L.mask
                _blend_layer(L.mode, i != 0, acc, pix, mask, Float32(L.opacity))
            for p in range(0, STRIP_PX, W):
                var r = to16(acc.unsafe_load[width=W](p))
                var g = to16(acc.unsafe_load[width=W](STRIP_PX + p))
                var b = to16(acc.unsafe_load[width=W](2 * STRIP_PX + p))
                var a = to16(acc.unsafe_load[width=W](3 * STRIP_PX + p))
                dst.unsafe_store((strip + p) * 4, r.interleave(b).interleave(g.interleave(a)))


def composite(doc: Document, dst: U16Ptr, threads: Int):
    """Composites `doc` into `dst`: the document's tiles, tile-major, TILE_PX * 4 values a tile."""
    var g = doc.size // TILE
    var workers = max(1, threads)
    var scratch = unsafe_alloc[Float32](workers * 4 * STRIP_PX, alignment=64)
    var layers = Pointer(to=doc.layers[0]).unsafe_mut_cast[True]().unsafe_origin_cast[MutUntrackedOrigin]()
    parallel_for(g * g, threads, _CompositeTiles(layers, len(doc.layers), g, dst, scratch))
    scratch.unsafe_free()


def untile_rows(tiled: U16Ptr, size: Int, band: Int, rows: U16Ptr):
    """Copies tile row `band` of a tiled image into `rows`: TILE rows of the row-major image."""
    var g = size // TILE
    for tx in range(g):
        var tile = tiled.unsafe_offset((band * g + tx) * TILE_PX * 4)
        for y in range(TILE):
            var src = tile.unsafe_offset(y * TILE * 4)
            var dst = rows.unsafe_offset((y * size + tx * TILE) * 4)
            for v in range(0, TILE * 4, 64):
                dst.unsafe_store(v, src.unsafe_load[width=64](v))
