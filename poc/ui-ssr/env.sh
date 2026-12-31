# source this: the release velt of this checkout, its std and the pinned zig (scripts/fetch-zig.sh ~/.velt).
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
export VELT_STD=$root/std VELT_SHARE=$root/share/velt PATH=${VELT_TARGET:-$root/target}/release:$PATH
export VELT_ZIG=${VELT_ZIG:-$(ls -d "$HOME"/.velt/cache/zig/*/zig-*/zig | head -1)}
