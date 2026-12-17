#!/usr/bin/env bash
# Instructions (cachegrind) of programs that write and read 200,000 times through a record view
# (`x as Record<string, any>` of an `any`, velt_vir lower/record_view.rs), built with `--release`
# by two compilers: a class instance's field by a literal key, the same through a
# `Record<string, unknown>`, two, three and five keys built at run time in turn (the view keeps
# the last four keys its source's shape took, std/lang/hooks/any_record.velt), a record held in
# `any`, a literal key of a two-field class and object literal; and 100,000 casts each read once,
# of a one-field and a ten-field class (no write: what a cast costs). Linux only (valgrind).
#
#   bench/compile/record_view_writes_instr.sh BASE_TREE HEAD_TREE [WORK]
#
# Each tree is a checkout with its release compiler built (`cargo build --release -p veltc
# --bin velt`); each side reads its own std. Set VELT_SUPPORT_LIB to one release runtime library
# (`cargo build --release -p velt_support`) for both sides: the one users link (a debug one doubles
# what every row costs and halves the changes). Prints `<program> base=<n> head=<n> <change>`.
set -uo pipefail
base=$(cd "$1" && pwd) head=$(cd "$2" && pwd)
work=${3:-$(mktemp -d)}
mkdir -p "$work"
loop() { # <file> <record type> <class fields> <key expression>
  cat > "$work/$1.velt" <<EOF
class P {
$3
}
const x: any = new P();
const r = x as $2;
let s = 0;
for (let i = 0; i < 200000; i++) {
  const k = $4;
  r[k] = i;
  s += r[k] as number;
}
console.log(s);
EOF
}
loop literal "Record<string, any>" "  a = 0;" '"a"'
loop unknown "Record<string, unknown>" "  a = 0;" '"a"'
loop two_keys "Record<string, any>" "  k0 = 0;
  k1 = 0;" '`k${i % 2}`'
loop three_keys "Record<string, any>" "  k0 = 0;
  k1 = 0;
  k2 = 0;" '`k${i % 3}`'
loop five_keys "Record<string, any>" "  k0 = 0;
  k1 = 0;
  k2 = 0;
  k3 = 0;
  k4 = 0;" '`k${i % 5}`'
loop two_fields "Record<string, any>" "  a = 0;
  b = 0;" '"a"'
cat > "$work/object.velt" <<'EOF'
const x: any = { a: 0, b: 0 };
const r = x as Record<string, any>;
let s = 0;
for (let i = 0; i < 200000; i++) {
  r.a = i;
  s += r.a as number;
}
console.log(s);
EOF
casts() { # <file> <class fields>
  cat > "$work/$1.velt" <<EOF
class P {
$2
}
const x: any = new P();
let s = 0;
for (let i = 0; i < 100000; i++) {
  const r = x as Record<string, any>;
  s += r.a as number;
}
console.log(s);
EOF
}
casts cast_one "  a = 1;"
casts cast_ten "$(for f in a b c d e f g h i j; do echo "  $f = 1;"; done)"
cat > "$work/record.velt" <<'EOF'
const rec: Record<string, number> = { a: 0 };
const x: any = rec;
const r = x as Record<string, any>;
let s = 0;
for (let i = 0; i < 200000; i++) {
  r.a = i;
  s += r.a as number;
}
console.log(s);
EOF
run() { # <tree> <name>
  local out="$work/$2.$(basename "$1")"
  rm -f "$out"
  VELT_STD="$1/std" "$1/target/release/velt" build --release "$work/$2.velt" -o "$out" > /dev/null 2>&1
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$out" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}
for name in literal unknown two_keys three_keys five_keys record two_fields object cast_one cast_ten; do
  b=$(run "$base" "$name") h=$(run "$head" "$name")
  awk -v n="$name" -v b="$b" -v h="$h" \
    'BEGIN { printf "%-12s base=%s head=%s %+.3f%%\n", n, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
done
