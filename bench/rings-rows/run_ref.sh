#!/bin/bash
# Instruction counts of one ref's benchmarks, by the ref's own bench/nightly.sh, with the ring programs
# of rows/rings as bench/rings (copied into the ref's tree, untracked) and bench/typical:
#   run_ref.sh <name> [<baseline name>]
# Needs build_ref.sh <name> <ref> first. Counts: /home/user/m/<name>/counts.tsv, table: table.md.
set -uo pipefail
name=$1
base=${2:-}
m=/home/user/m/$name
tree=$(cat "$m/tree")
mkdir -p "$tree/bench/rings" "$m/home"
cp /home/user/work/rows/rings/*.velt "$tree/bench/rings/"
export VELT_STD=$tree/std
export VELT_HOME=$m/home
export VELT_ZIG=/root/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
export CARGO_TARGET_DIR=$m/t
export NIGHTLY_EXTRA_DIRS="typical rings"
args=(--velt "$m/velt" --out "$m/counts.tsv" --threshold 1)
if [ -n "$base" ]; then
  args+=(--baseline "/home/user/m/$base/counts.tsv")
fi
cd "$tree" || exit 1
bench/nightly.sh "${args[@]}" > "$m/table.md" 2> "$m/nightly.log"
echo "exit $?" >> "$m/nightly.log"
