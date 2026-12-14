#!/bin/sh
# Builds whose toolchains keep a cache of their own outside the build folder, measured cold the honest way, each row
# appended to trials/results/builds.jsonl. Run inside half.sh.
#   C++ for Windows: zig keeps every object it compiled in its global cache, keyed by contents and flags, so removing
#     the build folder is not cold (0.2 s). "fresh" points zig at an empty cache: the first build on a new machine,
#     which compiles the C++ library and MinGW-w64 for Windows once. "ours" misses only our objects (a define no
#     source reads changes their key) with the libraries cached.
#   Mojo: its compiler keeps a cache in ~/.cache/modular; "fresh" points it at an empty one.
R=$(cd "$(dirname "$0")/../.." && pwd)
T=$R/trials
F=$R/target/fresh
row() { # row <lang> <target> <seconds> <exit> <artefact> <note>
  size=$(stat -c %s "$5" 2>/dev/null || echo 0)
  echo "{\"language\":\"$1\",\"target\":\"$2\",\"cold_s\":$3,\"warm_s\":null,\"size_kb\":$((size / 1024)),\"ok\":$( [ "$4" = 0 ] && echo true || echo false),\"cpus\":16,\"load\":$(cut -d' ' -f1 /proc/loadavg),\"commit\":\"$(git -C $R rev-parse --short HEAD)\",\"when\":\"$(date +%Y%m%d-%H%M%S)\",\"log\":null,\"notes\":\"$6\"}" | tee -a $T/results/builds.jsonl
}
timed() { s=$(date +%s.%N); "$@" >/dev/null 2>&1; rc=$?; e=$(date +%s.%N); echo "$(echo "$e - $s" | bc | xargs printf '%.1f') $rc"; }
rm -rf "$F"; mkdir -p "$F"
set -- $(ZIG_GLOBAL_CACHE_DIR=$F/zig ZIG_LOCAL_CACHE_DIR=$F/zig-local timed $T/cpp/build-windows)
row cpp windows-fresh "$1" "$2" $T/cpp/build-windows64/rf-trial.exe "zig with an empty cache: compiles the C++ library and MinGW-w64 for Windows once, then ours"
cd $T/cpp
set -- $(timed zig c++ -target x86_64-windows-gnu -mcpu=x86_64_v3 -std=c++20 -O3 -ffp-contract=fast -DNDEBUG -DRF_COLD=$(date +%s%N) \
  -Iinclude -Isrc src/pool.cpp src/composite.cpp src/blur.cpp src/colour.cpp src/path.cpp src/capi.cpp cli/main.cpp cli/inputs.cpp \
  -static -o $F/rf-trial.exe)
row cpp windows-ours "$1" "$2" $F/rf-trial.exe "zig's libraries cached, every one of our objects compiled again (a define no source reads)"
set -- $(XDG_CACHE_HOME=$F/xdg timed $T/mojo/build)
row mojo linux-fresh "$1" "$2" $T/mojo/build-v3/rocket "the Mojo compiler with an empty cache (XDG_CACHE_HOME)"
ls $F/xdg 2>/dev/null | sed 's/^/# mojo cache made: /'
set -- $(XDG_CACHE_HOME=$F/xdg timed $T/mojo/build)
row mojo linux-again "$1" "$2" $T/mojo/build-v3/rocket "the same again with that cache, nothing changed"
