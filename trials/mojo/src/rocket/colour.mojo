"""Kernel 3: the colour transform (`colour`) and its 3D LUT variant (`colour-lut`), BRIEF.md kernel 3.

Both are parallel over rows and work eight pixels at a time: a row's interleaved
RGBA16 is split into channel vectors with two `deinterleave`s, and the tables are
read with AVX2 gathers.

`colour` reads its input curve from a table of 65,536 entries (exact for 16-bit
input), applies the matrix in f32, and reads the output curve from a table of
4,096 intervals with linear interpolation, as an ICC engine would.

`colour-lut` interpolates a 33^3 LUT tetrahedrally. The tetrahedron is chosen per
lane with selects that follow the reference's six cases and their ties, so no
branch depends on the pixel.
"""

from std.math import floor

from .common import U16Ptr, F32Ptr, to16
from .pool import Work, parallel_for


comptime W = 8  # pixels a vector
comptime V = SIMD[DType.float32, W]
comptime I = SIMD[DType.int32, W]

comptime LIN_N = 65536
comptime ENC_N = 4096  # intervals of the output curve's table; ENC_N + 1 entries
comptime N3 = 33

comptime M00 = Float32(0.8224621)
comptime M01 = Float32(0.1775380)
comptime M02 = Float32(0.0000000)
comptime M10 = Float32(0.0331941)
comptime M11 = Float32(0.9668058)
comptime M12 = Float32(0.0000000)
comptime M20 = Float32(0.0170827)
comptime M21 = Float32(0.0723974)
comptime M22 = Float32(0.9105199)


def _clamp01(v: Float64) -> Float64:
    return 0.0 if v < 0 else (1.0 if v > 1 else v)


def lin(v: Float64) -> Float64:
    return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4


def enc(v: Float64) -> Float64:
    return 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055


def transform(r: Float64, g: Float64, b: Float64) -> Tuple[Float64, Float64, Float64]:
    """The whole transform in f64, unrounded: the LUT is built from it."""
    var l0 = lin(r)
    var l1 = lin(g)
    var l2 = lin(b)
    return (
        enc(_clamp01(0.8224621 * l0 + 0.1775380 * l1 + 0.0000000 * l2)),
        enc(_clamp01(0.0331941 * l0 + 0.9668058 * l1 + 0.0000000 * l2)),
        enc(_clamp01(0.0170827 * l0 + 0.0723974 * l1 + 0.9105199 * l2)),
    )


def colour_tables(lin_table: F32Ptr, enc_table: F32Ptr):
    """The input curve at every 16-bit value (LIN_N entries) and the output curve at k / ENC_N (ENC_N + 1 entries)."""
    for i in range(LIN_N):
        lin_table[unsafe_offset=i] = Float32(lin(Float64(i) / 65535.0))
    for k in range(ENC_N + 1):
        enc_table[unsafe_offset=k] = Float32(enc(Float64(k) / Float64(ENC_N)))


def build_lut(lut: F32Ptr):
    """The 33^3 x 3 LUT: the transform of each grid point, pushed away from its luminance by 1.25, clamped."""
    for ri in range(N3):
        for gi in range(N3):
            for bi in range(N3):
                var o = transform(Float64(ri) / 32.0, Float64(gi) / 32.0, Float64(bi) / 32.0)
                var l = 0.2126 * o[0] + 0.7152 * o[1] + 0.0722 * o[2]
                var e = ((ri * N3 + gi) * N3 + bi) * 3
                lut[unsafe_offset=e] = Float32(_clamp01(l + 1.25 * (o[0] - l)))
                lut[unsafe_offset=e + 1] = Float32(_clamp01(l + 1.25 * (o[1] - l)))
                lut[unsafe_offset=e + 2] = Float32(_clamp01(l + 1.25 * (o[2] - l)))


@always_inline
def _channels(px: SIMD[DType.uint16, W * 4]) -> Tuple[SIMD[DType.uint16, W], SIMD[DType.uint16, W], SIMD[DType.uint16, W], SIMD[DType.uint16, W]]:
    """Eight interleaved RGBA pixels as R, G, B, A vectors."""
    var rb_ga = px.deinterleave()
    var r_b = rb_ga[0].deinterleave()
    var g_a = rb_ga[1].deinterleave()
    return (r_b[0], g_a[0], r_b[1], g_a[1])


@always_inline
def _pixels(r: SIMD[DType.uint16, W], g: SIMD[DType.uint16, W], b: SIMD[DType.uint16, W], a: SIMD[DType.uint16, W]) -> SIMD[DType.uint16, W * 4]:
    return r.interleave(b).interleave(g.interleave(a))


@always_inline
def _encode(enc_table: F32Ptr, v: V) -> SIMD[DType.uint16, W]:
    """The output curve by its table, linearly interpolated, then rounded: v is in [0, 1]."""
    var t = v * Float32(ENC_N)
    var i = min(t.cast[DType.int32](), I(ENC_N - 1))
    var f = t - i.cast[DType.float32]()
    var lo = enc_table.unsafe_gather(i)
    var hi = enc_table.unsafe_gather(i + 1)
    return to16(f.fma(hi - lo, lo))


