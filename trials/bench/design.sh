#!/bin/sh
# Item 4 of the trial: the composite's design apart from its language. Run inside half.sh.
#   Rust's own design (composite: a whole tile of f32) against the C++ trial's (composite-rows: a row at a time through
#   every layer), each in three builds of the same source: as written (x86-64-v3), with every kernel's rounding to
#   16 bits vectorised (x86-64-v3-round, the vector-round feature) and with that and the rows' deinterleave written in
#   std::simd (x86-64-v3-simd, unstable); every other kernel in the first two builds, to see what the rounding costs
#   each; C++'s composite beside them; WebAssembly and Windows for both designs.
R=$(cd "$(dirname "$0")/../.." && pwd)
B="python3 $R/trials/bench/bench.py"
note=${1:-design}
echo "# design '$note' began $(date +%H:%M:%S), load $(cut -d' ' -f1-3 /proc/loadavg)"
for round in 1 2; do
  for v in x86-64-v3 x86-64-v3-round x86-64-v3-simd; do
    CPU=$v $B --lang rust --kernels composite,composite-rows --size 8192 --threads 1,16 --variant $v --notes "$note"
  done
  $B --lang cpp --kernels composite --size 8192 --threads 1,16 --notes "$note"
done
CPU=x86-64-v3-round $B --lang rust --kernels blur,colour,colour-lut,path --size 8192 --threads 1,16 --variant x86-64-v3-round --notes "$note"
$B --lang rust --kernels composite-rows --size 4096 --threads 1,8 --target wasm --notes "$note"
# Windows only when asked (WINDOWS=1): a program run on the Windows host can show a console window there.
if [ "${WINDOWS:-0}" = 1 ]; then
  $B --lang rust --kernels composite,composite-rows --size 8192 --threads 1,8,16,24,32 --target windows --notes "$note"
  $B --lang cpp --kernels composite --size 8192 --threads 8,24 --target windows --notes "$note"
fi
echo "# design '$note' ended $(date +%H:%M:%S), load $(cut -d' ' -f1-3 /proc/loadavg)"
