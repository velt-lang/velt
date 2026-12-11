#!/usr/bin/env bash
# Compile rows of #4476 by instructions (cachegrind, VELT_THREADS=1, build cache off): `velt check`,
# `velt build --release` and the built program's run, of tests/golden/m1/hello.velt, of an app
# of 10,000 lines (bench/compile/scale/app.py) and of one expression of 1,000 and of 4,000 `+`
# terms (chain.py: lowering stays linear in an expression's depth), at each ref. Each ref gets its own source tree and
# release compiler and runtime in WORKDIR, and the VIR of each program (`--emit vir`) is written
# next to them to compare with cmp.
#   bench/never_args/rows_ab.sh WORKDIR REF...
set -uo pipefail
W=$1
shift
root=$(git rev-parse --show-toplevel)
mkdir -p "$W"
[ -d "$W/app10k" ] || python3 "$root/bench/compile/scale/app.py" 10000 "$W/app10k" > /dev/null
for t in 1000 4000; do
  [ -f "$W/chain$t.velt" ] || python3 "$root/bench/never_args/chain.py" "$t" "$W/chain$t.velt"
done
count() {
  local s=$1
  shift
  (cd "$W/src-$s" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$W/src-$s/std" valgrind \
    --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    grep -oP 'I\s+refs:\s+\K[\d,]+' | tr -d ,)
}
for r in "$@"; do
  s=$(git -C "$root" rev-parse --short=10 "$r")
  if [ ! -d "$W/src-$s" ]; then
    mkdir -p "$W/src-$s" && git -C "$root" archive "$s" | tar -x -C "$W/src-$s"
  fi
  # The runtime in a build of its own: with `--bin velt` beside it, cargo builds the binary only.
  (cd "$W/src-$s" && CARGO_TARGET_DIR="$W/target-$s" cargo build -q --release -p veltc --bin velt &&
    CARGO_TARGET_DIR="$W/target-$s" cargo build -q --release $(ls -d crates/velt_rt crates/velt_rt_shared crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |')) || exit 1
  v="$W/target-$s/release/velt"
  for p in hello:"$W/src-$s/tests/golden/m1/hello.velt" app10k:"$W/app10k/main.velt" \
    chain1000:"$W/chain1000.velt" chain4000:"$W/chain4000.velt"; do
    n=${p%%:*} f=${p#*:}
    echo "$s check $n $(count "$s" "$v" check "$f")"
    echo "$s build $n $(count "$s" "$v" build --release "$f" -o "$W/$n-$s")"
    [ -x "$W/$n-$s" ] || { echo "$s build $n: no program built"; exit 1; }
    echo "$s run $n $(count "$s" "$W/$n-$s")"
    (cd "$W/src-$s" && VELT_STD="$W/src-$s/std" VELT_BUILD_CACHE=off "$v" build --release \
      --emit vir "$f" > "$W/$n-$s.vir" 2> /dev/null)
  done
done
