#!/usr/bin/env bash
# Standard output under WASI in std (#2196 F1), base against head, each with its own compiler and
# std: instructions (cachegrind, one thread) of wasmtime running a release wasm32-wasip1 build of
# hello, of 100,000 `console.log` lines (bench/stdout_lines.velt) and of 20,000 lines printed
# between awaits (`tasks`: the executor's prebuilt object calls the program's writer), stdout to
# /dev/null and to a pipe (wasmtime's compile of the module included), the modules' sizes, and
# velt's own instructions building them (cachegrind doesn't follow the linker), with the build
# cache off and with a cache filled with the prebuilt hook objects (`VELT_PREBUILT_HOOKS=fill`
# first). Linux only (valgrind, wasmtime).
#
#   bench/stdout_wasi_ab.sh BASE_TARGET HEAD_TARGET BASE_STD HEAD_STD [WORK]
#
# Each TARGET is a CARGO_TARGET_DIR with the release compiler (`cargo build --release -p veltc
# --bin velt`) and the release WASI runtime (`cargo build --release -p velt_support --target
# wasm32-wasip1`). Prints `<row> <what> base=<n> head=<n> <change>`.
set -uo pipefail
base_t=$(cd "$1" && pwd) head_t=$(cd "$2" && pwd)
base_std=$(cd "$3" && pwd) head_std=$(cd "$4" && pwd)
work=${5:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
cp "$here/stdout_lines.velt" "$work/lines.velt"
cat > "$work/tasks.velt" <<'VELT'
async function main() {
  for (let i = 0; i < 20000; i++) {
    await Promise.resolve();
    console.log("line", i);
  }
}
VELT
target=wasm32-wasip1
export VELT_THREADS=1 VELT_BUILD_STAMP=off

# count <cmd...>: the instructions cachegrind counts for <cmd>, its stdout to /dev/null; a build
# forks for the tools it runs (each fork reports the count it inherited), so the last count is the
# command's own.
count() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d , | tail -n 1
}

# count_pipe <cmd...>: as count, stdout to a pipe (read by `cat`).
count_pipe() {
  { valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    --log-file="$work/vg.log" "$@" | cat >/dev/null; } 2>/dev/null
  sed -n 's/.*I *refs: *//p' "$work/vg.log" | tr -d , | tail -n 1
}

row() { # <row> <what> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-6s %-34s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
}

for name in hello lines tasks; do
  for cache in off filled; do
    for side in base head; do
      if [ $side = base ]; then t=$base_t std=$base_std; else t=$head_t std=$head_std; fi
      dir=$([ $cache = off ] && echo off || echo "$work/cache-$side")
      out="$work/$name-$cache-$side.wasm"
      export VELT_STD="$std" VELT_SUPPORT_LIB="$t/$target/release/libvelt_support.a"
      if [ $cache = filled ]; then
        (cd "$work" && VELT_BUILD_CACHE="$dir" VELT_PREBUILT_HOOKS=fill \
          "$t/release/velt" build --release --target $target "$name.velt" -o "$out" >/dev/null 2>&1)
      fi
      n=$(cd "$work" && VELT_BUILD_CACHE="$dir" \
        count "$t/release/velt" build --release --target $target "$name.velt" -o "$out")
      size=$(stat -c %s "$out" 2>/dev/null || echo 0)
      file=$(count wasmtime run "$out")
      pipe=$(count_pipe wasmtime run "$out")
      sum=$(wasmtime run "$out" | md5sum | cut -c1-12)
      eval "${side}_build=\$n ${side}_size=\$size ${side}_file=\$file ${side}_pipe=\$pipe ${side}_sum=\$sum"
    done
    row "$name" "cache $cache: build (velt)" "$base_build" "$head_build"
    row "$name" "cache $cache: module bytes" "$base_size" "$head_size"
    row "$name" "cache $cache: run, stdout to /dev/null" "$base_file" "$head_file"
    row "$name" "cache $cache: run, stdout to a pipe" "$base_pipe" "$head_pipe"
    echo "$name cache $cache output: base $base_sum head $head_sum"
  done
done
