#!/bin/sh
# Phase A's native measures: composite and blur, each language, checked at 8192 then timed at 1 and 16 threads.
R=$(cd "$(dirname "$0")/../.." && pwd)
for lang in ${LANGS:-rust cpp mojo}; do
  THREADS=16 $R/trials/check/check.sh $lang 8192 ${KERNELS:-composite blur} >> $R/trials/results/checks.jsonl
  python3 $R/trials/bench/bench.py --lang $lang --kernels $(echo ${KERNELS:-composite blur} | tr ' ' ,) --size 8192 --threads 1,16
done
