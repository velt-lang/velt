#!/usr/bin/env bash
# Smoke test of an installed toolchain on a machine without a C toolchain (no cc, ld or Xcode):
# with the bundled linker forced ($VELT_LINKER=bundled), `velt doctor` reports it, a debug build of
# scripts/smoke-prebuilt.velt links the toolchain's prebuilt hook objects (lib/hooks/), a first check
# starts from its checked unit of std (lib/std-unit/), and hello and
# examples/http_hello.velt build in debug and release mode, run and answer a request; hello also
# builds for wasm32-unknown-unknown; tests/golden/std/fs_dirents.velt lists a directory with its
# entries' types, which std reads at offsets of each target's own `struct dirent` (the only run
# of them on x86-64 macOS). Extra arguments are more targets to build and run the same
# way (e.g. x86_64-unknown-linux-musl); this machine's architecture's musl target also builds with
# `--static`.
# release.yml runs it in debian:bookworm-slim and on macOS; scripts/smoke-clean.ps1 is the
# Windows counterpart. Needs bash (for /dev/tcp: slim images have no curl).
#
# Usage: scripts/smoke-clean.sh <path to velt> [<target>...]
set -euo pipefail

velt=$1
shift
repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_LINKER=bundled
# http_hello is a file of the examples package, which serves with packages/http-server: a build of
# it writes the package's target/velt. release.yml mounts the repository read-only, so it builds
# from a copy of the package and of the one it depends on.
mkdir -p "$work/src/examples" "$work/src/packages"
cp "$repo/examples/package.velt" "$repo/examples/velt.lock.json" "$repo/examples/http_hello.velt" "$work/src/examples/"
cp -R "$repo/packages/http-server" "$work/src/packages/"
chmod -R u+w "$work/src" # a copy of read-only files is read-only, and the trap must remove it
http_hello="$work/src/examples/http_hello.velt"

step() { printf '\n== %s\n' "$*"; }

# A write to a connection the server closed is an error here, not the end of the script (exit 141,
# with nothing printed).
trap '' PIPE

# One GET / to the server on port 8080: what it answers; nothing where it refuses the connection or
# drops it.
get_once() {
    { exec 3<>/dev/tcp/127.0.0.1/8080; } 2>/dev/null || return 0
    printf 'GET / HTTP/1.0\r\nHost: localhost\r\n\r\n' >&3 2>/dev/null || true
    cat <&3 2>/dev/null || true
    exec 3>&-
}

# GET / from the server on port 8080, retrying while it starts.
get() {
    local answer
    for _ in $(seq 50); do
        answer=$(get_once)
        if [ -n "$answer" ]; then
            printf '%s\n' "$answer"
            return 0
        fi
        sleep 0.1
    done
    return 1
}

run_both() { # <label> [velt build flags...]
    local label=$1
    shift
    "$velt" build "$@" "$repo/tests/golden/m1/hello.velt" -o "$work/hello"
    out=$("$work/hello")
    [ "$out" = "Hello, Velt!" ] || { echo "$label hello printed '$out'" >&2; exit 1; }
    "$velt" build "$@" "$http_hello" -o "$work/http"
    VELT_HELLO_SECONDS=3 "$work/http" >/dev/null &
    pid=$!
    body=$(get || true)
    wait "$pid"
    case "$body" in
        *"Hello, World!"*) echo "ok: $label" ;;
        *) echo "$label http_hello answered '$body'" >&2; exit 1 ;;
    esac
}

step "no C toolchain"
for tool in cc ld; do
    if command -v "$tool" >/dev/null 2>&1; then echo "note: $tool is on PATH ($(command -v "$tool")); \$VELT_LINKER=bundled keeps it unused"; fi
done
step "velt doctor"
"$velt" doctor | tee "$work/doctor"
grep -q 'linker .*bundled' "$work/doctor" || { echo "velt doctor does not report the bundled linker" >&2; exit 1; }
# The toolchain's own objects of the prebuilt std hook modules (lib/hooks/<target>/), with the
# build cache off so nothing else could hold them: a debug build links them, also where no clang
# could have compiled them. On arm64 Linux their atomics call the outline-atomics helpers, which
# the link takes from velt_support's archive (#3315).
step "prebuilt hook modules (shipped objects)"
VELT_BUILD_CACHE=off VELT_STD_OBJECT_STATS=1 "$velt" build "$repo/scripts/smoke-prebuilt.velt" \
    -o "$work/prebuilt" 2>"$work/prebuilt.stats" || { cat "$work/prebuilt.stats" >&2; exit 1; }
