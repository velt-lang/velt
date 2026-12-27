#!/bin/bash
# Release links are stripped. Relink the already compiled code with symbol names for attribution.
set -euo pipefail
cd "$D/runs"
shopt -s nullglob
for p in "$@"; do
    for a in ${ARMS:-base B full}; do
        f="$p-$a"
        cc -pie -Wl,--gc-sections "$f".entry.o "$f".o "$f".cgu*.o "$f".std/hook*.o \
            "$D/install/lib/libvelt_support.a" -lm -pthread -ldl -o "$f.sym"
        VELT_THREADS=1 timeout -k5 600 valgrind --tool=cachegrind --cache-sim=no \
            --cachegrind-out-file="$f.sym.cg" "./$f.sym" > "$f.sym.out" 2> "$f.sym.log"
        cmp "$f.sym.out" "$p-base.txt"
        cg_annotate --auto=no --threshold=0.1 "$f.sym.cg" > "$f.annotated"
        head -36 "$f.annotated"
    done
done
