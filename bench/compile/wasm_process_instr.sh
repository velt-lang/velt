#!/usr/bin/env bash
# The rows of #2196 F3 (a WebAssembly build's environment, working directory and
# `process.memoryUsage()` in std): instructions (cachegrind, one thread) two compilers execute
# checking hello and a generated 10,000-line application (scale/app.py), lowering them to VIR and
# building them (debug and `--release`; velt's own instructions: cachegrind doesn't follow the
# linker), building hello and bench/compile/wasm_process.velt for wasm32-wasip1 and
# wasm32-unknown-unknown (`--release`, velt's own instructions and the module's size), and the
# instructions of the native `--release` run of that program (the environment read whole through
# `envAll()`, which env_posix.velt's table walk serves). Linux only (valgrind).
#
#   bench/compile/wasm_process_instr.sh BASE_TREE HEAD_TREE [WORK]
#
# Each tree is a checkout with its release compiler and runtime built (`cargo build --release -p
# veltc --bin velt -p velt_support`, and `cargo build --release -p velt_support
# --target <each wasm target>`, in <tree>/target); each side reads its own std and links its own
# release runtimes. Prints `<row> <what> base=<n> head=<n> <change>`.
set -uo pipefail
base=$(cd "$1" && pwd) head=$(cd "$2" && pwd)
work=${3:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
cp "$here/wasm_process.velt" "$work/process.velt"

# instr <tree> <dir> <args...>: the instructions of `velt <args...>` run in <dir>. A build forks
# for the tools it runs (each fork reports the count it inherited); the last count is velt's own.
instr() {
  local tree=$1 dir=$2
  shift 2
  (cd "$dir" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$tree/std" valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file=/dev/null "$tree/target/release/velt" "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d , | tail -n 1)
}

# runtime <tree> <target>: the release runtime library a build for <target> links.
runtime() {
  case $2 in
    native) echo "$1/target/release/libvelt_support.a" ;;
    *) echo "$1/target/$2/release/libvelt_support.a" ;;
  esac
}

row() { # <row> <what> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-16s %-22s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
}

for spec in hello::hello.velt app10k:app10k:main.velt; do
  IFS=: read -r name dir file <<< "$spec"
  for mode in check vir debug release; do
    case $mode in
      check) args=(check "$file") ;;
      vir) args=(build --emit=vir "$file") ;;
      debug) args=(build "$file" -o out) ;;
      release) args=(build --release "$file" -o out) ;;
    esac
    b=$(VELT_SUPPORT_LIB=$(runtime "$base" native) instr "$base" "$work/$dir" "${args[@]}")
    h=$(VELT_SUPPORT_LIB=$(runtime "$head" native) instr "$head" "$work/$dir" "${args[@]}")
    row "$name" "$mode" "$b" "$h"
  done
done

for target in wasm32-wasip1 wasm32-unknown-unknown; do
  for file in hello.velt process.velt; do
    name="${file%.velt}"
    b=$(VELT_SUPPORT_LIB=$(runtime "$base" "$target") instr "$base" "$work" build --release \
      --target "$target" "$file" -o "base-$name-$target.wasm")
    h=$(VELT_SUPPORT_LIB=$(runtime "$head" "$target") instr "$head" "$work" build --release \
      --target "$target" "$file" -o "head-$name-$target.wasm")
    row "$name" "build $target" "$b" "$h"
    row "$name" "size $target" "$(stat -c %s "$work/base-$name-$target.wasm")" \
      "$(stat -c %s "$work/head-$name-$target.wasm")"
  done
done

for side in base head; do
  tree=${!side}
  (cd "$work" && VELT_STD="$tree/std" VELT_SUPPORT_LIB=$(runtime "$tree" native) \
    "$tree/target/release/velt" build --release process.velt -o "$side-process" >/dev/null)
done
run() { # <exe>
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}
row process "run native" "$(run "$work/base-process")" "$(run "$work/head-process")"
