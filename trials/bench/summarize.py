"""Prints the measured runs as Markdown tables: for each kernel, target, size and thread count, each language's
median (of five timed runs), and when it was measured more than once, the median of the passes with their range.

  summarize.py [--since YYYYmmdd-HHMMSS] [--variant x86-64-v3]
"""
import json, os, statistics, sys
from collections import defaultdict

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))  # the repository
since = sys.argv[sys.argv.index("--since") + 1] if "--since" in sys.argv else ""
variant = sys.argv[sys.argv.index("--variant") + 1] if "--variant" in sys.argv else "x86-64-v3"
LANGS = ["rust", "cpp", "mojo"]
runs = defaultdict(list)
peak = {}
for line in open(f"{ROOT}/trials/results/runs.jsonl"):
    r = json.loads(line)
    if r["when"] < since or r.get("variant", "x86-64-v3") != variant or r["median_ms"] is None or r["exit"] != 0:
        continue
    key = (r["kernel"], r["target"], r["size"], r["threads"])
    runs[(key, r["language"])].append(r["median_ms"])
    if r.get("peak_mb"):
        peak[(key, r["language"])] = r["peak_mb"]

def cell(v):
    if not v:
        return "—"
    m = statistics.median(v)
    return f"{m:.0f}" if len(v) == 1 else f"{m:.0f} ({min(v):.0f}–{max(v):.0f}, {len(v)}×)"

keys = sorted({k for k, _ in runs}, key=lambda k: (k[1], k[0], -k[2], k[3]))
print("| kernel | target | size | threads | Rust ms | C++ ms | Mojo ms | fastest |")
print("|---|---|---|---|---|---|---|---|")
for k in keys:
    meds = {l: statistics.median(runs[(k, l)]) for l in LANGS if runs.get((k, l))}
    best = min(meds, key=meds.get) if meds else ""
    rel = ", ".join(f"{l} {meds[l] / meds[best]:.2f}×" for l in LANGS if l in meds and l != best)
    print(f"| {k[0]} | {k[1]} | {k[2]} | {k[3]} | {cell(runs.get((k, 'rust')))} | {cell(runs.get((k, 'cpp')))} | {cell(runs.get((k, 'mojo')))} | {best}{' (' + rel + ')' if rel else ''} |")
print()
print("| kernel | target | size | Rust peak MB | C++ peak MB | Mojo peak MB |")
print("|---|---|---|---|---|---|")
for k in sorted({(k[0], k[1], k[2]) for (k, _) in peak}):
    vals = [max([v for (kk, l), v in peak.items() if kk[:3] == k and l == lang], default=None) for lang in LANGS]
    print(f"| {k[0]} | {k[1]} | {k[2]} | " + " | ".join("—" if v is None else str(v) for v in vals) + " |")
