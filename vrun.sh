#!/bin/bash
# vrun.sh <label> <regex of test paths>: runs the built test programs, three at once, a line each
. /home/user/w/env.sh; export VELT_STD=$W/r18/std RUSTUP_TOOLCHAIN=1.99.0 W L=$1; mkdir -p $W/run/$L; : > $W/run/$L.res
one() { read -r src exe <<< "$1"; k=$(basename $exe); case $src in src/*) d=$(ls -d $W/r18/crates/$(echo $k | sed -E 's/-[0-9a-f]+$//') 2>/dev/null);; *) d=$2;; esac
 s=$(date +%s); cd $d; CARGO_MANIFEST_DIR=$d setsid timeout 900 $exe --test-threads=2 > $W/run/$L/$k.log 2>&1; c=$?
 echo "$c $(( $(date +%s)-s ))s $k $(grep '^test result' $W/run/$L/$k.log | cut -c1-70)" >> $W/run/$L.res; }
export -f one
grep -oE '(tests)/[^ ]+\.rs \(/[^)]+\)' $W/run/vt-build.log | tr -d '()' | grep -E "$2" | while read -r src exe; do n=$(basename $src .rs); d=$(ls -d $W/r18/crates/*/$src 2>/dev/null | grep "/veltc/" | head -1); case $src in tests/*) [ -n "$d" ] || continue;; esac; echo "$src $exe"; done > $W/run/$L.list
xargs -d '\n' -P3 -I{} bash -c 'one "$1" "$2"' _ {} $W/r18/crates/veltc < $W/run/$L.list
echo "$L done: $(wc -l < $W/run/$L.res) programs, $(grep -vc '^0 ' $W/run/$L.res) red" | tee -a $W/run/b10l/steps
