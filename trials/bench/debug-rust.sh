#!/bin/sh
# Rust's debug build (overflow checks, every bounds check, debug assertions) on all six kernels at 1024, 1 and 4 threads.
# RF_GOLDEN is where the reference's outputs are (this checkout's target/golden when unset).
R=$(cd "$(dirname "$0")/../.." && pwd)
GD=${RF_GOLDEN:-$R/target/golden}
[ -f "$GD/scene-1024.bin" ] || { echo "debug-rust.sh: no reference outputs in $GD; set RF_GOLDEN to the folder that holds them" >&2; exit 2; }
cd "$R/trials/rust"
cargo build --offline --locked --target-dir target/debug-checks -p rf-trial 2>&1 | tail -1
for k in composite composite-rows blur colour colour-lut path; do for t in 1 4; do
  f=$R/target/out/rust/debug-$k.raw
  err=$(target/debug-checks/debug/rf-trial $k --size 1024 --threads $t --out $f --scene $GD/scene-1024.bin 2>&1 >/dev/null); rc=$?
  tol=8; case $k in blur) tol=2;; colour|colour-lut) tol=4;; path) tol=64;; esac
  v=$($R/target/bin/compare $f $GD/${k%-rows}-1024.raw $tol | python3 -c 'import sys,json; print(json.load(sys.stdin)["ok"])')
  echo "debug $k t$t exit $rc within-tolerance $v panics $(echo "$err" | grep -c panicked)"
done; done
