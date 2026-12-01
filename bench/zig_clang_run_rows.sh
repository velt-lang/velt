#!/usr/bin/env bash
# Run rows of #4195: the benchmarks of bench/nightly.sh built with a system clang (`$VELT_CLANG`)
# and with the pinned zig's clang (the default), by one release `velt`, and their instructions
# compared (Linux, cachegrind). Writes WORK/system.tsv and WORK/zig.tsv and prints nightly.sh's
# table of zig against the system clang. A row over the review band is printed, not fatal.
#
#   bench/zig_clang_run_rows.sh VELT SYSTEM_CLANG WORK
#
# zig comes from WORK/home (`$VELT_HOME`), downloaded on the first build, as a user's would be.
# The release runtime must sit next to VELT (`cargo build --release -p velt_rt -p velt_rt_shared`).
set -euo pipefail
VELT=$1 SYS=$2 WORK=$3
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$WORK/home"
WORK=$(cd "$WORK" && pwd)
unset VELT_ZIG VELT_CLANG
export VELT_HOME="$WORK/home"
"$VELT" doctor 2>/dev/null | grep -i clang >&2 || true
VELT_CLANG=$SYS "$HERE/nightly.sh" --velt "$VELT" --out "$WORK/system.tsv" > "$WORK/system.md"
"$HERE/nightly.sh" --velt "$VELT" --baseline "$WORK/system.tsv" --out "$WORK/zig.tsv" \
  > "$WORK/zig.md" || echo "(rows over the band: see the table)" >&2
"$VELT" doctor 2>/dev/null | grep -i clang >&2 || true
cat "$WORK/zig.md"
