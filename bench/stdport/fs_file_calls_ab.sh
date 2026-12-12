#!/usr/bin/env bash
# The native velt/fs rows of one std file's two versions, by instructions (Linux, valgrind's
# cachegrind): the stdport fs_whole and fs_tree programs built --release by one compiler (std is
# read at compile time) against the checkout's std (base) and a copy of it with one file replaced
# (head). Written for #fs-file-calls' default variant (std/fs/fd/file_calls.velt), re-exports of
# #fd-system's calls against calls declared over them.
#
#   bench/stdport/fs_file_calls_ab.sh <checkout> <target dir> <work dir> <std-relative path> <head version of it>
#
# Builds release velt and velt_rt into the target dir first. Needs: cargo, valgrind.
set -u
[ $# -eq 5 ] || { sed -n '8p' "$0"; exit 2; }
T=$1 W=$3 REL=$4 NEW=$5
export CARGO_TARGET_DIR=$2
mkdir -p "$W"
(cd "$T" && cargo build --release -q -p veltc --bin velt &&
  cargo build --release -q $(ls -d crates/velt_rt crates/velt_rt_shared crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |')) || { echo "build failed"; exit 1; }
V=$CARGO_TARGET_DIR/release/velt
rm -rf "$W/std-head"
cp -r "$T/std" "$W/std-head"
cp "$NEW" "$W/std-head/$REL"
cg() {
  timeout 900 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    grep -E "I *refs" | awk '{print $NF}' | tr -d ,
}
for side in base head; do
  case $side in base) S=$T/std ;; head) S=$W/std-head ;; esac
  for n in fs_whole fs_tree; do
    VELT_STD=$S "$V" build --release "$T/bench/stdport/$n.velt" -o "$W/$n-$side" > "$W/$n-$side.blog" 2>&1 ||
      cat "$W/$n-$side.blog"
    grep -q "debug build of the runtime" "$W/$n-$side.blog" && echo "warning: $side $n linked a debug runtime"
  done
done
for run in 1 2; do
  for side in base head; do
    for n in fs_whole fs_tree; do
      echo "run$run native $n $side $(cd /tmp && cg "$W/$n-$side")"
    done
  done
done
