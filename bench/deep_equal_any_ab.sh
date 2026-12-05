#!/usr/bin/env bash
# Instructions (cachegrind) of `deepEqual` of `Map`s and `Record`s held as `any`, for #4346's
# live `""` entry holding `undefined` (std/lang/equal/by_name.velt): 20,000 rounds of one
# comparison of two maps of 20 entries, two of 100 (compared through the name index), two of 20
# plus a live `""` entry holding `undefined`, and two `Record`s of 20. Release programs, built by
# one `velt` against the std of the tree given, so base and head differ by std only.
#
#   bench/deep_equal_any_ab.sh <label> <tree> <velt binary> [<out.tsv>]
#
# Prints `<label> <row> instr=<n>` per row, and appends them to <out.tsv> if given. Run it for
# base and head on one machine and compare.
set -eu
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

cat > "$work/deep_equal_any.velt" <<'EOF'
function map(n: number, blank: boolean): any {
  const m = new Map<string, any>();
  for (let i = 0; i < n; i++) {
    m.set("k" + i, i);
  }
  if (blank) {
    m.set("", undefined);
  }
  return m as any;
}

function record(n: number): any {
  const r: Record<string, number> = {};
  for (let i = 0; i < n; i++) {
    r["k" + i] = i;
  }
  return r as any;
}

function main(): i32 {
  const row = process.argv[2] ?? "map20";
  let a: any = map(20, false);
  let b: any = map(20, false);
  if (row == "map100") {
    a = map(100, false);
    b = map(100, false);
  } else if (row == "blank20") {
    a = map(20, true);
    b = map(20, true);
  } else if (row == "record20") {
    a = record(20);
    b = record(20);
  }
  let same = 0;
  for (let i = 0; i < 20000; i++) {
    if (deepEqual(a, b)) {
      same += 1;
    }
  }
  console.log(row, same);
  return 0;
}
EOF

"$velt" build --release -o "$work/deq" "$work/deep_equal_any.velt" >/dev/null
for row in map20 map100 blank20 record20; do
  n=$(instr "$work/deq" "$row")
  echo "$label $row instr=$n"
  echo "$label	$row	$n" >>"$out"
done
