#!/bin/bash
# edit.sh <program> <toolchain>...: an edit's build after a first one, warm cache: instructions by callgrind
cd /home/user/w; export VELT_ZIG=$(cat zigpath) VELT_HOME=/home/user/w/fbd/home VELT_BUILD_STAMP=off; unset VELT_STD; p=$1; shift
for t in "$@"; do python3 -c "import shutil; shutil.rmtree('/home/user/w/ed-$t',ignore_errors=True)"; mkdir -p ed-$t; cp fbd/hello/$p.velt ed-$t/p.velt; [ -d fbd/w-$t ] && cp -rp fbd/w-$t ed-$t/c; cd ed-$t
VELT_BUILD_CACHE=$PWD/c ../$t/bin/veltc build p.velt -o a >/dev/null 2>&1; echo 'console.log("edited");' >> p.velt
VELT_BUILD_CACHE=$PWD/c valgrind --tool=callgrind --callgrind-out-file=/dev/null ../$t/bin/veltc build --timings p.velt -o a > log 2>&1
echo "$p $t edit: $(grep -oE 'Collected : [0-9]+' log | awk '{print int($3/1e6)}') M; $(grep -E '^velt: +(parse|load|sema|lower|optimize|codegen|compile|link|total)' log | sed -E 's/^velt: +([a-z]+) +([0-9.]+) ms.*/\1 \2/' | tr '\n' ' ')"; cd ..; done
