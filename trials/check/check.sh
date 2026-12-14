#!/bin/sh
# Checks one language's kernels against the reference's golden outputs, value by value.
#   check.sh <lang> <size> [kernel...]       WASM=1 checks run-wasm instead of run, WINDOWS=1 run-windows (on the
#                                            Windows host); THREADS=n (default 8)
# Prints one JSON line a kernel and exits non-zero when any is outside its tolerance.
# RF_ROOT checks the trials of another checkout (a lane), its outputs under its own target/; RF_GOLDEN is where the
# reference's outputs are (RF_ROOT's target/golden by default; from a lane, the main checkout's), and RF_COMPARE the
# comparer. RF_ROOT is this script's own checkout by default.
R=${RF_ROOT:-$(cd "$(dirname "$0")/../.." && pwd)}
GD=${RF_GOLDEN:-$R/target/golden}
CMP=${RF_COMPARE:-$R/target/bin/compare}
lang=$1; size=$2; shift 2
[ $# -eq 0 ] && set -- composite blur colour colour-lut path
runner=$R/trials/$lang/run; [ "${WASM:-0}" = 1 ] && runner=$R/trials/$lang/run-wasm
[ "${WINDOWS:-0}" = 1 ] && { runner=$R/trials/$lang/run-windows; TARGET=windows; }
[ -x "$runner" ] || { echo "{\"lang\":\"$lang\",\"ok\":false,\"error\":\"no $runner\"}"; exit 1; }
[ -x "$CMP" ] || { mkdir -p "$(dirname "$CMP")"; gcc -O2 -o "$CMP" $R/trials/check/compare.c; }
[ -f $GD/scene-$size.bin ] || [ -x $R/target/make-golden.sh ] ||
  { echo "check.sh: no reference outputs in $GD, and no $R/target/make-golden.sh to make them; set RF_GOLDEN to the folder that holds them" >&2; exit 2; }
[ -f $GD/scene-$size.bin ] || { [ -x $R/target/bin/ref ] || gcc -O2 -std=c11 -D_DEFAULT_SOURCE -o $R/target/bin/ref $R/trials/reference/ref.c -lm; $R/target/make-golden.sh $size; }
out=$R/target/out/$lang; mkdir -p $out
failed=0
for k in "$@"; do
  # The re-run's kernels on rocketfactory-colour: crate-colour is held to the colour kernel's reference; crate-icc to
  # it too, though the ICC profiles' s15.16 colorants put it up to about 18 steps off; hdr and delta-e have no
  # reference and are held to their C++ twins' outputs (RF_TWINS, a folder of <kernel>-<size>.raw), exactly. The
  # 16-bit image path's two (crate-colour16, crate-icc16) are held as their values-path kernels are; rerun-colour.sh
  # also holds each to its values-path kernel's output, within a word.
  ref=$GD/${k%-rows}-$size.raw
  case $k in composite|composite-rows) tol=8 ;; blur) tol=2 ;; colour|colour-lut) tol=4 ;; path) tol=64 ;;
    crate-colour) tol=4; ref=$GD/colour-$size.raw ;;
    crate-icc) tol=24; ref=$GD/colour-$size.raw ;;
    crate-colour16) tol=4; ref=$GD/colour-$size.raw ;;
    crate-icc16) tol=24; ref=$GD/colour-$size.raw ;;
    hdr|delta-e) tol=0; ref=${RF_TWINS:?hdr and delta-e need RF_TWINS}/$k-$size.raw ;;
    *) echo "unknown kernel $k"; exit 2 ;; esac
  f=$out/$k-$size$( [ "${WASM:-0}" = 1 ] && echo -wasm )$( [ "${WINDOWS:-0}" = 1 ] && echo -windows ).raw; rm -f "$f"
  line=$("$runner" $k --size $size --threads ${THREADS:-8} --out "$f" --scene $GD/scene-$size.bin 2>&1 | tail -1)
  verdict=$("$CMP" "$f" "$ref" $tol) || failed=1
  echo "{\"lang\":\"$lang\",\"kernel\":\"$k\",\"size\":$size,\"wasm\":${WASM:-0},\"target\":\"${TARGET:-$( [ "${WASM:-0}" = 1 ] && echo wasm || echo linux)}\",\"commit\":\"$(git -C $R rev-parse --short HEAD)\",\"when\":\"$(date +%Y%m%d-%H%M%S)\",\"compare\":$verdict,\"run\":$( echo "$line" | grep -q '^{' && echo "$line" || echo "\"$(echo "$line" | tr -d '"\\' | cut -c1-200)\"" )}"
done
exit $failed
