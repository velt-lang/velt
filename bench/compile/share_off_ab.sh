#!/usr/bin/env bash
# Build instructions (cachegrind, the `velt` process only: the linker is not followed) of the rows
# the off-task hub of shared promises touches (#2196 J), with two trees' velt and std:
#
#   bench/compile/share_off_ab.sh BASE_TREE HEAD_TREE [PROFILE] [WORK]
#
# Each tree must have `target/PROFILE/velt` (PROFILE: release by default). Rows: hello, the
# 10k-line application of the build-speed yardstick (app.py), a program without the executor that
# copies an array of promises (it loads std/lang/hooks/share_off.velt at head), and one that
# shares a promise on the executor. Prints `row base head change`.
set -euo pipefail
BASE=${1:?base tree}
HEAD=${2:?head tree}
PROFILE=${3:-release}
W=${4:-${TMPDIR:-/tmp}/share-off-ab}
mkdir -p "$W/app" "$W/cg" "$W/tc-base" "$W/tc-head"
# Copies, so a build in either tree during the run doesn't change what is measured.
cp "$BASE/target/$PROFILE/velt" "$W/tc-base/velt"
cp "$HEAD/target/$PROFILE/velt" "$W/tc-head/velt"
python3 "$HEAD/bench/compile/scale/app.py" 10000 "$W/app" > /dev/null
cat > "$W/promise_copy.velt" <<'VELT'
function copies(xs: Promise<number>[]): number {
  const ys = xs.slice();
  return ys.length + xs.length;
}

function main() {
  console.log(copies([]));
}
VELT
cat > "$W/promise_share.velt" <<'VELT'
async function later(n: number): Promise<number> {
  return n;
}

async function main() {
  const p = later(1);
  const q = p;
  console.log(p === q, await p, await q);
}
VELT
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
build() { # side tree row src
  local side=$1 tree=$2 row=$3 src=$4
  local home="$W/home-$side-$row"
  rm -rf "$home"
  mkdir -p "$home"
  (cd "$W" && VELT_HOME=$home VELT_STD=$tree/std valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file="$W/cg/$side-$row.out" "$W/tc-$side/velt" build "$src" -o "$W/$row-$side" \
    > /dev/null 2>&1) || echo "$side $row: velt failed" >&2
  awk '/^summary:/ { print $2 }' "$W/cg/$side-$row.out"
}
row() {
  awk -v r="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%-22s %14d %14d %+7.2f%%\n", r, b, h, (h - b) * 100 / b }'
}
for name in hello app10k promise_copy promise_share; do
  for side in base head; do
    tree=$BASE
    [[ $side == head ]] && tree=$HEAD
    case $name in
      hello) src="$tree/tests/golden/m1/hello.velt" ;;
      app10k) src="$W/app/main.velt" ;;
      *) src="$W/$name.velt" ;;
    esac
    n=$(build $side "$tree" "$name" "$src")
    eval "${side}_b=$n"
  done
  row "$name build" "$base_b" "$head_b"
done
