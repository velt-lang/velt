#!/bin/bash
# Step-2 rows (arm64): each program built --release by one release velt against the base std
# (HEAD's, before the pairs layout) and the worktree's std; instructions retired (best of 3) and
# peak RSS (max of the 3 runs' maximum resident set), outputs compared.
#   rows.sh [build]   ("build": first build the release velt + runtime of the worktree)
set -u
T=/Users/andii/dev/velt/branches/map-entries
Q=/Users/andii/velt-build/s194/q
P=$Q/pairs
W=$P/rows
source /Users/andii/velt-build/s194/env.sh
cd "$T" || exit 1
mkdir -p "$W" "$P/base"
if [ "${1:-}" = build ]; then
  git ls-files 'crates/**/*.rs' | xargs touch
  cargo build --release -p veltc --bin velt -p velt_rt -p velt_rt_shared > $W/build.log 2>&1 || { tail -20 $W/build.log; exit 1; }
fi
VELT=$CARGO_TARGET_DIR/release/velt
[ -d "$P/base/std" ] || git archive HEAD std | tar -x -C "$P/base"
export VELT_BUILD_CACHE=off VELT_THREADS=1
FASTA=$Q/kn/fasta-2500000.txt
rows() {
  cat <<'LIST'
k-nucleotide|bench/benchmarks-game/k-nucleotide/main.velt|fasta
k-nucleotide_opt|bench/benchmarks-game/k-nucleotide/main_opt.velt|fasta
hashmap|bench/hashmap.velt|
set_algebra|bench/set_algebra.velt|
counted_records|bench/counted_records.velt|
typical/wordcount|bench/typical/wordcount.velt|
typical/keys|bench/typical/keys.velt|
typical/record|bench/typical/record.velt|
iter/map_iterators|bench/iter/map_iterators.velt|
map_null/bulk_plain|bench/map_null/bulk_plain.velt|
map_null/bulk_nullable|bench/map_null/bulk_nullable.velt|
map_null/bulk_half_null|bench/map_null/bulk_half_null.velt|
map_null/live_plain|bench/map_null/live_plain.velt|
map_null/live_nullable|bench/map_null/live_nullable.velt|
map_null/live_half_null|bench/map_null/live_half_null.velt|
structs/mapkey_struct|bench/structs/mapkey_struct.velt|
structs/mapkey_flat|bench/structs/mapkey_flat.velt|
structs/mapkey_class|bench/structs/mapkey_class.velt|
stdport/map_get_utf8|bench/stdport/map_get_utf8.velt|
inspect/run_map|bench/inspect/run_map.velt|
json/parse_value|bench/json/parse_value.velt|
upsert_paths/1_hits|PAIRS/map_upsert_paths.velt|args:1 10000000
upsert_paths/2_inserts|PAIRS/map_upsert_paths.velt|args:2 10000000
upsert_paths/3_hits_out|PAIRS/map_upsert_paths.velt|args:3 10000000
upsert_paths/4_inserts_out|PAIRS/map_upsert_paths.velt|args:4 10000000
rss/i64_i64|PAIRS/rss_i64_i64.velt|
rss/i64_bool|PAIRS/rss_i64_bool.velt|
rss/str_f64|PAIRS/rss_str_f64.velt|
LIST
}
printf "%-26s %14s %14s %8s %10s %10s %8s %s\n" program base_instr head_instr instr base_rss head_rss rss out
rows | while IFS='|' read -r name src input; do
  src=${src/PAIRS/$P}
  key=$(echo "$name" | tr '/' '_')
  line="$name"
  vals=()
  for side in base head; do
    std=$P/base/std; [ $side = head ] && std=$T/std
    exe=$W/$key.$side
    if ! VELT_STD=$std perl -e 'alarm shift; exec @ARGV' 900 $VELT build --release "$src" -o $exe > $exe.build 2>&1; then
      vals+=(FAIL FAIL); continue
    fi
    best=; rss=0
    for i in 1 2 3; do
      if [ "$input" = fasta ]; then
        perl -e 'setpgrp; alarm shift; exec @ARGV' 300 /usr/bin/time -l $exe < $FASTA > $exe.out 2> $exe.time
      elif [ "${input#args:}" != "$input" ]; then
        # shellcheck disable=SC2086
        perl -e 'setpgrp; alarm shift; exec @ARGV' 300 /usr/bin/time -l $exe ${input#args:} > $exe.out 2> $exe.time
      else
        perl -e 'setpgrp; alarm shift; exec @ARGV' 300 /usr/bin/time -l $exe > $exe.out 2> $exe.time
      fi
      n=$(awk '/instructions retired/ {print $1}' $exe.time)
      r=$(awk '/maximum resident set size/ {print $1}' $exe.time)
      if [ -z "$best" ] || [ "$n" -lt "$best" ]; then best=$n; fi
      [ "${r:-0}" -gt "$rss" ] && rss=$r
    done
    vals+=("$best" "$rss")
  done
  same=same
  cmp -s $W/$key.base.out $W/$key.head.out || same=DIFF
  if [ "${vals[0]}" = FAIL ] || [ "${vals[2]}" = FAIL ]; then
    printf "%-26s %14s %14s %8s %10s %10s %8s %s\n" "$name" "${vals[0]}" "${vals[2]}" - - - - "build failed"
    continue
  fi
  pi=$(awk -v a="${vals[0]}" -v b="${vals[2]}" 'BEGIN {printf "%+.2f%%", (b - a) * 100 / a}')
  pr=$(awk -v a="${vals[1]}" -v b="${vals[3]}" 'BEGIN {printf "%+.1f%%", (b - a) * 100 / a}')
  printf "%-26s %14s %14s %8s %10s %10s %8s %s\n" "$name" "${vals[0]}" "${vals[2]}" "$pi" "${vals[1]}" "${vals[3]}" "$pr" "$same"
done
