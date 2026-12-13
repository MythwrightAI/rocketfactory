"""The numbers every kernel shares: the hash, the test image, rounding to 16 bits."""

from std.ffi import external_call
from std.math import floor

from .pool import Work, parallel_for


comptime U16Ptr = Pointer[UInt16, MutUntrackedOrigin]
comptime F32Ptr = Pointer[Float32, MutUntrackedOrigin]


@always_inline
def hash32(v: UInt32) -> UInt32:
    var x = v
    x ^= x >> 16
    x *= 0x7FEB352D
    x ^= x >> 15
    x *= 0x846CA68B
    x ^= x >> 16
    return x


@always_inline
def hash2(a: UInt32, b: UInt32) -> UInt32:
    """`H(a, b)` of the brief."""
    return hash32(a * 16 + b)


@always_inline
def to16[w: SIMDLength, //](v: SIMD[DType.float32, w]) -> SIMD[DType.uint16, w]:
    """`floor(clamp(v, 0, 1) * 65535 + 0.5)`."""
    return floor(v.clamp(0, 1).fma(65535, 0.5)).cast[DType.uint16]()


struct _TestRows(Work):
    var img: U16Ptr
    var size: Int

    def __init__(out self, img: U16Ptr, size: Int):
        self.img = img
        self.size = size

    def run(self, item: Int, worker: Int):
        var s = self.size
        var y = item
        var row = self.img.unsafe_offset(y * s * 4)
        var g = UInt16((UInt64(y) * 65535) // UInt64(s - 1))
        for x in range(s):
            var o = row.unsafe_offset(x * 4)
            o[unsafe_offset=0] = UInt16((UInt64(x) * 65535) // UInt64(s - 1))
            o[unsafe_offset=1] = g
            o[unsafe_offset=2] = UInt16(hash32(UInt32(y * s + x)) & 0xFFFF)
            o[unsafe_offset=3] = 65535 if ((x // 64) + (y // 64)) % 2 == 0 else 32768


def make_test_image(img: U16Ptr, size: Int, threads: Int):
    """The brief's test image, straight RGBA16, row-major, into `img` (size * size * 4 values)."""
    parallel_for(size, threads, _TestRows(img, size))


struct _Zero(Work):
    var img: U16Ptr
    var chunk: Int
    var values: Int

    def __init__(out self, img: U16Ptr, chunk: Int, values: Int):
        self.img = img
        self.chunk = chunk
        self.values = values

    def run(self, item: Int, worker: Int):
        var start = item * self.chunk
        var n = min(self.chunk, self.values - start)
        _ = external_call["memset", Int](self.img.unsafe_offset(start), Int(0), n * 2)


def touch(img: U16Ptr, values: Int, threads: Int):
    """Zeroes `img` so its pages are mapped before a kernel is timed (the brief allows it of the output)."""
    comptime chunk = 1 << 20
    parallel_for((values + chunk - 1) // chunk, threads, _Zero(img, chunk, values))
