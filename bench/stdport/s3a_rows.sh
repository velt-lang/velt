#!/bin/bash
# Cachegrind rows of #2196 K S3a (a boolean's text, `Array<string>.join` and the copy of a
# borrowed string in Velt): base and head each with its own release compiler, std and release
# runtime, `VELT_THREADS=1`, a fresh `VELT_HOME` and build cache per side and configuration (the
# cache is otherwise the one next to the compiler's target directory).
#
# usage: bench/stdport/s3a_rows.sh <base-tree> <base-target> <head-tree> <head-target> <work>
# Each target holds `release/velt` and `release/libvelt_support.a` built from its tree
# (`cargo build --release -p veltc`). Prints one line per row:
# `<row> base=<Ir> head=<Ir> change=<%>`, after checking that both sides print the same output.
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
btree=$1 btarget=$2 htree=$3 htarget=$4 work=$5
rm -rf "$work"
mkdir -p "$work"

ir() { # <command...>: the instructions it executes (cachegrind `I refs`)
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    --trace-children=no "$@" 2>&1 >/dev/null | sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}

side() { # <side> -> "<tree> <target>"
  if [ "$1" = base ]; then echo "$btree $btarget"; else echo "$htree $htarget"; fi
}

velt() { # <side> <home> <args...>
  local s=$1 home=$2
  shift 2
  read -r tree target <<<"$(side "$s")"
  VELT_HOME="$home" VELT_BUILD_CACHE="$home/build-cache" VELT_STD="$tree/std" VELT_SUPPORT_LIB="$target/release/libvelt_support.a" \
    "$target/release/velt" "$@"
}

row() { # <name> <base Ir> <head Ir>
  awk -v n="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%s base=%d head=%d change=%+.2f%%\n", n, b, h, (h - b) * 100 / b }'
}

# Programs built `--release` and run: the program's instructions.
release_row() { # <program path relative to the head tree> [prebuilt mode]
  local prog=$1 mode=${2:-}
  local name
  name=$(basename "$prog" .velt)
  local out=() i=0
  for s in base head; do
    local home="$work/home-$s-rel$mode" exe="$work/$s-$name-rel$mode"
    VELT_PREBUILT_HOOKS=$mode velt "$s" "$home" build --release "$htree/$prog" -o "$exe" >/dev/null 2>"$work/$s-$name.err" ||
      { echo "$prog: $s build failed"; cat "$work/$s-$name.err"; return 1; }
    VELT_THREADS=1 "$exe" >"$work/$s-$name.out" 2>&1 || true
    out[i]=$(ir "$exe")
    i=$((i + 1))
  done
  cmp -s "$work/base-$name.out" "$work/head-$name.out" || { echo "$prog: outputs differ"; return 1; }
  row "$prog release${mode:+ ($mode)}" "${out[0]}" "${out[1]}"
}

# Programs built in debug mode (Cranelift) and run: with the prebuilt objects filled by a first
# build (`VELT_PREBUILT_HOOKS=fill`), and with none (`VELT_PREBUILT_HOOKS=0`, a fresh home).
debug_row() { # <program> <fill|0>
  local prog=$1 mode=$2
  local name
  name=$(basename "$prog" .velt)
  local out=() i=0
  for s in base head; do
    local home="$work/home-$s-dbg$mode" exe="$work/$s-$name-dbg$mode"
    if [ "$mode" = fill ]; then
      # Another output: the measured build must not find its own output up to date.
      VELT_PREBUILT_HOOKS=fill velt "$s" "$home" build "$htree/$prog" -o "$exe-filling" >/dev/null 2>&1
    fi
    VELT_PREBUILT_HOOKS=$mode velt "$s" "$home" build "$htree/$prog" -o "$exe" >/dev/null 2>"$work/$s-$name.err" ||
      { echo "$prog: $s debug build failed"; cat "$work/$s-$name.err"; return 1; }
    VELT_THREADS=1 "$exe" >"$work/$s-$name.dout" 2>&1 || true
    out[i]=$(ir "$exe")
    i=$((i + 1))
  done
  cmp -s "$work/base-$name.dout" "$work/head-$name.dout" || { echo "$prog: debug outputs differ"; return 1; }
  row "$prog debug (prebuilt $mode)" "${out[0]}" "${out[1]}"
}

# The compiler's own instructions for hello: a fresh home ("cold"), then the same command again
# ("warm").
compile_rows() {
  local hello="$htree/tests/golden/m1/hello.velt"
  for cmd in check build; do
    local cold=() warm=() i=0 args=()
    for s in base head; do
      local home="$work/home-$s-hello-$cmd"
      rm -rf "$home"
      read -r tree target <<<"$(side "$s")"
      args=("$hello")
      [ "$cmd" = build ] && args+=(-o "$work/hello-$s")
      cold[i]=$(VELT_HOME="$home" VELT_BUILD_CACHE="$home/build-cache" VELT_STD="$tree/std" VELT_SUPPORT_LIB="$target/release/libvelt_support.a" \
        ir "$target/release/velt" "$cmd" "${args[@]}")
      warm[i]=$(VELT_HOME="$home" VELT_BUILD_CACHE="$home/build-cache" VELT_STD="$tree/std" VELT_SUPPORT_LIB="$target/release/libvelt_support.a" \
        ir "$target/release/velt" "$cmd" "${args[@]}")
      i=$((i + 1))
    done
    row "hello $cmd cold" "${cold[0]}" "${cold[1]}"
    row "hello $cmd warm" "${warm[0]}" "${warm[1]}"
  done
}

# ROWS=debug runs the debug rows alone.
if [ "${ROWS:-all}" = debug ]; then
  for mode in fill 0; do
    debug_row bench/stdport/string_join.velt "$mode"
    debug_row bench/strings.velt "$mode"
  done
  exit 0
fi
compile_rows
for p in bench/stdport/string_join.velt bench/strings.velt bench/stdport/string_methods.velt \
  bench/stdport/string_methods_long.velt bench/stdport/string_methods_wide.velt \
  bench/typical/strings.velt bench/typical/consume.velt bench/typical/tokenize.velt \
  bench/typical/wordcount.velt bench/json/navigate.velt bench/jsx/main.velt; do
  release_row "$p"
done
release_row bench/stdport/string_join.velt fill
for mode in fill 0; do
  debug_row bench/stdport/string_join.velt "$mode"
  debug_row bench/strings.velt "$mode"
done
