"""Fills index.html's data from what the trial display-range wrote to its out/ folder (rocketfactory-16).

The trial, as kept: https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/display-range

Run from anywhere: `python3 make.py <the trial's out folder>`. It reads metrics.json, canvas.icc and, for each test
image and each way, the canvas values (`<image>-<way>.rgb16`) and the error map (`<image>-<way>-error.rgb8`). The
error map is decoded back into numbers, as the trial drew it (src/main.rs): grey is within ΔE2000 1, a red's green
channel says how far past 1 (full at 10), and a blue says how far a colour the canvas cannot show strays in hue (full
at 20°). So each number here is the trial's to within about 0.05 ΔE or 0.1°. Nothing is computed afresh.
"""

import base64
import json
import struct
import sys
import zlib
from pathlib import Path

WIDTH, HEIGHT = 480, 240
WAYS = ["clip", "reach", "two", "compress"]
IMAGES = ["sweep", "exposure"]
HERE = Path(__file__).resolve().parent


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


def paeth_rows(rgb8):
    """Each row filtered with PNG's Paeth predictor, which a smooth picture compresses far better under."""
    stride = WIDTH * 3
    out = bytearray()
    prev = bytes(stride)
    for y in range(HEIGHT):
        row = rgb8[y * stride : (y + 1) * stride]
        out.append(4)
        for i in range(stride):
            a = row[i - 3] if i >= 3 else 0
            b = prev[i]
            c = prev[i - 3] if i >= 3 else 0
            p = a + b - c
            pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
            pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
            out.append((row[i] - pred) & 0xFF)
        prev = row
    return bytes(out)


def png(rgb8, icc):
    out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0))
    out += chunk(b"iCCP", b"display-p3 canvas\x00\x00" + zlib.compress(icc, 9))
    out += chunk(b"IDAT", zlib.compress(paeth_rows(rgb8), 9)) + chunk(b"IEND", b"")
    return "data:image/png;base64," + base64.b64encode(out).decode()


def to8(raw16):
    return bytes(round(struct.unpack_from(">H", raw16, i)[0] / 257) for i in range(0, len(raw16), 2))


def decode_error(error, regions):
    """One byte a pixel: 0 within ΔE 1; else ΔE × 20 (to 200). Beyond the canvas: the hue's shift × 10 (to 200)."""
    out = bytearray(len(regions))
    for i, region in enumerate(regions):
        r, g, b = error[3 * i : 3 * i + 3]
        if region == 2:
            out[i] = min(200, round((b - 60) / 195 * 20 * 10))
        elif (r, g, b) == (200, 200, 200):
            out[i] = 0
        else:
            k = 1 - (g + 0.5) / 200
            out[i] = max(21, min(200, round((1 + 9 * k) * 20)))
    return bytes(out)


def main():
    out = Path(sys.argv[1])
    metrics = json.loads((out / "metrics.json").read_text())
    icc = (out / "canvas.icc").read_bytes()
    blob = bytearray()
    data = {"width": WIDTH, "height": HEIGHT, "domain": metrics["domain"], "precision": {}, "images": {}}
    for table, v in metrics["precision"].items():
        data["precision"][table] = {
            part: {"worst": v[part]["stats"]["worst"], "mean": v[part]["stats"]["mean"]} for part in v
        }
    for name in IMAGES:
        regions = (out / f"{name}-regions.u8").read_bytes()
        m = metrics["images"][name]
        entry = {"pixels": m["pixels"], "in_srgb": m["in_srgb"], "in_canvas": m["in_canvas"],
                 "regions": len(blob), "ways": {}}
        blob += regions
        for way in WAYS:
            error = decode_error((out / f"{name}-{way}-error.rgb8").read_bytes(), regions)
            entry["ways"][way] = {"metrics": m["ways"][way], "error": len(blob),
                                  "shown": png(to8((out / f"{name}-{way}.rgb16").read_bytes()), icc)}
            blob += error
        data["images"][name] = entry
    data["blob"] = base64.b64encode(zlib.compress(bytes(blob), 9)).decode()
    page = (HERE / "index.html").read_text()
    start, end = page.index("/*<data>*/"), page.index("/*</data>*/")
    page = page[: start + len("/*<data>*/")] + "const DATA = " + json.dumps(data, separators=(",", ":")) + ";" + page[end:]
    (HERE / "index.html").write_text(page)
    print("index.html", len(page))


if __name__ == "__main__":
    main()
