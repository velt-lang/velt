#!/usr/bin/env bash
# Measurements for the JIT's prebuilt string core design note (#2196 Q4): `velt run` start-up cold
# and warm, the JIT's cost of compiling a std module of the core's size per program, and what a
# shared library of prebuilt objects costs to link once and to load at each start.
#
#   measure.sh VELT STD WORK
set -euo pipefail
VELT=$1
STD=$2
W=$3
mkdir -p "$W"
cd "$W"
best() { # best wall-clock milliseconds of N runs of a command
  local n=$1
  shift
  local b=999999
  for _ in $(seq "$n"); do
    local s e
    s=$(date +%s%N)
    "$@" >/dev/null 2>&1
    e=$(date +%s%N)
    local ms=$(((e - s) / 1000000))
    ((ms < b)) && b=$ms
  done
  echo "$b"
}
printf 'function main() {\n  console.log("Hello, Velt!");\n}\n' >hello.velt
printf 'function main() {\n  const n = process.argv.length;\n  console.log("ab".repeat(n), "x".padStart(n + 3, "é"));\n}\n' >fill.velt
export VELT_STD=$STD
for prog in hello fill; do
  # Cold: an empty build cache and VELT_HOME each time.
  cold=999999
  for i in 1 2 3; do
    rm -rf "$W/cold"
    s=$(date +%s%N)
    VELT_HOME=$W/cold/home VELT_BUILD_CACHE=$W/cold/bc "$VELT" run "$prog.velt" >/dev/null 2>&1
    e=$(date +%s%N)
    ms=$(((e - s) / 1000000))
    ((ms < cold)) && cold=$ms
  done
  VELT_HOME=$W/warm/home VELT_BUILD_CACHE=$W/warm/bc "$VELT" run "$prog.velt" >/dev/null 2>&1
  warm=$(VELT_HOME=$W/warm/home VELT_BUILD_CACHE=$W/warm/bc best 5 "$VELT" run "$prog.velt")
  ir=$(VELT_HOME=$W/warm/home VELT_BUILD_CACHE=$W/warm/bc valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file=/dev/null "$VELT" run "$prog.velt" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,)
  echo "velt-run $prog cold-ms=$cold warm-ms=$warm warm-Ir=$ir"
done
# A shared library from an object of N KB: link once, then dlopen + dlsym at each start.
cat >load.c <<'EOF'
#include <dlfcn.h>
#include <stdio.h>
#include <time.h>
int main(int argc, char **argv) {
  struct timespec a, b;
  clock_gettime(CLOCK_MONOTONIC, &a);
  void *h = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
  if (!h) { fprintf(stderr, "%s\n", dlerror()); return 1; }
  void *f = dlsym(h, argv[2]);
  clock_gettime(CLOCK_MONOTONIC, &b);
  printf("%ld %p\n", (b.tv_sec - a.tv_sec) * 1000000 + (b.tv_nsec - a.tv_nsec) / 1000, f);
  return 0;
}
EOF
cc -O2 -o load load.c -ldl
for n in 200 1000; do
  python3 - "$n" >core$n.c <<'EOF'
import sys
n = int(sys.argv[1])
for i in range(n):
    print(f"unsigned long velt_hook_f{i}(unsigned long a, unsigned long b) {{ unsigned long s = a; for (unsigned long k = 0; k < b; k++) s = s * 31 + k + {i}; return s ^ (s >> 7); }}")
EOF
  cc -O2 -fPIC -c core$n.c -o core$n.o
  size=$(($(stat -c %s core$n.o) / 1024))
  link=$(best 5 cc -shared -o core$n.so core$n.o)
  first=$(./load "$W/core$n.so" velt_hook_f0 | cut -d' ' -f1)
  load=999999
  for _ in 1 2 3 4 5; do
    us=$(./load "$W/core$n.so" velt_hook_f0 | cut -d' ' -f1)
    ((us < load)) && load=$us
  done
  echo "shared-lib object-KB=$size link-ms=$link dlopen-first-us=$first dlopen-us=$load"
done
# Staleness: hashing the core's std files (the key that an edited `VELT_STD` changes).
files=$(ls "$STD"/lang/string/*.velt | head -30)
hash=$(best 5 sha256sum $files)
echo "hash-30-std-files ms=$hash bytes=$(cat $files | wc -c)"
