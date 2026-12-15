#!/usr/bin/env bash
# A panic's line on WebAssembly (`#panic-line`), base std against head std with one compiler: for
# release wasm32-wasip1 builds of hello, a program that panics, and one that reads the clock
# (`Date.now()`: std's C call with a `Ptr`, whose 32-bit address check can panic), the modules'
# sizes and the instructions (cachegrind, one thread) of wasmtime running them, its compile of the
# module included. Also checks that both print the same stdout and stderr. Linux only (valgrind,
# wasmtime).
#
#   bench/panic_line_wasm_ab.sh VELT_TARGET BASE_STD HEAD_STD [WORK]
#
# VELT_TARGET is a CARGO_TARGET_DIR with the release compiler (`cargo build --release -p veltc
# --bin velt`) and the release WASI runtime (`cargo build --release -p velt_support --target
# wasm32-wasip1`). Prints `<row> <what> base=<n> head=<n> <change>`.
set -uo pipefail
t=$(cd "$1" && pwd) base_std=$(cd "$2" && pwd) head_std=$(cd "$3" && pwd)
work=${4:-$(mktemp -d)}
mkdir -p "$work"
work=$(cd "$work" && pwd)
target=wasm32-wasip1
printf 'console.log("hello");\n' > "$work/hello.velt"
printf 'console.log("before");\npanic("boom");\n' > "$work/panics.velt"
printf 'console.log(Date.now() > 0 ? "a time" : "none");\n' > "$work/clock.velt"

# count <cmd...>: the instructions cachegrind counts for <cmd>, its output to /dev/null.
count() {
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$@" 2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d , | tail -n 1
}

row() { # <row> <what> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-8s %-26s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
}

for name in hello panics clock; do
  for side in base head; do
    if [ $side = base ]; then std=$base_std; else std=$head_std; fi
    out="$work/$name-$side.wasm"
    (cd "$work" && VELT_STD="$std" VELT_SUPPORT_LIB="$t/$target/release/libvelt_support.a" \
      VELT_BUILD_CACHE=off "$t/release/velt" build --release --target "$target" "$name.velt" \
      -o "$out" >/dev/null 2>&1)
    size=$(stat -c %s "$out" 2>/dev/null || echo 0)
    run=$(count wasmtime run "$out")
    wasmtime run "$out" > "$work/$name-$side.out" 2> "$work/$name-$side.err"
    eval "${side}_size=\$size ${side}_run=\$run"
  done
  row "$name" "module bytes" "$base_size" "$head_size"
  row "$name" "run" "$base_run" "$head_run"
  for f in out err; do
    if cmp -s "$work/$name-base.$f" "$work/$name-head.$f"; then
      echo "$name std$f: same ($(tr '\n' '|' < "$work/$name-head.$f"))"
    else
      echo "$name std$f: DIFFERS base=($(tr '\n' '|' < "$work/$name-base.$f")) head=($(tr '\n' '|' < "$work/$name-head.$f"))"
    fi
  done
done
