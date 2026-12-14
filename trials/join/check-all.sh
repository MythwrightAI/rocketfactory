#!/bin/sh
# Every language's two joining demos at 1024, as moonglass would join them: the browser's (a page and a Web Worker,
# through trials/join/browser-check.mjs) and the desktop's (a Rust host, the window's language). Each prints one JSON
# line, kept in trials/results/joins.jsonl with the time and the load.
#   check-all.sh [lang...]          (default rust cpp mojo); THREADS="1 8" by default
# Builds what each needs first: Rust's WebAssembly modules and its desktop host, C++'s web module and its host,
# Mojo's loopback host and shipped desktop folder (its own join/check does both of its demos).
R=$(cd "$(dirname "$0")/../.." && pwd)
T=$R/trials
[ $# -eq 0 ] && set -- rust cpp mojo
threads=${THREADS:-1 8}
out=$R/target/out/join; mkdir -p "$out"
failed=0
keep() { # keep <lang> <demo> <json line>
  load=$(cut -d' ' -f1 /proc/loadavg)
  echo "{\"lang\":\"$1\",\"demo\":\"$2\",\"when\":\"$(date +%Y%m%d-%H%M%S)\",\"load\":$load,\"commit\":\"$(git -C $R rev-parse --short HEAD)\",\"result\":$3}" | tee -a $T/results/joins.jsonl
}
desktop() { # desktop <lang> <threads> <command...>: runs the host, which writes $out/<lang>-desktop.raw, and compares
  lang=$1 t=$2; shift 2
  f=$out/$lang-desktop-$t.raw
  line=$("$@" "$f" "$t" | tail -1)
  verdict=$($R/target/bin/compare "$f" $R/target/golden/blur-1024.raw 2) || failed=1
  keep "$lang" desktop "{\"threads\":$t,\"run\":$line,\"compare\":$verdict}"
}
for lang in "$@"; do
  case $lang in
    rust)
      [ -d $T/rust/target/wasm/pkg ] || $T/rust/build-wasm >/dev/null 2>&1
      [ -d $T/rust/target/wasm-threads/pkg ] || THREADS=1 $T/rust/build-wasm >/dev/null 2>&1
      # For x86-64-v3, as the native program and the other languages' hosts are built.
      RUSTFLAGS="-C target-cpu=x86-64-v3" cargo build --offline --release --locked --quiet --manifest-path $T/rust/Cargo.toml --target-dir $T/rust/target/join \
        -p rf-desktop-join || failed=1
      for t in $threads; do
        keep rust browser "$(node $T/join/browser-check.mjs $T/rust/join/web --threads $t)"
        desktop rust $t $T/rust/target/join/release/rf-desktop-join
      done ;;
    cpp)
      $T/cpp/join/web/build >/dev/null 2>&1 || failed=1
      cargo build --offline --release --quiet --manifest-path $T/cpp/join/desktop/Cargo.toml || failed=1
      host=$T/cpp/join/desktop/target/release/rf-desktop-host
      for t in $threads; do
        keep cpp browser "$(node $T/join/browser-check.mjs $T/cpp/join/web --threads $t)"
        desktop cpp $t sh -c "exec $host --size 1024 --threads \$2 --out \$1" host
      done ;;
    mojo)
      $T/mojo/join/check $threads | while read -r line; do
        case $line in *desktop-shipped*) keep mojo desktop "$line" ;; *) keep mojo browser "$line" ;; esac
      done ;;
  esac
done
exit $failed
