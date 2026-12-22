#!/bin/bash
# Cachegrind rows for `delete` through `any` (#5057): release builds of two refs; instructions of
# `velt check` of hello and todo-api (warm, the second of two runs), and of bench/any_ops/
# delete.velt's compile (velt's own instructions: cachegrind doesn't follow clang or the linker,
# and the build cache is off) and run.
#
#   bench/any_ops/delete_rows.sh <work dir> <base ref> <head ref>
#
# Run from a clone of the repository with valgrind installed; the trees, release builds and rows
# go to <work dir>.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
W=${1:?work dir}
BASE=${2:?base ref}
HEAD_REF=${3:?head ref}
REPO=$(git rev-parse --show-toplevel)
mkdir -p "$W"
for side in base head; do
  ref=$BASE
  [ $side = head ] && ref=$HEAD_REF
  if [ ! -d "$W/$side" ]; then
    mkdir -p "$W/$side"
    git -C "$REPO" archive "$ref" | tar -xm -C "$W/$side"
  fi
  (cd "$W/$side" && CARGO_TARGET_DIR="$W/$side/target" cargo build --release -p veltc --bin velt > "$W/build-$side.log" 2>&1 &&
    CARGO_TARGET_DIR="$W/$side/target" cargo build --release -p velt_support >> "$W/build-$side.log" 2>&1) ||
    {
      echo "build failed: $side"
      tail -20 "$W/build-$side.log"
      exit 1
    }
done
instr() {
  cat "$@" | grep 'I *refs' | sed 's/.*refs: *//; s/,//g' | awk '{s+=$1} END {print s}'
}
mkdir -p "$W/rows"
for side in base head; do
  v=$W/$side/target/release/velt
  d=$W/rows/$side
  rm -rf "$d"
  mkdir -p "$d/home"
  export VELT_HOME=$d/home VELT_STD=$W/$side/std VELT_PREBUILT_HOOKS=0
  for c in "hello tests/golden/m1 hello.velt" "todo_api examples/apps/todo-api src/main.velt"; do
    set -- $c
    (cd "$W/$side/$2" && "$v" check "$3" > /dev/null 2>&1)
    (cd "$W/$side/$2" && timeout -s KILL 900 valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file=/dev/null --log-file="$d/check-$1.%p" "$v" check "$3" > /dev/null 2>&1)
    echo "check $1 $side $(instr "$d"/check-"$1".*)"
  done
  cp "$REPO/bench/any_ops/delete.velt" "$d/delete.velt"
  (cd "$d" && VELT_BUILD_CACHE=off timeout -s KILL 1200 valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null --log-file="$d/c.%p" "$v" build --release -o "$d/prog" delete.velt > "$d/build.log" 2>&1)
  if [ ! -x "$d/prog" ]; then
    echo "delete $side compile failed: $(grep -m1 error "$d/build.log")"
    continue
  fi
  (cd "$d" && timeout -s KILL 600 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    --log-file="$d/r.%p" ./prog > "$d/out.txt" 2>&1)
  echo "delete $side compile=$(instr "$d"/c.*) run=$(instr "$d"/r.*) out=$(head -c 40 "$d/out.txt" | tr '\n' ' ')"
done
