#!/usr/bin/env bash
# The time of a page of sigx with two compilers, without what the placement of the code adds: the same
# program built with one compiler lies 3 to 5 % apart from build to build when code nobody runs is added.
#
# usage: bench/sigx_page/layouts/rows.sh <base velt> <base std> <head velt> <head std> <work dir>
#
# Builds bn/tasks.velt four times with each compiler (`--release`, about 5 minutes each), with 0, 5, 10
# and 15 functions added before `main` (pad.py), and prints the time of a page for each build, best and median of
# RUNS (21) runs taken in turns once the machine is idle, then the mean of each compiler's medians.
# Compare the means. `W`: tasks (1), `N`: pages a task (300).
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$5; mkdir -p "$work"; work=$(realpath "$work")
velts=("$(realpath "$1")" "$(realpath "$3")") stds=("$(realpath "$2")" "$(realpath "$4")") names=(base head)
all=()
for pad in 0 5 10 15; do
  dir=$work/pad$pad
  if [ ! -d "$dir/node_modules" ]; then
    mkdir -p "$dir"
    cp -r "$here"/bn "$here"/package.* "$here"/package-lock.json "$dir/"
    (cd "$dir" && npm ci --silent)
  fi
  python3 "$here/pad.py" "$here/bn/tasks.velt" "$pad" > "$dir/bn/tasks.velt"
  for i in 0 1; do
    exe=$work/${names[$i]}$pad
    (cd "$dir" && VELT_STD=${stds[$i]} VELT_HOME=$work/home_${names[$i]} "${velts[$i]}" build --release \
      bn/tasks.velt -o "$exe" > "$exe.log" 2>&1) || { grep -m5 error "$exe.log"; exit 1; }
    # The padding is in the program: each build is larger than the one before.
    echo "${names[$i]} +$pad: $(size "$exe" | awk 'NR == 2 { print $1 }') bytes of code"
    all+=("${names[$i]}$pad")
  done
done
until [ "$(cut -d. -f1 /proc/loadavg)" = 0 ]; do sleep 5; done
rows=$work/rows.txt
: > "$rows"
for _ in $(seq "${RUNS:-21}"); do
  for v in "${all[@]}"; do
    echo "$v $(N=${N:-300} W=${W:-1} "$work/$v" | grep -oE '[0-9.]+ us')" >> "$rows"
  done
done
python3 "$here/pad.py" --sum "$rows"
