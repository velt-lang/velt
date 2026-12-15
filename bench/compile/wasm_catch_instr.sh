#!/usr/bin/env bash
# The rows of #2196 track I's WebAssembly catch (std/task/catch_rt.velt in Velt, no
# `velt_rt_catch_*`): instructions (cachegrind, one thread) two compilers execute building hello
# and bench/compile/wasm_catch.velt for wasm32-wasip1 and wasm32-unknown-unknown (`--release`,
# velt's own instructions: cachegrind doesn't follow the linker), the modules' sizes, and the
# instructions of wasmtime running the wasm32-wasip1 module (wasmtime's compile of the module
# included). Linux only (valgrind, wasmtime).
#
#   bench/compile/wasm_catch_instr.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET [WORK]
#
# A tree is a checkout (its std is read), a target its CARGO_TARGET_DIR with the release compiler
# built (`cargo build --release -p veltc --bin velt`) and the release WebAssembly runtimes
# (`cargo build --release -p velt_support --target <each wasm target>`). Prints
# `<row> <what> base=<n> head=<n> <change>`.
set -uo pipefail
base=$(cd "$1" && pwd) base_t=$(cd "$2" && pwd) head=$(cd "$3" && pwd) head_t=$(cd "$4" && pwd)
work=${5:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
cp "$here/wasm_catch.velt" "$work/catch.velt"

# count <cmd...>: the instructions cachegrind counts for <cmd>; a build forks for the tools it
# runs (each fork reports the count it inherited), so the last count is the command's own.
count() {
  VELT_THREADS=1 VELT_BUILD_CACHE=off valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d , |
    tail -n 1
}

row() { # <row> <what> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-8s %-34s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
}

for target in wasm32-wasip1 wasm32-unknown-unknown; do
  for name in hello catch; do
    for side in base head; do
      if [ $side = base ]; then tree=$base t=$base_t; else tree=$head t=$head_t; fi
      out="$work/$name-$side-$target.wasm"
      n=$(cd "$work" && VELT_STD="$tree/std" VELT_SUPPORT_LIB="$t/$target/release/libvelt_support.a" \
        count "$t/release/velt" build --release --target "$target" "$name.velt" -o "$out")
      eval "${side}_n=\$n; ${side}_size=\$(stat -c %s \"\$out\" 2>/dev/null || echo 0)"
    done
    row "$name" "$target build (velt)" "$base_n" "$head_n"
    row "$name" "$target module bytes" "$base_size" "$head_size"
  done
done
for side in base head; do
  n=$(count wasmtime run "$work/catch-$side-wasm32-wasip1.wasm")
  eval "${side}_run=\$n"
done
row catch "wasm32-wasip1 run (wasmtime)" "$base_run" "$head_run"
for side in base head; do
  echo "catch $side output: $(wasmtime run "$work/catch-$side-wasm32-wasip1.wasm" 2>&1 | tr '\n' ' ')"
done
