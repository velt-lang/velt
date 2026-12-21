#!/bin/bash
# Whether a loop's neighbour in the same function changes it: a program's release IR compiled as
# velt compiles it (clang -O3 -x ir --target -march=x86-64-v2 -fPIC, with the pinned zig's
# clang), then the same optimized IR with some blocks extracted into a function of their own
# (`opt -passes=extract-blocks`), both through llc and counted by cachegrind (VELT_THREADS=1).
#
#   bench/char_cursor/extract_ab.sh <zig> <program.ll> <entry.o> <runtime.a> <work dir> "<function> <block>;<block>..."
#
# <program.ll> is `velt build --release --emit=llvm` of the program; <entry.o> and <runtime.a>
# are the entry object a `velt build --release` of it leaves beside the executable and the
# release runtime library. Pick the blocks from `opt -passes='print<loops>'` of
# <work dir>/o3.ll, which the first run writes. #5252 used it on strings_utf16/char_code_at's
# `_V4scan`, extracting the ASCII copy's loop: 1,375,114,677 instructions as it was, 1,381,776,271
# extracted, so that loop's neighbour was not what cost the original loop.
set -u
if [ $# -lt 6 ]; then
  sed -n '2,15p' "$0"
  exit 2
fi
Z=$1 IR=$2 ENTRY=$3 LIB=$4 W=$5 BLOCKS=$6
mkdir -p "$W"
F="-O3 -x ir --target=x86_64-linux-gnu -march=x86-64-v2 -fPIC -Wno-override-module"
count() { # <exe>
  (cd "$W" && VELT_THREADS=1 setsid timeout 900 valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1" > "$1.out" 2> "$1.vg" < /dev/null)
  grep -E 'I *refs' "$1.vg" | sed 's/.*refs: *//'
}
build() { # <ll> <exe>
  llc -O3 -mcpu=x86-64-v2 -relocation-model=pic -filetype=obj "$1" -o "$2.o" &&
    clang -o "$2" "$2.o" "$ENTRY" "$LIB" -lpthread -ldl -lm -lrt
}
"$Z" clang $F -c "$IR" -o "$W/velt.o" && clang -o "$W/velt.exe" "$W/velt.o" "$ENTRY" "$LIB" -lpthread -ldl -lm -lrt
echo "as velt builds it: $(count "$W/velt.exe")"
"$Z" clang $F -S -emit-llvm "$IR" -o "$W/o3.ll"
echo "$BLOCKS" > "$W/blocks.txt"
opt -passes=extract-blocks -extract-blocks-file="$W/blocks.txt" -S "$W/o3.ll" -o "$W/extracted.ll"
build "$W/o3.ll" "$W/control.exe" && echo "optimized IR through llc: $(count "$W/control.exe")"
build "$W/extracted.ll" "$W/extracted.exe" && echo "blocks extracted: $(count "$W/extracted.exe")"
cmp -s "$W/control.exe.out" "$W/extracted.exe.out" && echo "(same output)" || echo "(OUTPUT DIFFERS)"
