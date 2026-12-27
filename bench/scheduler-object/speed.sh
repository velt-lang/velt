#!/bin/bash
# Make a separate install with the same compiler, using -O3 for the executor alone.
set -euo pipefail
source "$S/bench/pinned_zig.sh"
cd "$D"
mkdir -p hooks3
cp -a --reflink=auto install speed
VELT_HOME="$D/home3" VELT_TRIAL=B VELT_BUILD_CACHE=off IR_DIR="$D/hooks3" \
    SPEED_OBJECT=1 VELT_CLANG="$D/clang.sh" speed/bin/veltc cache hooks --out "$D/speed/lib/hooks3"
for f in speed/lib/hooks3/*/lang_hooks_sched.*; do
    cp "$f" "${f/hooks3/hooks}"
done
wc -c {install,speed}/lib/hooks/*/lang_hooks_sched.o
for f in hooks3/*.ll; do
    if grep -q 'velt_hook_sched' "$f"; then
        cat "${f%.ll}.args"
        grep -q -- '-O3' "${f%.ll}.args"
    fi
done
cmp -s install/lib/hooks/*/lang_hooks_sched.o speed/lib/hooks/*/lang_hooks_sched.o && exit 1
exit 0
