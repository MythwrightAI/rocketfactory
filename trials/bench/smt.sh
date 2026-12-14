#!/bin/sh
# Why Rust's whole-tile composite stops scaling where two threads share a core: each thread keeps a tile of f32 (1 MB)
# against a core's 1 MB second-level cache; the row design keeps 4 KB. Eight threads on eight cores (one hardware
# thread each) against eight threads on four cores (both hardware threads), each design and C++'s. Run inside half.sh.
R=$(cd "$(dirname "$0")/../.." && pwd)
for round in 1 2; do
  for cpus in 16,18,20,22,24,26,28,30 16-23; do
    for k in rust:composite rust:composite-rows cpp:composite; do
      taskset -c $cpus $R/trials/${k%%:*}/run ${k#*:} --size 8192 --threads 8 --reps 5 | python3 -c 'import sys,json,statistics as s; v=[json.loads(l)["ms"] for l in sys.stdin]; print(json.dumps({"what": sys.argv[1], "cpus": sys.argv[2], "median_ms": round(s.median(v), 1), "reps_ms": [round(x) for x in v], "load": float(open("/proc/loadavg").read().split()[0])}), flush=True)' $k $cpus
    done
  done
done
