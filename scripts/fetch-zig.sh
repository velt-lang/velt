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
    *)
        # The machine's own, as Windows keeps it: Git Bash is an x86_64 program on an arm64 machine too,
        # and `uname -m` says so. The emulated zig stood still at its start there now and then (#7396).
        machine=$(MSYS_NO_PATHCONV=1 reg query \
            'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' \
            /v PROCESSOR_ARCHITECTURE 2>/dev/null) || machine=
        case "$machine" in *ARM64*) arch=aarch64 ;; esac
        host="$arch-windows" ext=zip exe=zig.exe
        ;;
esac
sha=$(sed -n "s/^ *\\[\"$host\", \"\\([0-9a-f]*\\)\"\\],\$/\\1/p" "$pins")
if [ -z "$version" ] || [ -z "$sha" ]; then
    echo "error: no zig pinned for $host in $pins" >&2
    exit 1
fi

official="https://ziglang.org/download/$version"
# From zig's own list, https://ziglang.org/download/community-mirrors.txt; each serves the archives
# under their names, whatever the version.
mirrors=(https://pkg.hexops.org/zig https://zig.linus.dev/zig https://zig.chainsafe.dev)

dir="$1/cache/zig/$version"
top="zig-$host-$version"
if [ ! -f "$dir/$top/$exe" ]; then
    mkdir -p "$dir"
    # On the same drive, so that the last step is a rename.
    tmp=$(mktemp -d "$dir/.fetch-XXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    fetched=
    # ziglang.org first, tried twice; then the mirrors; then ziglang.org again however slow it is,
    # for a connection that is slow to every host.
    for from in "$official" "${mirrors[@]}" slow; do
        # Under 1 MB/s for 20 seconds is too slow: an archive is 85 to 100 MB.
        limits=(--connect-timeout 20 --speed-limit 1000000 --speed-time 20)
        case "$from" in
            "$official") limits+=(--retry 1) ;;
            slow) from=$official limits=(--connect-timeout 20 --retry 3) ;;
        esac
        url="$from/$top.$ext"
        if ! curl -fsSL "${limits[@]}" -o "$tmp/zig.$ext" "$url"; then
            echo "note: no zig from $url, or too slowly" >&2
            continue
        fi
        if command -v sha256sum >/dev/null 2>&1; then
            got=$(sha256sum "$tmp/zig.$ext" | cut -d' ' -f1)
        else
            got=$(shasum -a 256 "$tmp/zig.$ext" | cut -d' ' -f1)
        fi
        # Nothing is unpacked before this check, whichever host the archive came from.
        if [ "$got" = "$sha" ]; then
            fetched=$url
            break
        fi
        echo "note: $url has SHA-256 $got, expected $sha" >&2
    done
    if [ -z "$fetched" ]; then
        echo "error: no host gave the pinned $top.$ext" >&2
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
