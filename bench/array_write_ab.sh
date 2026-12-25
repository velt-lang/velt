#!/usr/bin/env bash
# Instructions (cachegrind) of rows whose loops store array elements, for #1526's write at the
# length (`xs[i] = v` tests `i == length` where its bounds check fails), for two built
# trees: `--release` and debug programs, each tree with its own std. Plus `velt build --release`
# of hello and the 10k-line app (velt only, fresh VELT_HOME, one thread, caches off).
#
#   bench/array_write_ab.sh <label> <tree> <velt binary> [<out.tsv>]
#
# Prints `<label> <row> <mode> instr=<n>` per row, and appends them to <out.tsv> if given. Run it
# for base and head on one machine and compare.
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
label=$1
tree=$(cd "$2" && pwd)
velt=$3
out=${4:-/dev/null}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_STD="$tree/std"

instr() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}

cat > "$work/append_at_length.velt" <<'EOF'
function main(): i32 {
  const n = Number(process.argv[2] ?? "100000");
  const xs: number[] = [];
  for (let i = 0; i < n; i++) {
    xs[xs.length] = i;
  }
  let s = 0;
  for (let i = 0; i < n; i++) {
    xs[i] = xs[i] * 2;
    s += xs[i];
  }
  console.log(s);
  return 0;
}
EOF

# A push loop, then a loop whose store may append, of an array a function is given (#4064's
# `plain` loop, bench/compile/frozen_array_instr.sh): the push loop must keep the array's header
# in registers (#4109's review).
cat > "$work/push_then_store.velt" <<'EOF'
function fill(xs: number[], n: number): number {
  let s = 0;
  for (let r = 0; r < 200; r++) {
    xs.length = 0;
    for (let i = 0; i < n; i++) {
      xs.push(i);
    }
    for (let i = 0; i < n; i++) {
      xs[i] = xs[i] * 2 + r;
    }
    while (xs.length > n / 2) {
      s += xs.pop() ?? 0;
    }
  }
  return s;
}
const xs: number[] = [];
console.log(fill(xs, 5000));
EOF

# The same loops with the store loop running one past the pushed length, so an append stays a
# call (#4109's second review): of a plain array, of one the program shares (counted), and of a
# frozen one's type (each write tests the frozen mark, which must still leave the loops).
for kind in plain2 boxed2 frozen2; do
  {
    echo 'const table: number[] = [1, 2, 3];'
    [ "$kind" = frozen2 ] && echo 'Object.freeze(table);'
    [ "$kind" = boxed2 ] && echo 'const shared = { a: table, b: table };'
    cat <<'EOF'
function fill(xs: number[], n: number, m: number): number {
  let s = 0;
  for (let r = 0; r < 200; r++) {
    xs.length = 0;
    for (let i = 0; i < n; i++) {
      xs.push(i);
    }
    for (let i = 0; i < m; i++) {
      xs[i] = i < xs.length ? xs[i] * 2 + r : r;
    }
    while (xs.length > n / 2) {
      s += xs.pop() ?? 0;
    }
  }
  return s;
}
const xs: number[] = [];
console.log(fill(xs, 5000, 5001), table.length, Object.isFrozen(table));
EOF
  } > "$work/store_past_$kind.velt"
done

for row in bench/ops/matmul_index.velt bench/ops/dot_number.velt bench/typical/sortcmp.velt \
  bench/typical/grid.velt bench/typical/graph.velt bench/typical/trees.velt bench/nbody.velt \
  bench/stdport/base64.velt bench/hashmap.velt "$work/append_at_length.velt" \
  "$work/push_then_store.velt" "$work/store_past_plain2.velt" "$work/store_past_boxed2.velt" \
  "$work/store_past_frozen2.velt"; do
  case $row in /*) path=$row ;; *) path=$tree/$row ;; esac
  name=$(basename "$row" .velt)
  for mode in release debug; do
    flag=""
    [ "$mode" = release ] && flag="--release"
    VELT_BUILD_CACHE=off "$velt" build $flag "$path" -o "$work/row" >/dev/null 2>&1
    echo "$label $name $mode instr=$(instr "$work/row")" | tee -a "$out"
  done
done

python3 "$tree/bench/compile/scale/app.py" 10000 "$work/app10k" >/dev/null
for p in "$tree/tests/golden/m1/hello.velt" "$work/app10k/main.velt"; do
  home=$(mktemp -d)
  n=$(VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_HOME="$home" \
    instr "$velt" build --release "$p" -o "$work/b")
  rm -rf "$home"
  echo "$label build_$(basename "$(dirname "$p")")_$(basename "$p" .velt) release instr=$n" | tee -a "$out"
done