struct _ColourRows(Work):
    var src: U16Ptr
    var dst: U16Ptr
    var size: Int
    var lin_table: F32Ptr
    var enc_table: F32Ptr

    def __init__(out self, src: U16Ptr, dst: U16Ptr, size: Int, lin_table: F32Ptr, enc_table: F32Ptr):
        self.src = src
        self.dst = dst
        self.size = size
        self.lin_table = lin_table
        self.enc_table = enc_table

    def run(self, item: Int, worker: Int):
        var row = item * self.size * 4
        var lt = self.lin_table
        for x in range(0, self.size * 4, W * 4):
            var c = _channels(self.src.unsafe_load[width = W * 4](row + x))
            var l0 = lt.unsafe_gather(c[0].cast[DType.int32]())
            var l1 = lt.unsafe_gather(c[1].cast[DType.int32]())
            var l2 = lt.unsafe_gather(c[2].cast[DType.int32]())
            var o0 = (l0 * M00 + l1 * M01 + l2 * M02).clamp(0, 1)
            var o1 = (l0 * M10 + l1 * M11 + l2 * M12).clamp(0, 1)
            var o2 = (l0 * M20 + l1 * M21 + l2 * M22).clamp(0, 1)
            var e0 = _encode(self.enc_table, o0)
            var e1 = _encode(self.enc_table, o1)
            var e2 = _encode(self.enc_table, o2)
            self.dst.unsafe_store(row + x, _pixels(e0, e1, e2, c[3]))


def colour(src: U16Ptr, dst: U16Ptr, size: Int, lin_table: F32Ptr, enc_table: F32Ptr, threads: Int):
    """The colour transform of `src` (RGBA16, row-major) into `dst`, with the tables of `colour_tables`."""
    parallel_for(size, threads, _ColourRows(src, dst, size, lin_table, enc_table))


comptime DR = N3 * N3 * 3  # a step in r, in the LUT's floats
comptime DG = N3 * 3
comptime DB = 3


struct _LutRows(Work):
    var src: U16Ptr
    var dst: U16Ptr
    var size: Int
    var lut: F32Ptr

    def __init__(out self, src: U16Ptr, dst: U16Ptr, size: Int, lut: F32Ptr):
        self.src = src
        self.dst = dst
        self.size = size
        self.lut = lut

    def run(self, item: Int, worker: Int):
        var row = item * self.size * 4
        for x in range(0, self.size * 4, W * 4):
            var c = _channels(self.src.unsafe_load[width = W * 4](row + x))
            var vr = c[0].cast[DType.float32]() / 65535 * 32
            var vg = c[1].cast[DType.float32]() / 65535 * 32
            var vb = c[2].cast[DType.float32]() / 65535 * 32
            var ir = min(floor(vr), V(31))
            var ig = min(floor(vg), V(31))
            var ib = min(floor(vb), V(31))
            var fr = vr - ir
            var fg = vg - ig
            var fb = vb - ib
            var base = ((ir.cast[DType.int32]() * N3 + ig.cast[DType.int32]()) * N3 + ib.cast[DType.int32]()) * 3
            # The reference's six cases (ties to the later branches), as per-lane selects:
            # the second and third corners (as offsets from the first) and the three weights.
            var rg = fr.gt(fg)
            var gb = fg.gt(fb)
            var rb = fr.gt(fb)
            var bg = fb.gt(fg)
            var br = fb.gt(fr)
            var rgt = gb | rb
            var nbx = bg | br
            var d1 = rg.select(rgt.select(I(DR), I(DB)), bg.select(I(DB), I(DG)))
            var d2 = rg.select(gb.select(I(DR + DG), I(DR + DB)), nbx.select(I(DG + DB), I(DR + DG)))
            var w1 = rg.select(rgt.select(fr, fb), bg.select(fb, fg))
            var w2 = rg.select(gb.select(fg, rb.select(fb, fr)), bg.select(fg, br.select(fb, fr)))
            var w3 = rg.select(gb.select(fb, fg), nbx.select(fr, fb))
            var e0 = _tetra[0](self.lut, base, d1, d2, w1, w2, w3)
            var e1 = _tetra[1](self.lut, base, d1, d2, w1, w2, w3)
            var e2 = _tetra[2](self.lut, base, d1, d2, w1, w2, w3)
            self.dst.unsafe_store(row + x, _pixels(e0, e1, e2, c[3]))


@always_inline
def _tetra[ch: Int](lut: F32Ptr, base: I, d1: I, d2: I, w1: V, w2: V, w3: V) -> SIMD[DType.uint16, W]:
    """Channel `ch` interpolated in the chosen tetrahedron, rounded."""
    var c000 = lut.unsafe_gather(base + I(ch))
    var c1 = lut.unsafe_gather(base + d1 + I(ch))
    var c2 = lut.unsafe_gather(base + d2 + I(ch))
    var c111 = lut.unsafe_gather(base + I(DR + DG + DB + ch))
    return to16(c000 + w1 * (c1 - c000) + w2 * (c2 - c1) + w3 * (c111 - c2))


def colour_lut(src: U16Ptr, dst: U16Ptr, size: Int, lut: F32Ptr, threads: Int):
    """`src` through the LUT of `build_lut`, tetrahedrally, into `dst`."""
    parallel_for(size, threads, _LutRows(src, dst, size, lut))
