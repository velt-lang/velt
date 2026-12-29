#!/bin/bash
# Linux, retained unstripped guided PIE. Arguments: executable, installed toolchain.
# Use an empty working directory. VELT_ZIG is the absolute pinned compiler path.
set -euo pipefail
binary=$(realpath "$1")
install=$(realpath "$2")
root=$PWD
mkdir trace tmp pack home
cp -a --reflink=auto "$install"/{lib,std,share,bin} trace/
cp "$binary" trace/bin/veltc
cmp "$binary" trace/bin/veltc
check() { test ! -f "$HOME/velt-build/QUIET"; }
envs=(env -i HOME="$root/home" TMPDIR="$root/tmp" VELT_HOME="$root/home/velt" PATH=/usr/bin:/bin LANG=C.UTF-8 VELT_ZIG="$VELT_ZIG" VELT_LINKER=bundled)
compiler=$root/trace/bin/veltc
for part in hooks generator-host std-snapshot std-unit; do
    check
    timeout -k 6 640 "${envs[@]}" VELT_BUILD_CACHE=off "$compiler" cache "$part" --out "$root/trace/lib/$part" > "$part.log" 2>&1 || { tail "$part.log"; exit 1; }
done
check
timeout -k 6 640 "${envs[@]}" "$root/trace/bin/velt" cache warm > warm.log 2>&1 || { tail warm.log; exit 1; }
tail -3 warm.log
grep -q 'warmed the build cache with 20 programs' warm.log
echo 'console.log("hello");' > hello.velt
echo 'contents' > file.txt
printf '%s\n' 'import { readFile } from "velt/fs";' 'const text = await readFile("file.txt");' 'console.log("before"); console.log(text);' > read.velt
timeout -k 6 60 "${envs[@]}" VELT_STD_OBJECT_STATS=1 VELT_UNITS_SAY=1 "$compiler" build read.velt -o read.out > proof.log 2>&1
grep -E 'sched: object found|unit loaded from disk' proof.log | cut -c1-140
grep -q 'sched: object found' proof.log
sed -i 's/before/after/' read.velt
trace() {
    check
    local name=$1
    shift
    timeout -k 10 400 "${envs[@]}" valgrind --tool=callgrind --trace-children=no --dump-instr=yes --dump-line=no --compress-pos=no --compress-strings=no --demangle=no --callgrind-out-file="$name.cg" "$compiler" "$@" > "$name.log" 2>&1 || { tail "$name.log"; exit 1; }
    tail -3 "$name.log"
}
trace hello check hello.velt
trace readFile build read.velt -o read.out
timeout 15 ./read.out | grep -Fx after
