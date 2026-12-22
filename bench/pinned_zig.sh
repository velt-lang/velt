# Sourced by the scripts here that build `--release` programs with a fresh `$VELT_HOME`: names the
# pinned zig in `$VELT_ZIG`, whose clang an installed velt compiles with. A velt that cargo built
# doesn't download zig, so with an empty home it warns "the pinned zig's clang can't be used" and
# takes the system's clang, another LLVM (bench/shapes: 503.6 M instructions with clang 23, 592.6 M
# with the pinned zig's 22.1.8). A `$VELT_ZIG` or `$VELT_CLANG` already set is kept.
#
#   . "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
#
# zig is downloaded once, to `$BENCH_ZIG_HOME` (default ~/.velt) as velt's own download is.
if [ -z "${VELT_ZIG:-}" ] && [ -z "${VELT_CLANG:-}" ]; then
  VELT_ZIG=$("$(dirname "${BASH_SOURCE[0]}")/../scripts/fetch-zig.sh" "${BENCH_ZIG_HOME:-$HOME/.velt}") || {
    echo "$0: no pinned zig (scripts/fetch-zig.sh failed); set VELT_ZIG or VELT_CLANG" >&2
    exit 1
  }
  export VELT_ZIG
fi
