#!/bin/sh
# Checks one language's kernels against the reference's golden outputs, value by value.
#   check.sh <lang> <size> [kernel...]       WASM=1 checks run-wasm instead of run, WINDOWS=1 run-windows (on the
#                                            Windows host); THREADS=n (default 8)
# Prints one JSON line a kernel and exits non-zero when any is outside its tolerance.
R=/home/you/mw-2/rocketfactory
lang=$1; size=$2; shift 2
[ $# -eq 0 ] && set -- composite blur colour colour-lut path
runner=$R/trials/$lang/run; [ "${WASM:-0}" = 1 ] && runner=$R/trials/$lang/run-wasm
[ "${WINDOWS:-0}" = 1 ] && { runner=$R/trials/$lang/run-windows; TARGET=windows; }
[ -x "$runner" ] || { echo "{\"lang\":\"$lang\",\"ok\":false,\"error\":\"no $runner\"}"; exit 1; }
[ -x $R/target/bin/compare ] || gcc -O2 -o $R/target/bin/compare $R/trials/check/compare.c
[ -f $R/target/golden/scene-$size.bin ] || { [ -x $R/target/bin/ref ] || gcc -O2 -std=c11 -D_DEFAULT_SOURCE -o $R/target/bin/ref $R/trials/reference/ref.c -lm; $R/target/make-golden.sh $size; }
out=$R/target/out/$lang; mkdir -p $out
failed=0
for k in "$@"; do
  case $k in composite|composite-rows) tol=8 ;; blur) tol=2 ;; colour|colour-lut) tol=4 ;; path) tol=64 ;; *) echo "unknown kernel $k"; exit 2 ;; esac
  f=$out/$k-$size$( [ "${WASM:-0}" = 1 ] && echo -wasm )$( [ "${WINDOWS:-0}" = 1 ] && echo -windows ).raw; rm -f "$f"
  line=$("$runner" $k --size $size --threads ${THREADS:-8} --out "$f" --scene $R/target/golden/scene-$size.bin 2>&1 | tail -1)
  verdict=$($R/target/bin/compare "$f" $R/target/golden/${k%-rows}-$size.raw $tol) || failed=1
  echo "{\"lang\":\"$lang\",\"kernel\":\"$k\",\"size\":$size,\"wasm\":${WASM:-0},\"target\":\"${TARGET:-$( [ "${WASM:-0}" = 1 ] && echo wasm || echo linux)}\",\"commit\":\"$(git -C $R rev-parse --short HEAD)\",\"when\":\"$(date +%Y%m%d-%H%M%S)\",\"compare\":$verdict,\"run\":$( echo "$line" | grep -q '^{' && echo "$line" || echo "\"$(echo "$line" | tr -d '"\\' | cut -c1-200)\"" )}"
done
exit $failed
