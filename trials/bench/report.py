"""Prints the full trial's tables as Markdown, from trials/results/*.jsonl, for docs/trials-results.md.

  report.py --since YYYYmmdd-HHMMSS [--passes "pass 2,pass 3"]

Speed: for each kernel, target and thread count, each language's median over the passes named (each pass's figure is
itself the median of five runs), with the range across passes and the load each pass saw.
"""
import json, os, statistics, sys
from collections import defaultdict

ROOT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "results")  # trials/results
arg = lambda name, default: sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default
since = arg("--since", "")
passes = [p.strip() for p in arg("--passes", "").split(",") if p.strip()]
LANGS = ["rust", "cpp", "mojo"]
NAMES = {"rust": "Rust", "cpp": "C++", "mojo": "Mojo"}


def rows(name):
    return [json.loads(l) for l in open(f"{ROOT}/{name}") if l.strip().startswith("{")]


runs = [r for r in rows("runs.jsonl") if r["when"] >= since and r["exit"] == 0 and r["median_ms"] is not None
        and (not passes or r.get("notes") in passes)]


def table(target, variant="x86-64-v3", kernels=("composite", "blur", "colour", "colour-lut", "path")):
    cells = defaultdict(list)
    loads = []
    for r in runs:
        if r["target"] != target or r.get("variant", "x86-64-v3") != variant or r["kernel"] not in kernels:
            continue
        cells[(r["kernel"], r["size"], r["threads"], r["language"])].append(r["median_ms"])
        loads.append(r["load"])
    keys = sorted({k[:3] for k in cells}, key=lambda k: (kernels.index(k[0]), k[2]))
    langs = [l for l in LANGS if any(k[3] == l for k in cells)]
    print(f"| kernel | size | threads | " + " | ".join(NAMES[l] for l in langs) + " | fastest |")
    print("|---|---|---|" + "---|" * len(langs) + "---|")
    for k in keys:
        meds = {l: statistics.median(cells[k + (l,)]) for l in langs if cells.get(k + (l,))}
        best = min(meds, key=meds.get)
        out = []
        for l in langs:
            v = cells.get(k + (l,))
            if not v:
                out.append("—")
                continue
            m = statistics.median(v)
            cell = f"{m:.0f}" if len(v) == 1 else f"{m:.0f} ({min(v):.0f}–{max(v):.0f})"
            out.append(f"**{cell}**" if l == best else cell)
        rel = ", ".join(f"{NAMES[l]} {meds[l] / meds[best]:.2f}×" for l in langs if l in meds and l != best)
        print(f"| {k[0]} | {k[1]} | {k[2]} | " + " | ".join(out) + f" | {NAMES[best]} ({rel}) |")
    if loads:
        print(f"\nLoad (one-minute average) when these ran: {min(loads):.1f} to {max(loads):.1f}.")


def peaks():
    p = defaultdict(dict)
    for r in runs:
        if r.get("peak_mb") and r["target"] in ("linux", "wasm") and r.get("variant", "x86-64-v3") == "x86-64-v3":
            key = (r["kernel"], r["target"], r["size"])
            p[key][r["language"]] = max(p[key].get(r["language"], 0), r["peak_mb"])
    print("| kernel | target | size | Rust | C++ | Mojo |")
    print("|---|---|---|---|---|---|")
    for k in sorted(p):
        print(f"| {k[0]} | {k[1]} | {k[2]} | " + " | ".join(str(p[k].get(l, "—")) for l in LANGS) + " |")


def design():
    cells = defaultdict(list)
    for r in runs:
        if r["kernel"] in ("composite", "composite-rows") and r["target"] == "linux" and r["size"] == 8192:
            cells[(r["language"], r["kernel"], r.get("variant", "x86-64-v3"), r["threads"])].append(r["median_ms"])
    print("| build | design | 1 thread | 16 threads |")
    print("|---|---|---|---|")
    order = [("rust", "composite", "x86-64-v3"), ("rust", "composite-rows", "x86-64-v3"),
             ("rust", "composite", "x86-64-v3-round"), ("rust", "composite-rows", "x86-64-v3-round"),
             ("rust", "composite", "x86-64-v3-simd"), ("rust", "composite-rows", "x86-64-v3-simd"),
             ("cpp", "composite", "x86-64-v3")]
    for lang, k, v in order:
        c = [cells.get((lang, k, v, t)) for t in (1, 16)]
        fmt = lambda x: "—" if not x else (f"{statistics.median(x):.0f}" + (f" ({min(x):.0f}–{max(x):.0f}, {len(x)}×)" if len(x) > 1 else ""))
        print(f"| {NAMES[lang]} {v} | {'rows' if k.endswith('rows') or lang == 'cpp' else 'whole tile'} | {fmt(c[0])} | {fmt(c[1])} |")


print("## Linux, native\n")
table("linux")
print("\n## WebAssembly\n")
table("wasm")
print("\n## Windows\n")
table("windows")
print("\n## Peak memory (MB)\n")
peaks()
print("\n## Design against language: the composite at 8192 on Linux (ms)\n")
design()
print("\n## Vector rounding in every Rust kernel, Linux 8192 (ms)\n")
cells = defaultdict(list)
for r in runs:
    if r["language"] == "rust" and r["target"] == "linux" and r["size"] == 8192:
        cells[(r["kernel"], r["threads"], r.get("variant", "x86-64-v3"))].append(r["median_ms"])
print("| kernel | threads | as written | vector-round | change |")
print("|---|---|---|---|---|")
for k in ("composite", "blur", "colour", "colour-lut", "path"):
    for t in (1, 16):
        a, b = cells.get((k, t, "x86-64-v3")), cells.get((k, t, "x86-64-v3-round"))
        if a and b:
            ma, mb = statistics.median(a), statistics.median(b)
            print(f"| {k} | {t} | {ma:.0f} ({len(a)}×) | {mb:.0f} ({len(b)}×) | {(mb / ma - 1) * 100:+.0f}% |")
