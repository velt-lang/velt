#!/usr/bin/env bash
# Compile-time and VIR A/B for `PinnedBuffer` and leases (#2187 step 6d): two refs' release velt, each
# with its own std. Cachegrind instructions of `velt check` (hello, todo_api, all_std, and a
# program importing velt/ffi without leases, whose check loads the new modules), of the hello
# program's release build, and whether hello's and todo_api's VIR is the same (a program without
# leases must compile to the same VIR; source paths are made equal first).
#
#   bench/compile/pinned_buffer_ab.sh BASE_REF HEAD_REF WORK
#
# Linux, valgrind. VELT_THREADS=1, VELT_BUILD_CACHE=off, two runs each.
set -u
BASE=${1:?base ref}
HEAD_REF=${2:?head ref}
W=${3:?work directory}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$W"
export CARGO_INCREMENTAL=0
for side in base head; do
  ref=$BASE; [ $side = head ] && ref=$HEAD_REF
  t=$W/$side
  if [ ! -x "$t/target/release/velt" ]; then
    rm -rf "$t/src"; mkdir -p "$t/src"
    git -C "$ROOT" archive "$ref" | tar -xm -C "$t/src"
    (cd "$t/src" && CARGO_TARGET_DIR=$t/target cargo build --release -q -p veltc --bin velt) || { echo "BUILD FAIL $side"; exit 1; }
  fi
done
cg() { VELT_THREADS=1 VELT_RESCUE=0 VELT_BUILD_CACHE=off valgrind --tool=cachegrind --vgdb=no --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null | sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,; }
for r in 1 2; do
  for side in base head; do
    t=$W/$side; V=$t/target/release/velt
    cd "$t/src"
    h=$(VELT_STD=$t/src/std cg "$V" check tests/golden/m1/hello.velt)
    a=$(VELT_STD=$t/src/std cg "$V" check examples/todo_api.velt)
    s=$(VELT_STD=$t/src/std VELT_CHECK_ALL_STD=1 cg "$V" check bench/compile/all_std.velt)
    f=$(VELT_STD=$t/src/std cg "$V" check tests/golden/lang/declare_c_buffers/array_view.velt)
    echo "check run$r $side hello=$h todo_api=$a all_std=$s ffi_array_view=$f"
  done
done
for side in base head; do
  t=$W/$side; V=$t/target/release/velt
  cd "$t/src"
  # VIR_EXTRA: more programs whose VIR must not change (an async C program without leases).
  for p in tests/golden/m1/hello.velt examples/todo_api.velt ${VIR_EXTRA:-}; do
    n=$(basename "$p" .velt)
    VELT_STD=$t/src/std VELT_BUILD_CACHE=off "$V" build --release --emit vir "$p" 2>/dev/null | sed "s|$t/src|SRC|g" > "$W/$n-$side.vir"
  done
  VELT_STD=$t/src/std VELT_BUILD_CACHE=off "$V" build --release tests/golden/m1/hello.velt -o "$W/hello-$side" > /dev/null 2>&1
  echo "run $side hello=$(cg "$W/hello-$side")"
done
for n in hello todo_api $(for p in ${VIR_EXTRA:-}; do basename "$p" .velt; done); do
  cmp -s "$W/$n-base.vir" "$W/$n-head.vir" && echo "$n VIR identical" || echo "$n VIR differs"
done
