#!/bin/sh
# The trial re-run on rocketfactory's first production kernels (card rocketfactory-2): colour M1's transfer functions,
# its working-space conversion, its ICC transform and its ΔE2000, against the C++ trial, natively and in WebAssembly.
#   taskset -c 16-31 trials/bench/rerun-colour.sh "<note>"     PASSES=n (default 2); CHECK=0 skips the checks
# Run from any checkout: RF_ROOT is the checkout whose trials are run (this script's own by default), RF_GOLDEN the
# reference's outputs (RF_ROOT's target/golden by default; from a lane, the main checkout's). Every kernel is checked before anything is timed: the colour kernels
# against the reference, hdr and delta-e against their C++ twins' outputs, value for value. Then each pass times
# Rust native, C++ native, Rust WebAssembly and C++ WebAssembly in turn, so drift in the machine's load falls on
# both languages alike. Native at 8192 on 1 and 16 threads; WebAssembly at 4096 on 1 (the build with no threads).
set -e
here=$(cd "$(dirname "$0")/../.." && pwd)
export RF_ROOT=${RF_ROOT:-$here}
export RF_GOLDEN=${RF_GOLDEN:-$RF_ROOT/target/golden}
[ -f "$RF_GOLDEN/scene-8192.bin" ] || { echo "rerun-colour.sh: no reference outputs in $RF_GOLDEN; set RF_GOLDEN to the folder that holds them" >&2; exit 2; }
export RF_COMPARE=${RF_COMPARE:-$RF_ROOT/target/bin/compare}
B="python3 $RF_ROOT/trials/bench/bench.py"
RUST="colour,colour-lut,crate-colour,crate-icc,hdr,delta-e"
CPP="colour,colour-lut,hdr,delta-e"
note=${1:-rerun}
echo "# re-run '$note' began $(date +%H:%M:%S), load $(cut -d' ' -f1-3 /proc/loadavg), cpus $(nproc)"
if [ "${CHECK:-1}" = 1 ]; then
  export RF_TWINS=$RF_ROOT/target/twins
  mkdir -p "$RF_TWINS"
  for size in 8192 4096; do
    for k in hdr delta-e; do "$RF_ROOT/trials/cpp/run" $k --size $size --threads 16 --out "$RF_TWINS/$k-$size.raw" >/dev/null; done
  done
  checks=$RF_ROOT/trials/results/checks.jsonl
  THREADS=16 sh "$RF_ROOT/trials/check/check.sh" rust 8192 $(echo $RUST | tr , ' ') >> "$checks"
  THREADS=16 sh "$RF_ROOT/trials/check/check.sh" cpp 8192 colour colour-lut >> "$checks"
  WASM=1 THREADS=1 sh "$RF_ROOT/trials/check/check.sh" rust 4096 $(echo $RUST | tr , ' ') >> "$checks"
  WASM=1 THREADS=1 sh "$RF_ROOT/trials/check/check.sh" cpp 4096 $(echo $CPP | tr , ' ') >> "$checks"
  tail -n 16 "$checks" | jq -c '{lang, kernel, size, target, ok: .compare.ok, max_diff: .compare.max_diff, tolerance: .compare.tolerance}'
  rm -rf "$RF_ROOT/target/out" "$RF_TWINS"
fi
pass=1
while [ $pass -le "${PASSES:-2}" ]; do
  $B --lang rust --kernels $RUST --size 8192 --threads 1,16 --notes "$note, pass $pass"
  $B --lang cpp --kernels $CPP --size 8192 --threads 1,16 --notes "$note, pass $pass"
  $B --lang rust --kernels $RUST --size 4096 --threads 1 --target wasm --notes "$note, pass $pass"
  $B --lang cpp --kernels $CPP --size 4096 --threads 1 --target wasm --notes "$note, pass $pass"
  pass=$((pass + 1))
done
echo "# re-run '$note' ended $(date +%H:%M:%S), load $(cut -d' ' -f1-3 /proc/loadavg)"
