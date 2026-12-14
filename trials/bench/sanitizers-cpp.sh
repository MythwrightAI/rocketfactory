#!/bin/sh
# C++ sanitizers on all five kernels at 1024, 1 and 4 threads.
# RF_GOLDEN is where the reference's outputs are (this checkout's target/golden when unset).
R=$(cd "$(dirname "$0")/../.." && pwd)
GD=${RF_GOLDEN:-$R/target/golden}
[ -f "$GD/scene-1024.bin" ] || { echo "sanitizers-cpp.sh: no reference outputs in $GD; set RF_GOLDEN to the folder that holds them" >&2; exit 2; }
cd "$R/trials/cpp"
for san in address,undefined thread; do
  dir=build-san-$(echo $san | tr , -)
  cmake -S . -B $dir -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_COMPILER=g++ -DRF_CPU=x86-64-v3 -DRF_SANITIZE=$san >/dev/null && cmake --build $dir -j 8 >/dev/null 2>&1 || { echo "build $san failed"; continue; }
  for k in composite blur colour colour-lut path; do for t in 1 4; do
    f=$R/target/out/cpp/san-$k.raw
    err=$($dir/rf-trial $k --size 1024 --threads $t --reps 2 --out $f --scene $GD/scene-1024.bin 2>&1 >/dev/null); rc=$?
    tol=8; case $k in blur) tol=2;; colour|colour-lut) tol=4;; path) tol=64;; esac
    v=$($R/target/bin/compare $f $GD/$k-1024.raw $tol | python3 -c 'import sys,json; print(json.load(sys.stdin)["ok"])')
    echo "$san $k t$t exit $rc within-tolerance $v findings $(echo "$err" | grep -c -E 'ERROR: |runtime error|WARNING: ThreadSanitizer')"
  done; done
done
