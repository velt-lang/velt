#!/usr/bin/env bash
# Instructions (cachegrind) of `+=` on a module-level string and on a string element of a local
# array (#3947) at 2,000 / 8,000 / 100,000 appends (pass `--quick` to skip 100,000, which a
# quadratic base takes hours over), and of the string rows, for two built trees: `--release`
# programs, each tree with its own std. Plus `velt build --release` of hello and the 10k-line app (velt only, fresh VELT_HOME,
# one thread, caches off).
#
#   bench/module_append_ab.sh [--quick] <label> <tree> <velt binary> [<out.tsv>]
#
# Prints `<label> <row> instr=<n>` per row, and appends them to <out.tsv> if given. Run it for
# base and head on one machine and compare.
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
sizes="2000 8000 100000"
if [ "${1:-}" = --quick ]; then
  sizes="2000 8000"
  shift
fi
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

cat > "$work/element_append.velt" <<'EOF'
function main(): i32 {
  const n = Number(process.argv[2] ?? "10000");
  const parts: string[] = ["", ""];
  for (let i = 0; i < n; i++) {
    parts[i % 2] += "0123456789\n";
  }
  console.log(parts[0].length + parts[1].length);
  return 0;
}
EOF
cat > "$work/module_append.velt" <<'EOF'
let s = "";
class State {
  text = "";
}
let state = new State();

function main(): i32 {
  const n = Number(process.argv[2] ?? "10000");
  for (let i = 0; i < n; i++) {
    s += "0123456789\n";
    state.text += "ab";
  }
  console.log(s.length + state.text.length);
  return 0;
}
EOF
for prog in module_append element_append; do
  "$velt" build --release "$work/$prog.velt" -o "$work/$prog" >/dev/null 2>&1
  for n in $sizes; do
    echo "$label ${prog}_$n instr=$(instr "$work/$prog" "$n")" | tee -a "$out"
  done
done

for row in bench/strings.velt bench/typical/strings.velt bench/stdport/string_methods.velt \
  bench/stdport/string_methods_long.velt bench/stdport/string_methods_wide.velt \
  bench/stdport/int_to_string.velt bench/stdport/float_to_string.velt bench/typical/tokenize.velt; do
  name=$(echo "$row" | sed 's|bench/||; s|\.velt$||')
  "$velt" build --release "$tree/$row" -o "$work/row" >/dev/null 2>&1
  echo "$label $name instr=$(instr "$work/row")" | tee -a "$out"
done

[ -f "$work/app10k/main.velt" ] || python3 "$tree/bench/compile/scale/app.py" 10000 "$work/app10k" >/dev/null
for p in "$tree/tests/golden/m1/hello.velt" "$work/app10k/main.velt"; do
  home=$(mktemp -d)
  n=$(VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_HOME="$home" \
    instr "$velt" build --release "$p" -o "$work/b")
  rm -rf "$home"
  echo "$label build_$(basename "$(dirname "$p")")_$(basename "$p" .velt) instr=$n" | tee -a "$out"
done
