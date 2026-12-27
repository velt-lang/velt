#!/usr/bin/env bash
# Instructions (cachegrind) of the rows of the string core's steps (#2196 track K: the buffer, the
# builder and the appends, docs/internals/design/string-core.md), at BASE and at this tree, this
# tree's programs on both sides: each side its own release `velt`, release runtime and std, a
# fresh VELT_HOME and no build cache.
#
# Run rows, each built with --release (LLVM) and without (debug, Cranelift): bench/strings.velt,
# bench/stdport/string_methods*.velt, int_to_string, float_to_string, bench/inspect/hello.velt
# (console.log), bench/number_text.velt,
# the JSON writers (bench/json/stringify, build_write, any_write, replacer), every program of
# bench/typical (templates, `+=`), bench/strings_utf16 and bench/json/stringify_wide.velt (JSON of
# text that is not ASCII). Compile rows: the compiler process (velt only: cachegrind does not
# follow clang or the linker) of `velt check`, `velt build` and `velt build --release` for
# tests/golden/m1/hello.velt and an app of bench/compile/scale/app.py 10000. Linux only.
#
#   bench/stdport/string_core_rows.sh BASE_VELT BASE_TREE HEAD_VELT WORKDIR
#
# Prints `kind name side Ir output-head`; ONLY (a regular expression over the row names) narrows
# the run rows, and COMPILE=0 leaves the compile rows out (to run subsets side by side). WARM=1
# measures as an installed toolchain builds: each side's build cache (WORKDIR/cache-<side>) is on
# and filled first with `velt cache warm --all` (std's objects and the prebuilt hook objects, which a
# toolchain ships), where by default it is off and every std module a program reaches is compiled
# into it.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
BASE_VELT=$1
BASE_TREE=$(cd "$2" && pwd)
HEAD_VELT=$3
WORK=$4
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
export VELT_THREADS=1
if [ "${WARM:-0}" != 1 ]; then
  export VELT_BUILD_CACHE=off
fi
refs() {
  sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d , | head -1
}
[ -d "$WORK/app10k" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$WORK/app10k" >/dev/null
rows=(
  bench/strings.velt
  bench/stdport/string_methods.velt
  bench/stdport/string_methods_long.velt
  bench/stdport/string_methods_wide.velt
  bench/stdport/int_to_string.velt
  bench/stdport/float_to_string.velt
  bench/inspect/hello.velt
  bench/json/stringify_wide.velt
  bench/number_text.velt
  bench/json/stringify.velt
  bench/json/build_write.velt
  bench/json/any_write.velt
  bench/json/replacer.velt
)
for f in "$ROOT"/bench/typical/*.velt "$ROOT"/bench/strings_utf16/*.velt; do
  rows+=("${f#"$ROOT"/}")
done
for side in base head; do
  velt=$HEAD_VELT
  tree=$ROOT
  if [ "$side" = base ]; then
    velt=$BASE_VELT
    tree=$BASE_TREE
  fi
  home=$WORK/home-$side
  mkdir -p "$home"
  if [ "${WARM:-0}" = 1 ]; then
    # A cache of the side's own in WORK, not the one beside its `velt`: that one may hold another
    # std's objects (a std-only change measured with one compiler), and its warm marker names the
    # compiler alone.
    export VELT_BUILD_CACHE=$WORK/cache-$side
    VELT_HOME=$home VELT_STD=$tree/std "$velt" cache warm --all >/dev/null 2>&1
  fi
  for r in "${rows[@]}"; do
    if [ -n "${ONLY:-}" ] && ! [[ $r =~ $ONLY ]]; then
      continue
    fi
    name=${r#bench/}
    name=${name%.velt}
    exe=$WORK/$(echo "$name" | tr / _)-$side
    for mode in release debug; do
      flag=--release
      [ "$mode" = debug ] && flag=
      if ! VELT_HOME=$home VELT_STD=$tree/std "$velt" build $flag "$ROOT/$r" -o "$exe-$mode" \
        >/dev/null 2>&1; then
        printf 'run-%s %s\t%s\tFAIL\n' "$mode" "$name" "$side"
        continue
      fi
      out=$("$exe-$mode" 2>&1 | head -c 120 | tr '\n' ' ' || true)
      n=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$exe-$mode.cg" \
        "$exe-$mode" 2>&1 >/dev/null | refs)
      printf 'run-%s %s\t%s\t%s\t%s\n' "$mode" "$name" "$side" "$n" "$out"
    done
  done
  [ "${COMPILE:-1}" = 1 ] || continue
  for c in "$ROOT/tests/golden/m1/hello.velt" "$WORK/app10k/main.velt"; do
    label=$(basename "$(dirname "$c")")/$(basename "$c")
    for how in check build build-release; do
      case $how in
        check) cmd=(check "$c") ;;
        build) cmd=(build "$c" -o "$WORK/c-$side") ;;
        build-release) cmd=(build --release "$c" -o "$WORK/c-$side") ;;
      esac
      n=$(VELT_HOME=$home VELT_STD=$tree/std valgrind --tool=cachegrind --cache-sim=no \
        --cachegrind-out-file=/dev/null "$velt" "${cmd[@]}" 2>&1 >/dev/null | refs)
      printf 'compile-%s %s\t%s\t%s\n' "$how" "$label" "$side" "$n"
    done
  done
done
