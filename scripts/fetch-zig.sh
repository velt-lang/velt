#!/usr/bin/env bash
# Prints the path of the pinned zig, downloaded and checked against its SHA-256 into
# <home>/cache/zig/ if it isn't there yet. CI sets VELT_ZIG to it (.github/actions/zig), before a velt
# that could download it is built; `velt` itself downloads it with packages/vpm/src/toolchain/zig.velt,
# which the version and the checksums are read from.
#
# Usage: scripts/fetch-zig.sh <home>
set -euo pipefail

[ $# = 1 ] || { echo "usage: $0 <home>" >&2; exit 2; }
repo=$(cd "$(dirname "$0")/.." && pwd)
pins="$repo/packages/vpm/src/toolchain/zig.velt"
version=$(sed -n 's/^export const ZIG_VERSION: string = "\(.*\)";$/\1/p' "$pins")

arch=$(uname -m)
[ "$arch" = arm64 ] && arch=aarch64
case "$(uname -s)" in
    Darwin) host="$arch-macos" ext=tar.xz exe=zig ;;
    Linux) host="$arch-linux" ext=tar.xz exe=zig ;;
    *) host="$arch-windows" ext=zip exe=zig.exe ;;
esac
sha=$(sed -n "s/^ *\\[\"$host\", \"\\([0-9a-f]*\\)\"\\],\$/\\1/p" "$pins")
if [ -z "$version" ] || [ -z "$sha" ]; then
    echo "error: no zig pinned for $host in $pins" >&2
    exit 1
fi

dir="$1/cache/zig/$version"
top="zig-$host-$version"
if [ ! -f "$dir/$top/$exe" ]; then
    mkdir -p "$dir"
    # On the same drive, so that the last step is a rename.
    tmp=$(mktemp -d "$dir/.fetch-XXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    curl -fsSL --retry 3 -o "$tmp/zig.$ext" "https://ziglang.org/download/$version/$top.$ext"
    if command -v sha256sum >/dev/null 2>&1; then
        got=$(sha256sum "$tmp/zig.$ext" | cut -d' ' -f1)
    else
        got=$(shasum -a 256 "$tmp/zig.$ext" | cut -d' ' -f1)
    fi
    if [ "$got" != "$sha" ]; then
        echo "error: $top.$ext has SHA-256 $got, expected $sha" >&2
        exit 1
    fi
    if [ "$ext" = zip ]; then
        # Windows' own tar reads zip; Git Bash has GNU's, and not always unzip.
        "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -xf "$(cygpath -m "$tmp/zig.zip")" -C "$(cygpath -m "$tmp")"
    else
        tar -xJf "$tmp/zig.tar.xz" -C "$tmp"
    fi
    mv "$tmp/$top" "$dir/$top"
fi
# A path Windows programs read too.
if [ "$ext" = zip ]; then
    cygpath -m "$dir/$top/$exe"
else
    echo "$dir/$top/$exe"
fi
