#!/usr/bin/env bash
# Mutex waiting A/B (Linux or macOS): fairness and throughput of two commits' `Mutex`, by wall
# clock, interleaved, so run it twice: on a quiet machine and on a loaded one.
#
#   bench/shared/lock_wait_ab.sh BASE_REF HEAD_REF [WORK]
#
# Exports both refs with `git archive` to WORK/base-src and WORK/head-src, builds each tree's
# velt and runtime (release), then builds bench/shared/lock_fair.velt and lock_mix_tiny.velt (with
# OPS operations per task, default 1000000) with each. The runs go base, head, base2 in turn, REPS
# times (default 15); base2 is base's programs again, so its distance from base is the noise.
#   fair <side> h=<hold>/k=<hogs>: lock_fair.velt, VELT_THREADS=12; total and longest wait (ms) of
#     the task that takes the lock 300 times while <hogs> tasks keep taking it.
#   tp <side> k=<tasks>: lock_mix_tiny.velt mutex <tasks> 50, VELT_THREADS=8; M operations/s.
# Prints the load before and after, then a median per row (and the best throughput).
# STAGE=build stops after the builds, STAGE=run runs what they built (build while the machine is
# busy, measure once it is quiet). WORK defaults to $CARGO_TARGET_DIR/lock-wait-ab. Needs: cargo,
# a C linker, git.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
BASE=${1:?base ref}
HEAD_REF=${2:?head ref}
W=${3:-${CARGO_TARGET_DIR:-$ROOT/target}/lock-wait-ab}
REPS=${REPS:-15}
OPS=${OPS:-1000000}
mkdir -p "$W/tmp" "$W/run"
export TMPDIR=$W/tmp CARGO_INCREMENTAL=0
R=$W/run
sed "s/^const N: i64 = .*;/const N: i64 = $OPS;/" "$ROOT/bench/shared/lock_mix_tiny.velt" > "$R/lms.velt"
cp "$ROOT/bench/shared/lock_fair.velt" "$R/fair.velt"

for v in base head; do
  [[ ${STAGE:-} == run ]] && break
  ref=$BASE; [[ $v == head ]] && ref=$HEAD_REF
  rm -rf "$W/$v-src"; mkdir -p "$W/$v-src"
  git -C "$ROOT" archive "$ref" | tar -x -C "$W/$v-src"
  (cd "$W/$v-src" && CARGO_TARGET_DIR=$W/target-$v cargo build --release -q -p veltc --bin velt &&
    CARGO_TARGET_DIR=$W/target-$v cargo build --release -q $(ls -d crates/velt_rt crates/velt_rt_shared crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |'))
  for p in fair lms; do
    VELT_STD=$W/$v-src/std VELT_BUILD_CACHE=$W/cache-$v "$W/target-$v/release/velt" build --release \
      "$R/$p.velt" -o "$R/$p.$v"
  done
done
for p in fair lms; do cp "$R/$p.base" "$R/$p.base2"; done
[[ ${STAGE:-} == build ]] && exit 0

SIDES="base head base2"
echo "start: $(uptime)"
for h in 500 5000; do for k in 4 8; do for _ in $(seq "$REPS"); do for s in $SIDES; do
  echo "fair $s h=$h/k=$k $(VELT_THREADS=12 "$R/fair.$s" "$k" "$h")"
done; done; done; done > "$R/fair.txt"
for k in 1 4 8 16; do for _ in $(seq "$REPS"); do for s in $SIDES; do
  echo "tp $s k=$k $(VELT_THREADS=8 "$R/lms.$s" mutex "$k" 50)"
done; done; done > "$R/tp.txt"
echo "end: $(uptime)"
awk 'function med(s,  n,a,i,j,t){n=split(s,a," ");for(i=1;i<=n;i++)for(j=i+1;j<=n;j++)if(a[j]+0<a[i]+0){t=a[i];a[i]=a[j];a[j]=t}return a[int((n+1)/2)]}
function best(s,  n,a,i,b){n=split(s,a," ");b=a[1];for(i=2;i<=n;i++)if(a[i]+0>b+0)b=a[i];return b}
/^fair/{k=$3" "$2; T[k]=T[k]" "$4; M[k]=M[k]" "$6; next} /^tp/{P[$3" "$2]=P[$3" "$2]" "$NF}
END{for(k in T)print "fair",k,"median total ms",med(T[k]),"median longest ms",med(M[k]); for(k in P)print "tp",k,"median Mop/s",med(P[k]),"best",best(P[k])}' \
  "$R/fair.txt" "$R/tp.txt" | sort
