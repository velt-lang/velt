#!/usr/bin/env bash
# velt/fs rows of two checkouts (#2196 F2), by instructions (Linux, valgrind's cachegrind): the
# stdport fs_whole and fs_tree programs built --release natively and for wasm32-wasip1 (their
# files in the working directory: wasmtime preopens no /tmp) and run under wasmtime, whose
# compile the count includes; and hello's check, debug and release build with a fresh
# VELT_HOME (velt's own instructions).
#
#   bench/stdport/wasi_fs_ab.sh <base checkout> <base target dir> <head checkout> <head target dir> <work dir>
#
# Each checkout is built into its target dir first (release velt, velt_support, and
# velt_support for wasm32-wasip1). Needs: cargo, valgrind, wasmtime, the wasm32-wasip1 target.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
[ $# -eq 5 ] || { sed -n '8p' "$0"; exit 2; }
declare -A TREE=([base]=$1 [head]=$3) TARGET=([base]=$2 [head]=$4)
W=$5
mkdir -p "$W"
cg() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    grep -E "I *refs" | awk '{print $NF}' | tr -d ,
}
for side in base head; do
  T=${TREE[$side]}
  export CARGO_TARGET_DIR=${TARGET[$side]}
  (cd "$T" && cargo build --release -q -p veltc --bin velt &&
    cargo build --release -q $(ls -d crates/velt_rt crates/velt_rt_shared crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |') &&
    cargo build --release -q -p velt_support --target wasm32-wasip1) || { echo "$side: build failed"; exit 1; }
  V=$CARGO_TARGET_DIR/release/velt O=$W/$side
  mkdir -p "$O"
  export VELT_STD=$T/std
  for n in fs_whole fs_tree; do
    "$V" build --release "$T/bench/stdport/$n.velt" -o "$O/$n" > "$O/$n.blog" 2>&1 || cat "$O/$n.blog"
    grep -q "debug build of the runtime" "$O/$n.blog" && echo "warning: $side $n linked a debug runtime"
    sed 's|`${tmpdir()}/|`./|g' "$T/bench/stdport/$n.velt" > "$O/${n}_cwd.velt"
    "$V" build --release --target wasm32-wasip1 "$O/${n}_cwd.velt" -o "$O/$n.wasm" > "$O/$n.wblog" 2>&1 ||
      cat "$O/$n.wblog"
  done
done
for side in base head; do
  O=$W/$side
  for n in fs_whole fs_tree; do
    echo "native $n $side $(cd /tmp && cg "$O/$n")"
    mkdir -p "$O/wd-$n"
    echo "wasi $n $side $(cd "$O/wd-$n" && cg wasmtime run --dir . "$O/$n.wasm")"
  done
done
for side in base head; do
  T=${TREE[$side]} V=${TARGET[$side]}/release/velt O=$W/$side
  export VELT_STD=$T/std
  for mode in check debug release; do
    H=$O/home-$mode
    rm -rf "$H"
    mkdir -p "$H"
    case $mode in
      check) args=(check) ;;
      debug) args=(build -o "$O/hello-d") ;;
      release) args=(build --release -o "$O/hello-r") ;;
    esac
    echo "hello-$mode $side $(VELT_HOME=$H cg "$V" "${args[@]}" "$T/tests/golden/m1/hello.velt")"
  done
done
