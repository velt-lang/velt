#!/usr/bin/env bash
# usage: bench/proxy/typed_field_check_rows.sh <base velt> <base std> <head velt> <head std> <sigx checkout>
# Instructions (cachegrind, Linux) of `velt check` with typed proxies whose traps throw (#4396):
# hello, the 10,000-function app (bench/compile/scale/app.py), the fallback goldens, 64 copies of
# a fallback program each throwing its own error class (gen_trap_classes.py), the app with a
# fallback golden appended, three sigx files (https://github.com/signalxjs/core, 021c056), two
# programs with an unrelated error (they fail to build) and a debug build. One thread, the build
# cache off, a fresh VELT_HOME per side. Prints "<row> <side> <instructions> exit=<code>".
set -uo pipefail
BASE=$1 BASE_STD=$2 HEAD=$3 HEAD_STD=$4 SIGX=$5
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d)
python3 "$ROOT/bench/compile/scale/app.py" 10000 "$W/app10k" > /dev/null
G=$ROOT/tests/golden/lang
mkdir -p "$W/p" "$W/appg" "$W/apperr" "$W/shapeserr"
for n in fallback_shapes fallback fallback_values shared_helper throws; do
  cp "$G/proxy_typed_field_$n.velt" "$W/p/$n.velt"
done
python3 "$ROOT/bench/proxy/gen_trap_classes.py" 64 "$W/p/k64.velt"
cp -r "$W/app10k/." "$W/appg/"
sed -e '/^main();$/d' -e 's/^async function main()/async function goldenMain()/' "$G/proxy_typed_field_fallback_shapes.velt" >> "$W/appg/main.velt"
echo 'goldenMain();' >> "$W/appg/main.velt"
cp -r "$W/app10k/." "$W/apperr/"
echo 'const zz: number = "x";' >> "$W/apperr/main.velt"
cp "$W/p/fallback_shapes.velt" "$W/shapeserr/main.velt"
echo 'const zz: number = "x";' >> "$W/shapeserr/main.velt"
run() { # side name dir args...
  local side=$1 name=$2 dir=$3
  shift 3
  local v=$BASE std=$BASE_STD
  if [ "$side" = head ]; then v=$HEAD std=$HEAD_STD; fi
  local out=$W/cg-$side-$name.out
  (cd "$dir" && VELT_STD=$std VELT_HOME=$W/home-$side VELT_BUILD_CACHE=off VELT_THREADS=1 \
    timeout 3000 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$out" \
    "$v" "$@" > /dev/null 2>&1)
  local code=$?
  echo "$name $side $(grep -a '^summary:' "$out" 2>/dev/null | awk '{print $2}') exit=$code"
}
rows=(
  "hello|$ROOT/tests/golden/m1|check hello.velt"
  "app10k|$W/app10k|check main.velt"
  "fallback_shapes|$W/p|check fallback_shapes.velt"
  "fallback|$W/p|check fallback.velt"
  "fallback_values|$W/p|check fallback_values.velt"
  "shared_helper|$W/p|check shared_helper.velt"
  "throws|$W/p|check throws.velt"
  "k64|$W/p|check k64.velt"
  "app10k+fallback_shapes|$W/appg|check main.velt"
  "sigx-signal|$SIGX|check packages/reactivity/src/signal.ts"
  "sigx-component|$SIGX|check packages/runtime-core/src/component.ts"
  "sigx-props|$SIGX|check packages/runtime-core/src/props.ts"
  "error:app10k|$W/apperr|check main.velt"
  "error:fallback_shapes|$W/shapeserr|check main.velt"
  "build:fallback_shapes|$W/p|build fallback_shapes.velt -o $W/shapes-bin"
)
for row in "${rows[@]}"; do
  IFS='|' read -r name dir args <<< "$row"
  for side in base head; do
    # shellcheck disable=SC2086
    run "$side" "$name" "$dir" $args
  done
done
