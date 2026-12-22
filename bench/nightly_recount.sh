#!/usr/bin/env bash
# pr-bench's second count (ci.yml, #5337): the benchmarks the first comparison found over the
# limit are counted again, NIGHTLY_RUNS times (3 by default) with the base's velt and std and with
# the head's, at once, and each of their rows in both counts files keeps the fewest instructions
# of the first count and these. Some programs' counts vary from run to run (weakmap_handlers by
# up to 7% on one build, in no order): a growth that is only that variance passes, while a growth
# the head's code makes shows in every run and still fails.
#
#   bench/nightly_recount.sh REGRESSED BASE_TSV HEAD_TSV BASE_VELT BASE_STD HEAD_VELT HEAD_STD WORK
#
# REGRESSED: the benchmarks' names, one a line (`nightly.sh --counts ... --regressed FILE`).
# BASE_TSV and HEAD_TSV are rewritten in place. WORK holds the second count's builds and logs.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
PYTHON=$(command -v python3 || command -v python)
if [ $# -ne 8 ]; then
  echo "usage: bench/nightly_recount.sh REGRESSED BASE_TSV HEAD_TSV BASE_VELT BASE_STD HEAD_VELT HEAD_STD WORK" >&2
  exit 2
fi
regressed=$1 base_tsv=$2 head_tsv=$3 base_velt=$4 base_std=$5 head_velt=$6 head_std=$7 work=$8
srcs=()
while read -r name; do
  case "$name" in
    # The check of std: every run of nightly.sh counts it.
    compile/*) ;;
    ?*) srcs+=("$ROOT/bench/$name.velt") ;;
  esac
done < "$regressed"
mkdir -p "$work"
export NIGHTLY_RUNS=${NIGHTLY_RUNS:-3} NIGHTLY_BENCHES="${srcs[*]}"
CARGO_TARGET_DIR="$work/base" VELT_STD="$base_std" "$HERE/nightly.sh" --no-node --skip-unbuilt \
  --velt "$base_velt" --out "$work/base.tsv" > /dev/null 2> "$work/base.log" &
base=$!
CARGO_TARGET_DIR="$work/head" VELT_STD="$head_std" "$HERE/nightly.sh" --no-node \
  --velt "$head_velt" --out "$work/head.tsv" > /dev/null 2> "$work/head.log" &
head=$!
status=0
wait "$base" || { echo "the base's second count failed:" >&2; tail -20 "$work/base.log" >&2; status=1; }
wait "$head" || { echo "the head's second count failed:" >&2; tail -20 "$work/head.log" >&2; status=1; }
[ "$status" = 0 ] || exit 1

# keep_fewest FIRST AGAIN: each regressed benchmark's row of FIRST becomes AGAIN's when that has
# fewer instructions.
keep_fewest() {
  "$PYTHON" - "$1" "$2" "$regressed" <<'EOF'
import sys
first, again, regressed = sys.argv[1:]
want = {l.strip() for l in open(regressed) if l.strip()}
second = {}
for line in open(again):
    row = line.rstrip("\n").split("\t")
    second[row[0]] = row
rows = []
for line in open(first):
    row = line.rstrip("\n").split("\t")
    other = second.get(row[0])
    if row[0] in want and other and int(other[1]) < int(row[1]):
        print(f"{first}: {row[0]} {row[1]} -> {other[1]}", file=sys.stderr)
        row = other
    rows.append("\t".join(row) + "\n")
with open(first, "w") as f:
    f.write("".join(rows))
EOF
}
keep_fewest "$base_tsv" "$work/base.tsv"
keep_fewest "$head_tsv" "$work/head.tsv"
