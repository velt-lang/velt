#!/usr/bin/env bash
# Prints the path of the pinned Chrome (its headless shell, from Chrome for Testing) for x86_64
# Linux, downloaded and checked against its SHA-256 into <home>/cache/chrome/ if it isn't there yet.
# The tests of WebAssembly programs on several threads run in it
# (crates/veltc/tests/wasm_goldens/threads_in_a_browser.rs), with VELT_BROWSER set to it: in CI by
# .github/actions/chrome. Nothing of a Velt toolchain uses it.
#
# To move to a newer version, take one from
# https://googlechromelabs.github.io/chrome-for-testing/ and the SHA-256 of its file: Google
# publishes none, so this one is of the file as it was when the version was pinned.
#
# Usage: scripts/fetch-chrome.sh <home>
set -euo pipefail

version=159.0.8154.112
sha=698e182d4e1144476a76e1453057a7cd8b4a5532270ff8813942df620b02a802

[ $# = 1 ] || { echo "usage: $0 <home>" >&2; exit 2; }
if [ "$(uname -s)-$(uname -m)" != Linux-x86_64 ]; then
    echo "error: no Chrome is pinned for $(uname -s) on $(uname -m): set VELT_BROWSER to one" >&2
    exit 1
fi

top=chrome-headless-shell-linux64
dir="$1/cache/chrome/$version"
if [ ! -f "$dir/$top/chrome-headless-shell" ]; then
    mkdir -p "$dir"
    # On the same drive, so that the last step is a rename.
    tmp=$(mktemp -d "$dir/.fetch-XXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    url="https://storage.googleapis.com/chrome-for-testing-public/$version/linux64/$top.zip"
    curl -fsSL --connect-timeout 20 --retry 3 -o "$tmp/chrome.zip" "$url"
    got=$(sha256sum "$tmp/chrome.zip" | cut -d' ' -f1)
    # Nothing is unpacked before this check.
    if [ "$got" != "$sha" ]; then
        echo "error: $url has SHA-256 $got, expected $sha" >&2
        exit 1
    fi
    unzip -q "$tmp/chrome.zip" -d "$tmp"
    mv "$tmp/$top" "$dir/$top"
fi
echo "$dir/$top/chrome-headless-shell"
