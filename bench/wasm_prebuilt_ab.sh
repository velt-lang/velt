#!/usr/bin/env bash
# Prebuilt hook objects on WebAssembly, base compiler against head compiler with one std:
# instructions (cachegrind, one thread) of velt building hello and 100,000 `console.log` lines
# (bench/stdout_lines.velt) for wasm32-wasip1, debug and release, with the build cache off and
# with a cache filled with the prebuilt objects (`VELT_PREBUILT_HOOKS=fill` first); the modules'
# sizes; wasmtime running each (its compile of the module included, stdout to /dev/null); and
# velt building both natively, cache off. cachegrind doesn't follow the linker: velt's own
# instructions. Linux only (valgrind, wasmtime).
#
#   bench/wasm_prebuilt_ab.sh BASE_TARGET HEAD_TARGET STD [WORK]
#
# Each TARGET is a CARGO_TARGET_DIR with the release compiler (`cargo build --release -p veltc
# --bin velt`), the release runtime (`cargo build --release -p velt_rt -p velt_rt_shared`) and the
# release WASI runtime (`cargo build --release -p velt_support --target wasm32-wasip1`). Prints
# `<row> <what> base=<n> head=<n> <change>`.
set -uo pipefail
base_t=$(cd "$1" && pwd) head_t=$(cd "$2" && pwd) std=$(cd "$3" && pwd)
work=${4:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
cp "$here/stdout_lines.velt" "$work/lines.velt"
wasm=wasm32-wasip1
export VELT_STD="$std" VELT_THREADS=1 VELT_BUILD_STAMP=off

# count <cmd...>: the instructions cachegrind counts for <cmd>, its stdout to /dev/null; a build
# forks for the tools it runs (each fork reports the count it inherited), so the last count is the
# command's own.
count() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d , | tail -n 1
}

row() { # <row> <what> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-6s %-36s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
}

for name in hello lines; do
  for mode in debug release; do
    flag=$([ $mode = release ] && echo --release)
    for cache in off filled; do
      for side in base head; do
        t=$([ $side = base ] && echo "$base_t" || echo "$head_t")
        dir=$([ $cache = off ] && echo off || echo "$work/cache-$side")
        out="$work/$name-$mode-$cache-$side.wasm"
        export VELT_RT_LIB="$t/$wasm/release/libvelt_support.a"
        rm -f "$out"
        if [ $cache = filled ]; then
          (cd "$work" && VELT_BUILD_CACHE="$dir" VELT_PREBUILT_HOOKS=fill \
            "$t/release/velt" build $flag --target $wasm "$name.velt" -o "$out" >/dev/null 2>&1)
        fi
        n=$(cd "$work" && VELT_BUILD_CACHE="$dir" \
          count "$t/release/velt" build $flag --target $wasm "$name.velt" -o "$out")
        # A build that failed (no wasm32-wasip1 sysroot for the toolchain, say) stops the rows.
        [ -s "$out" ] || { echo "$name $mode cache $cache $side: the build failed" >&2; exit 1; }
        size=$(stat -c %s "$out")
        run=$(count wasmtime run "$out")
        sum=$(wasmtime run "$out" | md5sum | cut -c1-12)
        eval "${side}_build=\$n ${side}_size=\$size ${side}_run=\$run ${side}_sum=\$sum"
      done
      row "$name" "$mode cache $cache: build (velt)" "$base_build" "$head_build"
      row "$name" "$mode cache $cache: module bytes" "$base_size" "$head_size"
      row "$name" "$mode cache $cache: run" "$base_run" "$head_run"
      echo "$name $mode cache $cache output: base $base_sum head $head_sum"
    done
  done
  unset VELT_RT_LIB
  for side in base head; do
    t=$([ $side = base ] && echo "$base_t" || echo "$head_t")
    rm -f "$work/$name-native-$side"
    n=$(cd "$work" && VELT_BUILD_CACHE=off \
      count "$t/release/velt" build --release "$name.velt" -o "$work/$name-native-$side")
    [ -s "$work/$name-native-$side" ] || { echo "$name native $side: the build failed" >&2; exit 1; }
    eval "${side}_build=\$n"
  done
  row "$name" "native release cache off: build (velt)" "$base_build" "$head_build"
done
