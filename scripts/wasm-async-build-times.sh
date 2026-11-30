#!/bin/bash
# Build times of async WebAssembly programs, several checkouts side by side (the prebuilt
# executor on WebAssembly: velt_common std_hooks/prebuilt.rs EXECUTOR).
#
#   scripts/wasm-async-build-times.sh <name>=<checkout>:<target dir>[:fill] ...
#
# Each side builds with `<target dir>/debug/velt` and `<checkout>/std`, into a build cache of its
# own, emptied first. "cold" is the first build (for a side marked `fill` also the one-time fill
# of the executor's object, VELT_PREBUILT_HOOKS=fill); then 5 interleaved warm rounds. Prints
# the wall time of `velt build` in ms, its exit code, and whether the program's output under
# wasmtime is the golden's .out (SAME; on a JS host, $WASM_TARGET=wasm32-unknown-unknown, not
# checked: SKIP). Debug, then --release. Programs: $GOLDENS. Work: $WORK.
set -u
GOLDENS=${GOLDENS:-"lang/async_closure_resource_captures m3/async_basic m3/promise_then_timer_order m1/hello"}
WORK=${WORK:-$PWD/target/wasm-async-build-times}
ROUNDS=${ROUNDS:-5}
WASM_TARGET=${WASM_TARGET:-wasm32-wasip1}
mkdir -p "$WORK"
declare -A TREE TARGET FILL
NAMES=()
for spec in "$@"; do
  name=${spec%%=*}; rest=${spec#*=}
  IFS=: read -r tree target fill <<< "$rest"
  TREE[$name]=$tree; TARGET[$name]=$target; FILL[$name]=${fill:-}; NAMES+=("$name")
done
ms() { echo $(( ($(date +%s%N) - $1) / 1000000 )); }
one() { # name mode golden fill
  local n=$1 mode=$2 g=$3 T=${TREE[$1]}
  local d=$WORK/$n-$(date +%s%N); mkdir -p "$d"; cd "$d" || return
  cp "$T/tests/golden/$g.velt" p.velt
  local s; s=$(date +%s%N)
  env ${4:+VELT_PREBUILT_HOOKS=fill} VELT_BUILD_CACHE="$WORK/cache-$n" VELT_STD="$T/std" \
    timeout 600 "${TARGET[$n]}/debug/velt" build --target "$WASM_TARGET" $mode p.velt > b.txt 2>&1
  local rc=$? t; t=$(ms "$s")
  local w ok=DIFF; w=$(find . -name '*.wasm' | head -1)
  if [ "$WASM_TARGET" = wasm32-unknown-unknown ]; then ok=SKIP
  else timeout 120 wasmtime run --dir=. "$w" > run.txt 2>&1 && diff -q run.txt "$T/tests/golden/$g.out" > /dev/null && ok=SAME; fi
  echo "$t $rc $ok"
}
for mode in "" "--release"; do
  for g in $GOLDENS; do
    for n in "${NAMES[@]}"; do
      [ -d "$WORK/cache-$n" ] && mv "$WORK/cache-$n" "$WORK/old-cache-$n-$(date +%s%N)"
      echo "cold ${mode:-debug} $g $n $(one "$n" "$mode" "$g" "${FILL[$n]}")"
    done
    for r in $(seq 1 "$ROUNDS"); do
      for n in "${NAMES[@]}"; do
        echo "warm ${mode:-debug} $g $n r$r $(one "$n" "$mode" "$g" "")"
      done
    done
  done
done
