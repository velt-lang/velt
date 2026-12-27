#!/bin/bash
# Make a separate install with the same compiler, using -O3 for the executor alone.
set -euo pipefail
source "$S/bench/pinned_zig.sh"
cd "$D"
arm=${1:-fast}
mkdir -p "hooks-$arm"
cp -a --reflink=auto install "$arm"
if [[ $arm == solo ]]; then python3 facts.py specialize; fi
if [[ $arm == rule ]]; then export IMPORT_OUT="$D/hooks-$arm"; fi
if [[ $arm == rare ]]; then
    python3 rare_source.py source
    export RARE_READER=1
fi
if [[ $arm == word ]]; then
    python3 word.py source
    export IMPORT_OUT="$D/hooks-$arm" FACT_READER=1
fi
if [[ $arm == hot || $arm == wide || $arm == solo ]]; then export HOT_OUT="$D/hooks-$arm"; fi
VELT_HOME="$D/home-$arm" VELT_TRIAL=B VELT_BUILD_CACHE=off IR_DIR="$D/hooks-$arm" \
    SPEED_OBJECT=1 VELT_CLANG="$D/clang.sh" "$arm/bin/veltc" cache hooks --out "$D/$arm/lib/hooks-fast"
for f in "$arm"/lib/hooks-fast/*/lang_hooks_sched.*; do
    cp "$f" "${f/hooks-fast/hooks}"
done
wc -c install/lib/hooks/*/lang_hooks_sched.o "$arm"/lib/hooks/*/lang_hooks_sched.o
for f in "hooks-$arm"/*.ll; do
    if grep -q 'velt_hook_sched' "$f"; then
        cat "${f%.ll}.args"
        grep -q -- '-O3' "${f%.ll}.args"
        if grep -qE '^attributes .*\b(minsize|optsize)\b' "$f"; then exit 1; fi
    fi
done
cmp -s install/lib/hooks/*/lang_hooks_sched.o "$arm"/lib/hooks/*/lang_hooks_sched.o && exit 1
exit 0
