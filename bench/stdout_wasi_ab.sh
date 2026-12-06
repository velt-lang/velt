#!/usr/bin/env bash
# Standard output under WASI in std (#2196 F1), base std against head std with one compiler:
# instructions (cachegrind, one thread) of wasmtime running a release wasm32-wasip1 build of hello
# and of 100,000 `console.log` lines (bench/stdout_lines.velt), stdout to /dev/null and to a pipe
# (wasmtime's compile of the module included), the modules' sizes, and velt's own instructions
# building them (cachegrind doesn't follow the linker). Linux only (valgrind, wasmtime).
#
#   bench/stdout_wasi_ab.sh VELT_TARGET BASE_STD HEAD_STD [WORK]
#
# VELT_TARGET is a CARGO_TARGET_DIR with the release compiler (`cargo build --release -p veltc
# --bin velt`) and the release WASI runtime (`cargo build --release -p velt_rt_wasm --target
# wasm32-wasip1`). Prints `<row> <what> base=<n> head=<n> <change>`.
set -uo pipefail
t=$(cd "$1" && pwd) base_std=$(cd "$2" && pwd) head_std=$(cd "$3" && pwd)
work=${4:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
cp "$here/stdout_lines.velt" "$work/lines.velt"
target=wasm32-wasip1

# count <cmd...>: the instructions cachegrind counts for <cmd>, its stdout to /dev/null; a build
# forks for the tools it runs (each fork reports the count it inherited), so the last count is the
# command's own.
count() {
  VELT_THREADS=1 VELT_BUILD_CACHE=off valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d , |
    tail -n 1
}

# count_pipe <cmd...>: as count, stdout to a pipe (read by `cat`).
count_pipe() {
  { VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    --log-file="$work/vg.log" "$@" | cat >/dev/null; } 2>/dev/null
  sed -n 's/.*I *refs: *//p' "$work/vg.log" | tr -d , | tail -n 1
}

row() { # <row> <what> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-6s %-30s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
}

for name in hello lines; do
  for side in base head; do
    if [ $side = base ]; then std=$base_std; else std=$head_std; fi
    out="$work/$name-$side.wasm"
    n=$(cd "$work" && VELT_STD="$std" VELT_RT_LIB="$t/$target/release/libvelt_rt_wasm.a" \
      count "$t/release/velt" build --release --target "$target" "$name.velt" -o "$out")
    size=$(stat -c %s "$out" 2>/dev/null || echo 0)
    file=$(count wasmtime run "$out")
    pipe=$(count_pipe wasmtime run "$out")
    eval "${side}_build=\$n ${side}_size=\$size ${side}_file=\$file ${side}_pipe=\$pipe"
  done
  row "$name" "build (velt)" "$base_build" "$head_build"
  row "$name" "module bytes" "$base_size" "$head_size"
  row "$name" "run, stdout to /dev/null" "$base_file" "$head_file"
  row "$name" "run, stdout to a pipe" "$base_pipe" "$head_pipe"
  for side in base head; do
    echo "$name $side output: $(wasmtime run "$work/$name-$side.wasm" | md5sum | cut -c1-12)"
  done
done
