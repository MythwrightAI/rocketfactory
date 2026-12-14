#!/bin/sh
# The preliminary's measures for composite and blur: native at 8192 and 4096, WebAssembly at 4096.
R=$(cd "$(dirname "$0")/../.." && pwd)
B="python3 $R/trials/bench/bench.py"
for lang in rust cpp mojo; do
  THREADS=16 $R/trials/check/check.sh $lang 8192 composite blur >> $R/trials/results/checks.jsonl
  $B --lang $lang --kernels composite,blur --size 8192 --threads 1,16 --notes "second pass"
  $B --lang $lang --kernels composite,blur --size 4096 --threads 1,8,16 --notes "native at the WebAssembly size"
done
for lang in rust cpp; do
  WASM=1 THREADS=8 $R/trials/check/check.sh $lang 4096 composite blur >> $R/trials/results/checks.jsonl
  $B --lang $lang --kernels composite,blur --size 4096 --threads 1,8,16 --target wasm
done
