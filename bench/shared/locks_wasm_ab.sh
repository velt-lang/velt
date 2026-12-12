#!/usr/bin/env bash
# Lock rows of two checkouts (#4079: a WebAssembly build's Mutex, RwLock and read mode in std), by
# instructions (Linux, valgrind's cachegrind): mutex_with, lock_mix_tiny, store_reads and
# nested_read_stores built --release natively and for wasm32-wasip1, run natively and under
# wasmtime, twice each; plus the .wasm sizes. Wasmtime caches a module's compiled code, so run 1
# under wasmtime counts its compile and run 2 the program: compare run 2.
#
#   bench/shared/locks_wasm_ab.sh <base checkout> <base target dir> <head checkout> <head target dir> <work dir>
#
# Each checkout is built into its target dir first (release velt, velt_support, and
# velt_support for wasm32-wasip1). Needs: cargo, valgrind, wasmtime, the wasm32-wasip1 target.
set -u
[ $# -eq 5 ] || { sed -n '8p' "$0"; exit 2; }
declare -A TREE=([base]=$1 [head]=$3) TGT=([base]=$2 [head]=$4)
W=$5
mkdir -p "$W"
PROGS="stdport/mutex_with shared/lock_mix_tiny shared/store_reads nested_read_stores"
cg() {
  timeout 1200 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    grep -E "I *refs" | awk '{print $NF}' | tr -d ,
}
for side in base head; do
  T=${TREE[$side]}
  export CARGO_TARGET_DIR=${TGT[$side]}
  echo "$side $(git -C "$T" log --oneline -1)"
  (cd "$T" && cargo build --release -q -p veltc --bin velt && cargo build --release -q $(ls -d crates/velt_rt crates/velt_rt_shared crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |') &&
    cargo build --release -q -p velt_support --target wasm32-wasip1) || { echo "$side: build failed"; exit 1; }
  V=$CARGO_TARGET_DIR/release/velt O=$W/$side
  mkdir -p "$O"
  export VELT_STD=$T/std
  for p in $PROGS; do
    n=$(basename "$p")
    "$V" build --release "$T/bench/$p.velt" -o "$O/$n" > "$O/$n.blog" 2>&1 || { echo "$side $n: build failed"; tail -3 "$O/$n.blog"; }
    grep -q "debug build of the runtime" "$O/$n.blog" && echo "warning: $side $n linked a debug runtime"
    "$V" build --release --target wasm32-wasip1 "$T/bench/$p.velt" -o "$O/$n.wasm" > "$O/$n.wblog" 2>&1 ||
      { echo "$side $n: wasm build failed"; tail -3 "$O/$n.wblog"; }
  done
done
for run in 1 2; do
  for p in $PROGS; do
    n=$(basename "$p")
    for side in base head; do
      O=$W/$side
      echo "run$run native $n $side $(cd /tmp && cg "$O/$n")"
      echo "run$run wasi $n $side $(cd "$O" && cg wasmtime run "$O/$n.wasm")"
    done
  done
done
for p in $PROGS; do
  n=$(basename "$p")
  echo "size $n base $(stat -c %s "$W/base/$n.wasm") head $(stat -c %s "$W/head/$n.wasm")"
done
