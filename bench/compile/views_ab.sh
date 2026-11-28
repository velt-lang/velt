#!/usr/bin/env bash
# Instructions (cachegrind) of the rows the table of live views touches (#2196: std's
# std/lang/hooks/views.velt in place of velt_rt's view.rs), base against head, on one machine:
#
#   bench/compile/views_ab.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET [WORK]
#
# Each TARGET is the CARGO_TARGET_DIR its TREE was built into, with both profiles:
# `cargo build -p veltc --bin velt -p velt_rt -p velt_rt_shared` and
# `cargo build --release -p veltc -p velt_rt`. Each side compiles with its own tree's std.
#
# Run rows (programs built `--release` by each side's release velt, run with VELT_THREADS=1):
# bench/proxy/proxy_get.ts (proxy and plain at 100,000 and 200,000), proxy_signal.velt,
# proxy_view_convert.velt (conversions that make views), proxy_identity_keys.velt;
# bench/union_view/discriminant_reads.velt (view and literal, 1M reads); bench/array_view's
# instr programs (run.sh); hello. Build rows (each side's debug velt, velt only: cachegrind
# does not follow clang or the linker; a fresh VELT_HOME each): `velt build` of hello, of the
# 10k-line application of bench/compile/scale/app.py, of proxy_view_convert.velt, and of a
# program whose one conversion of an `any` is to a scalar.
# Prints `row base head change`. ROWS=run, ROWS=array or ROWS=build runs one group only.
set -euo pipefail
ROWS=${ROWS:-all}
BASE=${1:?base tree}
BASE_T=${2:?base target dir}
HEAD=${3:?head tree}
HEAD_T=${4:?head target dir}
W=${5:-${TMPDIR:-/tmp}/views-ab}
mkdir -p "$W/cg" "$W/app" "$W/bin"
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
python3 "$HEAD/bench/compile/scale/app.py" 10000 "$W/app" >/dev/null
# A conversion of an `any` to a scalar only, which makes no view and loads none of the table.
cat >"$W/scalar.velt" <<'VELT'
const a: any = 3;
const n = a as number;
console.log(n + 1);
VELT

tree_of() { [[ $1 == head ]] && echo "$HEAD" || echo "$BASE"; }
target_of() { [[ $1 == head ]] && echo "$HEAD_T" || echo "$BASE_T"; }

# Instructions of a run of the command after `--` (its own process only).
instr() { # out-name cmd...
  local out=$1
  shift
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$W/cg/$out" "$@" >/dev/null 2>&1 ||
    echo "$out: failed" >&2
  awk '/^summary:/ { print $2 }' "$W/cg/$out"
}

change() { awk -v b="$1" -v h="$2" 'BEGIN { printf "%+.2f%%", (h - b) * 100 / b }'; }

row() { # name base head
  echo "$1 $2 $3 $(change "$2" "$3")"
}

# A release program of `src`, built by `side`'s release velt.
build_release() { # side src out
  local side=$1 tree target
  tree=$(tree_of "$side")
  target=$(target_of "$side")
  VELT_STD=$tree/std "$target/release/velt" build --release "$2" -o "$3" >/dev/null
}

want() { [[ $ROWS == all || $ROWS == "$1" ]]; }

# Run rows.
want run || progs=()
want run && progs=(
  "proxy_get_proxy_100k|bench/proxy/proxy_get.ts|100000 proxy"
  "proxy_get_proxy_200k|bench/proxy/proxy_get.ts|200000 proxy"
  "proxy_get_plain_100k|bench/proxy/proxy_get.ts|100000 plain"
  "proxy_get_plain_200k|bench/proxy/proxy_get.ts|200000 plain"
  "proxy_signal|bench/proxy/proxy_signal.velt|"
  "proxy_view_convert|bench/proxy/proxy_view_convert.velt|"
  "proxy_identity_keys|bench/proxy/proxy_identity_keys.velt|"
  "union_view_view_1m|bench/union_view/discriminant_reads.velt|view 1000000"
  "union_view_literal_1m|bench/union_view/discriminant_reads.velt|literal 1000000"
  "hello_run|tests/golden/m1/hello.velt|"
)
for p in "${progs[@]+"${progs[@]}"}"; do
  IFS='|' read -r name src args <<<"$p"
  for side in base head; do
    bin="$W/bin/$(basename "$src" | sed 's/\.[a-z]*$//')-$side"
    [[ -x $bin ]] || build_release $side "$HEAD/$src" "$bin"
    # shellcheck disable=SC2086
    n=$(VELT_THREADS=1 instr "run-$side-$name" "$bin" $args)
    eval "${side}_n=$n"
  done
  row "$name" "$base_n" "$head_n"
done

# bench/array_view's programs, each side's release velt with its own std.
want array && for side in base head; do
  tree=$(tree_of "$side")
  target=$(target_of "$side")
  printf '#!/usr/bin/env bash\nVELT_STD=%s/std exec %s/release/velt "$@"\n' "$tree" "$target" >"$W/velt-$side"
  chmod +x "$W/velt-$side"
done
want array && WORK="$W/array_view" bash "$HEAD/bench/array_view/run.sh" instr "$W/velt-base" "$W/velt-head" |
  sed 's/^/array_view_/'

# Build rows.
want build || builds=()
want build && builds=(
  "build_hello|tests/golden/m1/hello.velt"
  "build_app10k|APP"
  "build_proxy_view_convert|bench/proxy/proxy_view_convert.velt"
  "build_scalar_conversion|SCALAR"
)
for b in "${builds[@]+"${builds[@]}"}"; do
  IFS='|' read -r name src <<<"$b"
  case $src in
    APP) src="$W/app/main.velt" ;;
    SCALAR) src="$W/scalar.velt" ;;
    *) src="$HEAD/$src" ;;
  esac
  for side in base head; do
    tree=$(tree_of "$side")
    target=$(target_of "$side")
    home="$W/home-$side-$name"
    rm -rf "$home"
    mkdir -p "$home"
    n=$(cd "$W" && VELT_HOME=$home VELT_STD=$tree/std instr "build-$side-$name" \
      "$target/debug/velt" build "$src" -o "$W/bin/$name-$side")
    eval "${side}_n=$n"
  done
  row "$name" "$base_n" "$head_n"
done
