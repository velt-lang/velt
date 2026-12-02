#!/usr/bin/env bash
# The golden harness on the goldens of LIST (paths below tests/golden), before and after the
# harness fills std's prebuilt hook objects (#4182): `VELT_PREBUILT_HOOKS=on` (look up, fill
# nothing: the harness before) against it unset (the harness sets `fill`), interleaved, each run
# with a fresh build cache. Prints wall and CPU (user + sys) seconds per run.
#
#   harness_ab.sh REPO LIST WORK [ROUNDS=2] [JOBS=4]
set -u
REPO=$1
LIST=$2
W=$3
ROUNDS=${4:-2}
JOBS=${5:-4}
mkdir -p "$W"
cd "$REPO" || exit 1
names=$(sed 's/\.velt$//' "$LIST" | paste -sd, -)
export VELT_GOLDEN="$names" VELT_GOLDEN_JOBS=$JOBS
cargo test -p veltc --test golden --no-run -q 2>/dev/null
TIMEFORMAT='wall %R user %U sys %S'
for _ in $(seq "$ROUNDS"); do
  for v in on unset; do
    cache=$W/cache-$v
    [ -e "$cache" ] && rm -rf "$cache"
    if [ "$v" = on ]; then hooks=(env VELT_PREBUILT_HOOKS=on); else hooks=(env -u VELT_PREBUILT_HOOKS); fi
    echo "== $v"
    { time "${hooks[@]}" VELT_BUILD_CACHE="$cache" cargo test -p veltc --test golden -q -- golden \
      --exact >"$W/$v.log" 2>&1; } 2>&1
    grep -E "test result" "$W/$v.log" | tail -1
  done
done
