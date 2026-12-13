"""The kernels as a C library: `mojo build --emit shared-lib` makes librocket.so from this file.

The kernels need nothing of the Mojo runtime (their threads are their own), so a
host program that never started it may call them.
"""

from std.memory.alloc import unsafe_alloc

from rocket.common import U16Ptr
from rocket.blur import blur, blur_weights, TAPS


@export("rocket_blur")
def rocket_blur(src: U16Ptr, dst: U16Ptr, size: Int, threads: Int) abi("C") -> Int32:
    """Blurs `src` (RGBA16, row-major, size x size) into `dst` on `threads` threads.
    Returns 0, or -1 when the size is not a multiple of 256."""
    if size < 256 or size % 256 != 0 or threads < 1:
        return -1
    var weights = unsafe_alloc[Float32](TAPS)
    blur_weights(weights)
    blur(src, dst, size, weights, threads)
    weights.unsafe_free()
    return 0
