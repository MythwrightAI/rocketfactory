"""Writes a raw RGBA16 output as an 8-bit PNG, scaled down, for looking at: topng.py IN SIZE OUT [STEP]."""
import struct, sys, zlib

src, size, dst = sys.argv[1], int(sys.argv[2]), sys.argv[3]
step = int(sys.argv[4]) if len(sys.argv) > 4 else max(1, size // 1024)
row_bytes = size * 8
rows = []
with open(src, "rb") as f:
    for y in range(0, size, step):
        f.seek(y * row_bytes)
        r = f.read(row_bytes)
        out = bytearray([0])
        for x in range(0, size, step):
            p = x * 8
            out += bytes((r[p + 1], r[p + 3], r[p + 5], r[p + 7]))
        rows.append(bytes(out))
w = len(range(0, size, step))
def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, len(rows), 8, 6, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(b"".join(rows), 6)) + chunk(b"IEND", b"")
open(dst, "wb").write(png)
