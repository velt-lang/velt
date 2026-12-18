#!/bin/bash
# Cachegrind rows for `Object.defineProperty` of a key a type doesn't declare (#2554): release
# builds of two refs, each program's compile (velt's own instructions: cachegrind doesn't follow
# clang or the linker, and the build cache is off) and run instructions.
#
#   bench/any_ops/define_added_rows.sh <work dir> <base ref> <head ref>
#
# Run from a clone of the repository with valgrind installed; the trees, release builds and rows
# go to <work dir>.
set -u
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
  # The same benchmark program on both sides.
  cp "$REPO/bench/any_ops/define_added.ts" "$W/$side/bench/any_ops/define_added.ts"
  (cd "$W/$side" && CARGO_TARGET_DIR="$W/$side/target" cargo build --release -p veltc --bin velt > "$W/build-$side.log" 2>&1 &&
    CARGO_TARGET_DIR="$W/$side/target" cargo build --release -p velt_support >> "$W/build-$side.log" 2>&1) ||
    {
      echo "build failed: $side"
      tail -20 "$W/build-$side.log"
      exit 1
    }
done
mkdir -p "$W/rows"
PROGS="bench/any_ops/has.ts bench/any_ops/hot.ts bench/any_ops/cast_member.ts bench/any_ops/fn_props.velt
bench/any_text/objects.ts bench/any_ops/define_added.ts bench/weakmap.velt bench/weakmap_handlers.velt
bench/weakmap_handlers_cycle.velt bench/weakmap_key_decrements.velt
tests/golden/lang/define_property_any_added.velt"
for p in $PROGS; do
  b=$(basename "$p")
  b=${b%.*}
  for side in base head; do
    v=$W/$side/target/release/velt
    d=$W/rows/$b-$side
    rm -rf "$d"
    mkdir -p "$d"
    (cd "$W/$side" && VELT_STD="$W/$side/std" VELT_BUILD_CACHE=off VELT_PREBUILT_HOOKS=0 timeout -s KILL 1200 \
      valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null --log-file="$d/c.%p" \
      "$v" build --release -o "$d/prog" "$W/head/$p" > "$d/build.log" 2>&1)
    if [ ! -x "$d/prog" ]; then
      echo "$b $side compile failed: $(grep -m1 error "$d/build.log")"
      continue
    fi
    c=$(cat "$d"/c.* | grep 'I *refs' | sed 's/.*refs: *//; s/,//g' | awk '{s+=$1} END {print s}')
    (cd "$d" && timeout -s KILL 600 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
      --log-file="$d/r.%p" ./prog > "$d/out.txt" 2>&1)
    r=$(cat "$d"/r.* | grep 'I *refs' | sed 's/.*refs: *//; s/,//g' | awk '{s+=$1} END {print s}')
    echo "$b $side compile=$c run=$r out=$(head -c 60 "$d/out.txt" | tr '\n' ' ')"
  done
done
