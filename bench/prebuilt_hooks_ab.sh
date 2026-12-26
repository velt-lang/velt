#!/usr/bin/env bash
# Prebuilt hook objects A/B (Linux): release programs that link prebuilt hook objects, built by
# two commits' compilers (release velt + release runtime each), each side with a build cache of
# its own that `velt cache warm --all` fills fresh from that side's std before anything is measured, so
# both link their own prebuilt objects. For changes to how those objects are lowered or chosen
# (bench/compiler_ab.sh shares one cache between the sides). Rows: instructions (cachegrind,
# VELT_THREADS=1) of each program's run; `velt cache warm --all`'s instructions (velt's own only:
# cachegrind does not follow clang); `velt cache warm --all`'s wall time, interleaved, best of 3, each
# run on an empty cache.
#
#   bench/prebuilt_hooks_ab.sh BASE_REF HEAD_REF WORK
set -euo pipefail
BASE=${1:?base ref}; HEAD_REF=${2:?head ref}; W=${3:?work dir}
REPO=~/velt/main
PROGRAMS="json/parse_value json/parse_stringify json/build_write inspect/run_object inspect/run_quoted inspect/run_map async/await_chain async/channel_pipeline async/all_started"
mkdir -p "$W/tmp" "$W/out"
export TMPDIR=$W/tmp CARGO_INCREMENTAL=0 VELT_BUILD_STAMP=off
for v in base branch; do
  ref=$BASE; [[ $v == branch ]] && ref=$HEAD_REF
  if [ ! -x "$W/tc-$v/bin/velt" ]; then
    mkdir -p "$W/$v-src" "$W/tc-$v/bin" "$W/tc-$v/lib"
    git -C "$REPO" archive "$ref" | tar -x -C "$W/$v-src"
    (cd "$W/$v-src" && CARGO_TARGET_DIR=$W/target-$v cargo build --release -q -p veltc)
    cp "$W/target-$v/release/velt" "$W/tc-$v/bin/"
    cp "$W/target-$v/release/libvelt_support.a" "$W/tc-$v/bin/"
    rm -rf "$W/target-$v"
  fi
  echo "$v $(git -C "$REPO" rev-parse --short "$ref")"
done
for v in base branch; do
  cache=$W/cache-$v; rm -rf "$cache"; mkdir -p "$cache"
  s=$(date +%s%N)
  VELT_STD=$W/$v-src/std VELT_BUILD_CACHE=$cache valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$W/tc-$v/bin/velt" cache warm --all > "$W/out/warm-$v.log" 2>&1
  e=$(date +%s%N)
  ir=$(grep -oP 'I\s+refs:\s+\K[0-9,]+' "$W/out/warm-$v.log" | head -1 | tr -d ,)
  echo "warm $v velt-only-Ir=$ir valgrind-wall=$(( (e - s) / 1000000 ))ms"
done
for p in $PROGRAMS; do
  line="$p"
  for v in base branch; do
    exe=$W/out/$(echo "$p" | tr / _)-$v
    VELT_STD=$W/$v-src/std VELT_BUILD_CACHE=$W/cache-$v "$W/tc-$v/bin/velt" build --release \
      --backend llvm "$W/$v-src/bench/$p.velt" -o "$exe" > "$exe.build" 2>&1 || { line="$line FAIL"; continue; }
    linked=$(grep -oP 'prebuilt hooks: \K[0-9]+(?= objects linked)' "$exe.build" || echo 0)
    (cd "$W/out" && VELT_THREADS=1 timeout 1800 valgrind --vgdb=no --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file=/dev/null "$exe" < /dev/null > "$exe.out" 2> "$exe.vg") || true
    ir=$(grep -oP 'I\s+refs:\s+\K[0-9,]+' "$exe.vg" | tr -d ,)
    line="$line $ir"
  done
  same=same; cmp -s "$W/out/$(echo "$p" | tr / _)-base.out" "$W/out/$(echo "$p" | tr / _)-branch.out" || same=DIFF
  echo "$line $same"
done | tee "$W/counts.txt"
awk 'NF>=4 && $2 ~ /^[0-9]+$/ && $3 ~ /^[0-9]+$/ {printf "%-28s %15d %15d %+7.2f%% %s\n", $1, $2, $3, ($3-$2)/$2*100, $4}' "$W/counts.txt"
for i in 1 2 3; do
  for v in base branch; do
    c=$W/warm-$v-$i
    rm -rf "$c"; mkdir -p "$c"
    s=$(date +%s%N)
    VELT_STD=$W/$v-src/std VELT_BUILD_CACHE=$c "$W/tc-$v/bin/velt" cache warm --all > "$W/out/warmwall-$v-$i.log" 2>&1
    e=$(date +%s%N)
    echo "$v $(( (e - s) / 1000000 ))"
    rm -rf "$c"
  done
done | awk '{ if (!($1 in best) || $2 < best[$1]) best[$1] = $2 }
  END { printf "warm wall best of 3: base %d ms, branch %d ms (%+.2f%%)\n", best["base"], best["branch"], (best["branch"]-best["base"])/best["base"]*100 }'
