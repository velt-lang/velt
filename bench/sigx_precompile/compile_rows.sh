#!/bin/bash
# Compile rows of a JSX lowering change: cachegrind instructions of the velt process only (not clang or
# the linker) for `velt check` and a debug `velt build`, base against head, one thread, prebuilt hooks off,
# a fresh VELT_HOME per run, the build stamp off.
#
# usage: bench/sigx_precompile/compile_rows.sh <base velt> <head velt> <std dir> <work dir> <name:dir:main>...
#   e.g. jsxgold:tests/golden/lang:jsx_sigx_precompile_equals_generic.velt
#        app10k:<dir>:main.velt  (python3 bench/compile/scale/app.py 10000 <dir>)
# Prints `<name> <check|debug> <base|head> exit=<code> instr=<n>`.
set -u
B=$1; H=$2; STD=$3; W=$4; shift 4
mkdir -p "$W"
for p in "$@"; do
  name=${p%%:*}; rest=${p#*:}; dir=${rest%%:*}; main=${rest#*:}
  for mode in check debug; do
    for side in base head; do
      if [ $side = base ]; then V=$B; else V=$H; fi
      if [ $mode = check ]; then cmd=("$V" check "$main"); else cmd=("$V" build -o "$W/out-$name-$side" "$main"); fi
      (cd "$dir" && VELT_THREADS=1 VELT_PREBUILT_HOOKS=0 VELT_BUILD_STAMP=off VELT_STD=$STD \
        VELT_HOME=$W/home-$name-$mode-$side-$RANDOM timeout 14400 valgrind --tool=cachegrind --cache-sim=no \
        --cachegrind-out-file=/dev/null "${cmd[@]}" > "$W/$name-$mode-$side.txt" 2>&1 < /dev/null)
      ex=$?
      echo "$name $mode $side exit=$ex instr=$(grep -E 'I *refs' "$W/$name-$mode-$side.txt" | tr -d ',' | sed 's/.*refs: *//')"
    done
  done
done