for module in number_digits number_parse weak; do
    grep -q "prebuilt hooks: std/lang/hooks/$module: object found (shipped)" "$work/prebuilt.stats" ||
        { cat "$work/prebuilt.stats" >&2; echo "the build did not link the toolchain's object of lang/hooks/$module" >&2; exit 1; }
done
out=$("$work/prebuilt")
[ "$out" = "1234.57 356 7" ] || { echo "smoke-prebuilt printed '$out'" >&2; exit 1; }
echo "ok: shipped objects linked"
# std checked as a unit of its own (lib/std-unit/): a first check on this machine starts from it.
# A binary changed after it was packaged (signed, stripped) would never take it, and say nothing.
step "std's checked unit (shipped)"
said=$(VELT_BUILD_CACHE="$work/unit-cache" VELT_UNITS=auto VELT_UNITS_SAY=1 \
    "$velt" check "$http_hello" 2>&1) || { echo "$said" >&2; exit 1; }
case "$said" in
*"std's unit loaded from disk"*) echo "ok: std's shipped unit loaded" ;;
*) echo "a first check did not take the toolchain's unit of std: $said" >&2; exit 1 ;;
esac
# std's functions compiled ahead (lib/std-functions/): without them a release build is right and slow, and
# made by another compiler or for another target they are found by no program.
step "std's compiled functions (shipped)"
said=$(VELT_BUILD_CACHE=off VELT_STD_FUNCTIONS_SAY=1 "$velt" build --release "$repo/scripts/smoke-functions.velt" \
    -o "$work/functions" 2>&1) || { echo "$said" >&2; exit 1; }
linked=$(printf '%s\n' "$said" | sed -n 's/^velt: std functions: \([0-9]*\) of [0-9]* linked.*/\1/p')
[ "${linked:-0}" -ge 100 ] || { echo "a release build linked ${linked:-none} of the toolchain's functions of std: $said" >&2; exit 1; }
out=$("$work/functions" "$repo/scripts/smoke-functions.velt")
[ "$out" = "read" ] || { echo "smoke-functions printed '$out'" >&2; exit 1; }
echo "ok: $linked functions linked"
# A wrong offset of `d_type` or `d_name` (std/fs/fd/darwin.velt, linux.velt) gives other names
# or types than the golden's.
step "directory entries (struct dirent's offsets)"
"$velt" build "$repo/tests/golden/std/fs_dirents.velt" -o "$work/dirents"
(cd "$work" && ./dirents) >"$work/dirents.out"
diff "$repo/tests/golden/std/fs_dirents.out" "$work/dirents.out" ||
    { echo "fs_dirents printed something else than tests/golden/std/fs_dirents.out" >&2; exit 1; }
echo "ok: directory entries"
step "debug build"
run_both debug
step "release build"
run_both release --release
# With no Rust or LLVM on the machine: the toolchain's WebAssembly runtime, compiled through the
# pinned zig, which velt downloads on first use (#2587).
step "WebAssembly (wasm32-unknown-unknown, release)"
"$velt" build --release --target wasm32-unknown-unknown "$repo/tests/golden/m1/hello.velt" -o "$work/hello.wasm"
[ "$(head -c 4 "$work/hello.wasm" | od -An -c | tr -d ' ')" = '\0asm' ] || { echo "hello.wasm is no WebAssembly module" >&2; exit 1; }
echo "ok: wasm32-unknown-unknown"
for target in "$@"; do
    step "--target $target (debug and release)"
    run_both "$target debug" --target "$target"
    run_both "$target release" --target "$target" --release
    # `--static` is this machine's architecture's musl target: the same executable, with no
    # dynamic loader named in it.
    if [ "$target" = "$(uname -m)-unknown-linux-musl" ]; then
        step "--static (release)"
        run_both "--static release" --static --release
        if grep -q 'ld-linux' "$work/http"; then
            echo "the --static build of http_hello names a dynamic loader" >&2
            exit 1
        fi
        echo "ok: --static is static"
    fi
done
