#!/usr/bin/env bash
# check.sh <velt> [column of results.tsv]: programs that column has right and <velt> hasn't.
velt=$1 column=${2:-3}
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
one() {
  "$1" build "$2/programs/$4.velt" -o "$3/$4" >"$3/$4.build" 2>&1 || { echo "$4 refused"; return; }
  (ulimit -c 0; timeout 15 "$3/$4" >"$3/$4.out" 2>"$3/$4.err"; echo "rc $?" >>"$3/$4.out")
  cmp -s "$2/programs/$4.node" "$3/$4.out" && echo "$4 same" || echo "$4 differs"
}
export -f one
tail -n +2 "$here/results.tsv" | cut -f1 | xargs -P4 -I{} bash -c 'one "$@"' _ "$velt" "$here" "$out" {} | sort >"$out/now"
echo "$(grep -c ' same$' "$out/now") of $(wc -l <"$out/now") as in Node; outputs in $out"
awk -F'\t' -v c="$column" 'NR > 1 && $c == "same" { print $1 }' "$here/results.tsv" | sort |
  while read -r p; do grep "^$p " "$out/now" | grep -v ' same$'; done
