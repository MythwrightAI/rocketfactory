#!/bin/sh
# One whole timing pass of the trial: every kernel, every language, every target it reaches, each checked against the
# reference first. Run it inside half.sh, so each pass has the same processors and cap:
#   trials/bench/half.sh trials/bench/pass.sh "<note>"          KERNELS="colour path" limits it; CHECK=0 skips checks
# Native at 8192 on 1 and 16 threads; WebAssembly at 4096 on 1 and 8 (Rust and C++); Windows at 8192 on 1, 16 and 32
# (Rust and C++; the Windows host's own processors, not held by half.sh), only with WINDOWS=1. The load is noted beside every run.
R=$(cd "$(dirname "$0")/../.." && pwd)
B="python3 $R/trials/bench/bench.py"
K=${KERNELS:-composite blur colour colour-lut path}
KC=$(echo $K | tr ' ' ,)
note=${1:-pass}
echo "# pass '$note' began $(date +%H:%M:%S), load $(cut -d' ' -f1-3 /proc/loadavg)"
if [ "${CHECK:-1}" = 1 ]; then
  for lang in rust cpp mojo; do THREADS=16 $R/trials/check/check.sh $lang 8192 $K >> $R/trials/results/checks.jsonl; done
  for lang in rust cpp; do
    WASM=1 THREADS=8 $R/trials/check/check.sh $lang 4096 $K >> $R/trials/results/checks.jsonl
    [ "${WINDOWS:-0}" = 1 ] && WINDOWS=1 THREADS=16 $R/trials/check/check.sh $lang 1024 $K >> $R/trials/results/checks.jsonl
  done
fi
for lang in rust cpp mojo; do $B --lang $lang --kernels $KC --size 8192 --threads 1,16 --notes "$note"; done
for lang in rust cpp; do $B --lang $lang --kernels $KC --size 4096 --threads 1,8 --target wasm --notes "$note"; done
# Windows only when asked (WINDOWS=1): a program run on the Windows host can show a console window there.
[ "${WINDOWS:-0}" = 1 ] && for lang in rust cpp; do $B --lang $lang --kernels $KC --size 8192 --threads 1,16,32 --target windows --notes "$note"; done
echo "# pass '$note' ended $(date +%H:%M:%S), load $(cut -d' ' -f1-3 /proc/loadavg)"
