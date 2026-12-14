"""rocketfactory-16: the comparison page, from what `cargo run --release --offline` wrote to out/.

Each way's canvas values become a PNG tagged with the display-p3 canvas's own profile (made by the colour crate), so a
colour-managed browser shows them as the canvas would; each error map is an untagged sRGB PNG. All of it goes into
one self-contained page, out/display-range.html. Run from this folder: `python3 page.py`.
"""

import base64
import json
import struct
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent / "out"
WIDTH, HEIGHT = 480, 240
WAYS = ["clip", "reach", "two", "compress"]
IMAGES = {
    "sweep": "Every hue (left to right) from white to Rec.2020's edge (top to bottom), at 0.85 of full value",
    "exposure": "Eight colours from 4 stops under to 4 over (left to right): grey, skin, sky, orange, foliage, "
    "red, a P3 red, cyan",
}
CAPTIONS = {
    "clip": "<b>Clip</b> (today): the working value held to 0..1, then the 33³ table",
    "reach": "<b>Reach</b> (recommended): one table over the box holding the working cube and the canvas's gamut; "
    "what the canvas cannot show is clipped there",
    "two": "<b>Two tables</b>: today's for 0..1, a second over the box for the rest",
    "compress": "<b>Compress</b>: a highlight shoulder and ACES-style gamut compression, as a view transform",
}


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


def png(rgb8, icc=None):
    rows = b"".join(b"\x00" + rgb8[y * WIDTH * 3 : (y + 1) * WIDTH * 3] for y in range(HEIGHT))
    out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0))
    if icc is not None:
        out += chunk(b"iCCP", b"display-p3 canvas\x00\x00" + zlib.compress(icc, 9))
    out += chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    return out


def to8(raw16):
    return bytes(round(struct.unpack_from(">H", raw16, i)[0] / 257) for i in range(0, len(raw16), 2))


def uri(data):
    return "data:image/png;base64," + base64.b64encode(data).decode()


def regions_png(regions):
    shade = {0: (210, 210, 210), 1: (130, 130, 130), 2: (40, 40, 40)}
    return png(b"".join(bytes(shade[r]) for r in regions))


def main():
    metrics = json.loads((OUT / "metrics.json").read_text())
    icc = (OUT / "canvas.icc").read_bytes()
    parts = []
    for name, caption in IMAGES.items():
        regions = (OUT / f"{name}-regions.u8").read_bytes()
        m = metrics["images"][name]
        parts.append(f"<h2>{name}</h2><p>{caption}. {m['pixels']:,} pixels: {m['in_srgb']:,} inside sRGB, "
                     f"{m['in_canvas'] - m['in_srgb']:,} that only the P3 canvas can show, "
                     f"{m['pixels'] - m['in_canvas']:,} beyond it.</p>")
        parts.append(f"<figure><img src='{uri(regions_png(regions))}'><figcaption>Where each pixel is: light inside "
                     "sRGB, mid grey inside P3 only, dark beyond the canvas</figcaption></figure>")
        parts.append("<table><tr><th></th><th>On the canvas (display-p3)</th><th>Error map</th><th>Numbers</th></tr>")
        for way in WAYS:
            shown = to8((OUT / f"{name}-{way}.rgb16").read_bytes())
            error = (OUT / f"{name}-{way}-error.rgb8").read_bytes()
            w = m["ways"][way]
            numbers = (
                f"P3 beyond sRGB: ΔE &gt; 1 on {w['p3_beyond_srgb']['over_one']:,} of {w['p3_beyond_srgb']['count']:,}, "
                f"worst {w['p3_beyond_srgb']['worst']:.2f}<br>All the canvas can show: ΔE &gt; 1 on "
                f"{w['in_canvas']['over_one']:,}, worst {w['in_canvas']['worst']:.2f}, mean {w['in_canvas']['mean']:.3f}"
                f"<br>Beyond the canvas: mean hue shift {w['beyond_canvas']['mean_hue_shift']:.1f}°, "
                f"mean ΔE {w['beyond_canvas']['mean']:.1f}"
            )
            parts.append(f"<tr><td>{CAPTIONS[way]}</td><td><img src='{uri(png(shown, icc))}'></td>"
                         f"<td><img src='{uri(png(error))}'></td><td class=n>{numbers}</td></tr>")
        parts.append("</table>")
    precision = metrics["precision"]
    rows = "".join(
        f"<tr><td>{k}</td><td>{v['cube']['stats']['worst']:.3f}</td><td>{v['cube']['stats']['mean']:.4f}</td>"
        f"<td>{v['canvas_gamut']['stats']['worst']:.3f}</td><td>{v['canvas_gamut']['stats']['mean']:.4f}</td></tr>"
        for k, v in precision.items()
    )
    page = f"""<!doctype html><meta charset=utf-8><title>rocketfactory-16: working colours outside 0..1 on the
display-p3 canvas</title>
<style>body{{font:14px system-ui,sans-serif;margin:24px;max-width:1500px;background:#fff;color:#111}}
img{{width:480px;height:240px;image-rendering:pixelated;display:block}}td{{vertical-align:top;padding:6px}}
td:first-child{{width:220px}}.n{{font-size:13px;width:300px}}th{{text-align:left}}
table.p td{{padding:2px 12px;text-align:right}}</style>
<h1>Working colours outside 0..1 on the display-p3 canvas</h1>
<p>The default working space is linear sRGB, so a colour only P3 can show has a channel below 0 there, and the
canvas's gamut spans r {metrics['domain']['lo'][0]:.3f}..{metrics['domain']['hi'][0]:.3f},
g {metrics['domain']['lo'][1]:.3f}..{metrics['domain']['hi'][1]:.3f},
b {metrics['domain']['lo'][2]:.3f}..{metrics['domain']['hi'][2]:.3f}.
Each way below is computed on the CPU exactly as the GPU samples it; the images carry the canvas's own ICC profile,
so a colour-managed browser on a P3 display shows what the canvas would. <b>On an sRGB display the first three columns
look alike</b>: the browser clips P3 to sRGB itself. The error maps show the difference on any display: grey where
the canvas shows the colour within ΔE2000 1 of the true colour, red as it strays (full at 10), and for colours the
canvas cannot show at all, blue as the hue strays (full at 20°).</p>
{''.join(parts)}
<h2>Each table against the transform it samples</h2>
<p>ΔE2000 over 200,000 colours in the working cube and 200,000 in the canvas's gamut.</p>
<table class=p><tr><th>table</th><th>cube worst</th><th>cube mean</th><th>P3 worst</th><th>P3 mean</th></tr>{rows}
</table>"""
    (OUT / "display-range.html").write_text(page)
    for name in IMAGES:
        for way in WAYS:
            (OUT / f"{name}-{way}.png").write_bytes(png(to8((OUT / f"{name}-{way}.rgb16").read_bytes()), icc))
    print(OUT / "display-range.html", len(page))


if __name__ == "__main__":
    main()
