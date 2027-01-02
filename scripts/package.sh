#!/usr/bin/env sh
# Build a release Velt toolchain and assemble dist/velt-<version>-<host triple>/ (+ .tar.gz).
#
# Layout (see https://veltlang.com/docs/tooling/platforms/):
#   bin/velt (packages/velt-cli)  bin/veltc (the compiler: cargo's `velt`)
#   bin/velt-launcher (packages/velt-launcher; installed as <root>/bin/velt, #948)
#   lib/libvelt_support.a  lib/NATIVE_LIBS.md
#   lib/velt/lld  lib/targets/<host>/ (the link kit)
#   lib/hooks/<host>/*.{o,manifest} (the prebuilt hook modules' objects)
#   lib/wasm32-unknown-unknown/{libvelt_support.a,libc.a} (what WebAssembly programs and Workers link)
# and the target packs dist/velt-<version>-target-<triple>.tar.gz (`velt target add`): this host's
# runtime and kit, on Linux <arch>-unknown-linux-musl's, and on x86_64 Linux wasm32-wasip1's (its
# runtime and wasi-libc, so a toolchain builds for WASI without Rust).
#   std/** (without its *.test.velt files)  share/velt/lldb/velt_lldb.py  share/velt/{warm,templates,playground}/
#   README.md  LICENSE-MIT  LICENSE-APACHE  NOTICE
#
# Usage: scripts/package.sh [--std-dir <dir>] [--skip-build] [--no-archive] [--lld <path>]
#                           [--no-bundled-linker] [--no-musl] [--profile <path>]
#   --std-dir            std sources to ship (default: <repo>/std)
#   --skip-build         reuse the existing cargo build (`velt` and the launcher are always built)
#   --no-archive         only assemble the directory
#   --lld                the lld to bundle (scripts/build-lld.sh builds one; default: build it
#                        once into $VELT_LLD_CACHE, ~/.cache/velt/lld-<LLVM version>)
#   --no-bundled-linker  ship no lld and no link kits (programs link with the system linker)
#   --no-musl            (Linux) skip the musl target pack
#   --profile            build the compiler guided by this profile (scripts/guided-build.py makes
#                        it on this machine; default: a plain build). Needs python3
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
std_dir="$repo/std"
build=1
archive=1
lld=${VELT_LLD:-}
bundled=1
musl=1
profile=
while [ $# -gt 0 ]; do
    case "$1" in
        --std-dir) std_dir=$2; shift 2 ;;
        --skip-build) build=0; shift ;;
        --no-archive) archive=0; shift ;;
        --lld) lld=$2; shift 2 ;;
        --no-bundled-linker) bundled=0; shift ;;
        --no-musl) musl=0; shift ;;
        --profile) profile=$2; [ -n "$profile" ] || { echo "error: --profile names no file" >&2; exit 2; }; shift 2 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done
target_dir=${CARGO_TARGET_DIR:-"$repo/target"}

version=$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' "$repo/Cargo.toml" | head -n 1)
host=$(rustc -vV | sed -n 's/^host: *//p')
if [ -z "$version" ] || [ -z "$host" ]; then
    echo "error: could not determine the version or host triple" >&2
    exit 1
fi

case "$host" in *linux-gnu*) ;; *) musl=0 ;; esac
musl_target="${host%%-*}-unknown-linux-musl"
# One host builds the WASI pack, which is the same for every host.
wasi=0
[ "$host" = x86_64-unknown-linux-gnu ] && wasi=1

if [ "$build" = 1 ]; then
    if [ -n "$profile" ]; then
        echo "building release velt_support + velt-kit, and veltc guided by $profile..."
        cargo build --release -p velt_support -p velt_link --manifest-path "$repo/Cargo.toml"
        python3 "$repo/scripts/guided-build.py" build "$profile"
    else
        echo "building release veltc + velt_support + velt-kit..."
        cargo build --release -p veltc -p velt_support -p velt_link --manifest-path "$repo/Cargo.toml"
    fi
    echo "building the WebAssembly runtime..."
    cargo build --release -p velt_support --target wasm32-unknown-unknown --manifest-path "$repo/Cargo.toml"
    if [ "$bundled" = 1 ] && [ "$musl" = 1 ]; then
        echo "building velt_support for $musl_target..."
        rustup target add "$musl_target"
        # cc-rs looks for <arch>-linux-musl-gcc; Debian's musl-tools installs musl-gcc.
        cc_var="CC_$(echo "$musl_target" | tr - _)"
        if ! command -v "${host%%-*}-linux-musl-gcc" >/dev/null 2>&1 && command -v musl-gcc >/dev/null 2>&1; then
            export "$cc_var=musl-gcc"
        fi
        cargo build --release -p velt_support --target "$musl_target" --manifest-path "$repo/Cargo.toml"
    fi
    if [ "$bundled" = 1 ] && [ "$wasi" = 1 ]; then
        echo "building the WASI runtime..."
        rustup target add wasm32-wasip1
        cargo build --release -p velt_support --target wasm32-wasip1 --manifest-path "$repo/Cargo.toml"
    fi
fi

release="$target_dir/release"
compiler="$release/velt"
[ -z "$profile" ] || compiler="$target_dir/guided/$host/release/velt"
wasm_rt="$target_dir/wasm32-unknown-unknown/release/libvelt_support.a"
for f in "$compiler" "$release/libvelt_support.a" "$wasm_rt"; do
    [ -f "$f" ] || { echo "error: missing build output: $f" >&2; exit 1; }
done

name="velt-$version-$host"
dist="$repo/dist"
out="$dist/$name"
rm -rf "$out"
mkdir -p "$out/bin" "$out/lib" "$out/std" "$out/share/velt/lldb" "$out/share/velt/warm"

cp "$compiler" "$out/bin/veltc"
cp "$release/libvelt_support.a" "$out/lib/"
# The archive's compiler helpers are LLVM's compiler-rt (NOTICE): its license beside it.
cp "$repo/crates/velt_link/kit/licenses/LLVM-LICENSE.txt" "$out/lib/LICENSE-LLVM.txt"
cp "$repo/crates/velt_support/NATIVE_LIBS.md" "$out/lib/"
# Where `velt` looks for it beside the toolchain (crates/velt_link: find_runtime_lib_for).
mkdir -p "$out/lib/wasm32-unknown-unknown"
cp "$wasm_rt" "$out/lib/wasm32-unknown-unknown/"
# Its allocator: wasi-libc's libc.a from rustup's copy (velt_link wasm.rs looks for it beside the
# runtime), with its licenses.
wasi_libc="$(rustc --print sysroot)/lib/rustlib/wasm32-wasip1/lib/self-contained"
cp "$wasi_libc/libc.a" "$out/lib/wasm32-unknown-unknown/"
licenses="$repo/crates/velt_link/kit/licenses"
cp "$licenses/wasi-libc-LICENSE.txt" "$out/lib/wasm32-unknown-unknown/LICENSE-wasi-libc.txt"
cp "$licenses/musl-COPYRIGHT.txt" "$out/lib/wasm32-unknown-unknown/COPYRIGHT"
cp "$licenses/LLVM-LICENSE.txt" "$out/lib/wasm32-unknown-unknown/LICENSE-LLVM.txt"
cp "$repo/editors/lldb/velt_lldb.py" "$out/share/velt/lldb/"
# What `velt new` writes, and the page `velt playground` serves.
cp -R "$repo/share/velt/templates" "$repo/share/velt/playground" "$out/share/velt/"
# The programs `velt cache warm` compiles std into the build cache with.
# (A loop over the list, not a pipe, so a missing program fails the script under `set -e`.)
for list in programs.txt all.txt; do
    for p in $(grep -v '^#' "$repo/share/velt/warm/$list"); do
        cp "$repo/share/velt/warm/$p" "$out/share/velt/warm/"
        basename "$p" >>"$out/share/velt/warm/$list"
    done
done
# Those it builds as a user's program is built (crates/veltc/src/commands/warm.rs).
cp -R "$repo/share/velt/warm/users" "$out/share/velt/warm/"
if [ -d "$std_dir" ]; then
    cp -R "$std_dir/." "$out/std/"
    # std's white-box tests (`velt test std/`, docs/internals/design/std-layout.md §9) are not
    # part of the toolchain.
    find "$out/std" -name '*.test.velt' -type f -exec rm -f {} +
    # The prebuilt hook modules' objects (docs/internals/design/std-object.md "Prebuilt hook
    # modules"): compiled by the compiler just built from the std just placed, into
    # lib/hooks/<target>, so that a first build links them without `velt cache warm`. It needs
    # clang, as that does, and a module that does not compile fails the packaging.
    env -u VELT_STD VELT_BUILD_CACHE=off "$out/bin/veltc" cache hooks --out "$out/lib/hooks"
    # The host of std's generators (veltc generate/shipped.rs), so that a first build using
    # JSON does not compile and link one.
    env -u VELT_STD VELT_BUILD_CACHE=off "$out/bin/veltc" cache generator-host --out "$out/lib/generate-host"
    # std's parsed files (velt_loader std_snapshot.rs), so that a first build does not parse std.
    env -u VELT_STD VELT_BUILD_CACHE=off "$out/bin/veltc" cache std-snapshot --out "$out/lib/std-snapshot"
    # std checked as a unit of its own (veltc driver/units_key.rs), so that a first check or build
    # does not check std. It fails where no unit comes out. Its key has the length of the executable:
    # what changes that (signing, `strip`) has to come before this.
    env -u VELT_STD VELT_BUILD_CACHE=off "$out/bin/veltc" cache std-unit --out "$out/lib/std-unit"
else
    echo "error: no std sources at $std_dir (pass --std-dir)" >&2
    exit 1
fi

cat > "$out/README.md" <<EOF
# Velt $version ($host)

Install:  get-velt.sh --archive <this .tar.gz> (an asset of every release; put the release's
          SHA256SUMS and SHA256SUMS.sig beside it, so it is checked), or
          scripts/install.sh <this directory> from a source checkout. Both install it as
          ~/.velt/toolchains/$version beside other versions, with bin/velt-launcher as
          ~/.velt/bin/velt; or run bin/velt from this directory as it is.
Then add \`~/.velt/bin\` to PATH and run \`velt doctor\`.

    velt run hello.velt
    velt new app && cd app && velt run

Layout: bin/ (the velt command, its compiler veltc, and the launcher), lib/ (runtime library linked into every program),
std/ (standard library sources), share/ (debugger scripts). Full guide:
https://veltlang.com/docs/tooling/platforms/.
EOF

cp "$repo/LICENSE-MIT" "$repo/LICENSE-APACHE" "$repo/NOTICE" "$out/"

# The bundled linker (crates/velt_link/src/bundled.rs): lld plus a link kit per target.
if [ "$bundled" = 1 ]; then
    before=$(du -sk "$out" | cut -f1)
    if [ -z "$lld" ]; then
        llvm_version=$(sed -n 's/^VERSION=${LLVM_VERSION:-\(.*\)}$/\1/p' "$repo/scripts/build-lld.sh")
        cache=${VELT_LLD_CACHE:-"$HOME/.cache/velt/lld-$llvm_version"}
        [ -x "$cache/lld" ] || "$repo/scripts/build-lld.sh" "$cache"
        lld="$cache/lld"
    fi
    mkdir -p "$out/lib/velt"
    cp "$lld" "$out/lib/velt/lld"
    cp "$repo/crates/velt_link/kit/licenses/LLVM-LICENSE.txt" "$out/lib/velt/LICENSE.txt"
    "$release/velt-kit" build --target "$host" --lld "$out/lib/velt/lld" --out "$out/lib/targets/$host"
    after=$(du -sk "$out" | cut -f1)
    echo "bundled linker: lld $(du -sk "$out/lib/velt" | cut -f1) KiB, kit $(du -sk "$out/lib/targets" | cut -f1) KiB; toolchain $before -> $after KiB"

    # Target packs (`velt target add`, https://veltlang.com/docs/tooling/platforms/): a target's runtime and link
    # kit, for toolchains on other hosts (this host's) and for musl (Linux).
    packs="$dist/packs"
    rm -rf "$packs"
    mkdir -p "$packs"
    cp -R "$out/lib/targets/$host" "$packs/$host"
    cp "$release/libvelt_support.a" "$out/lib/LICENSE-LLVM.txt" "$packs/$host/"
    if [ "$musl" = 1 ]; then
        "$release/velt-kit" build --target "$musl_target" --lld "$out/lib/velt/lld" \
            --runtime "$target_dir/$musl_target/release/libvelt_support.a" --out "$packs/$musl_target"
        cp "$repo/crates/velt_link/kit/licenses/musl-COPYRIGHT.txt" "$packs/$musl_target/COPYRIGHT"
        # libunwind.a, crtbegin.o and crtend.o are LLVM's.
        cp "$repo/crates/velt_link/kit/licenses/LLVM-LICENSE.txt" "$packs/$musl_target/LLVM-LICENSE.txt"
    fi
    if [ "$wasi" = 1 ]; then
        # No link kit (wasm-ld links it): the runtime, and wasi-libc's crt1-command.o and libc.a
        # from rustup's copy (velt_link wasm.rs looks for them beside the runtime).
        wasi_pack="$packs/wasm32-wasip1"
        mkdir -p "$wasi_pack"
        cp "$target_dir/wasm32-wasip1/release/libvelt_support.a" "$wasi_libc/crt1-command.o" \
            "$wasi_libc/libc.a" "$wasi_pack/"
        cp "$repo/crates/velt_link/kit/licenses/wasi-libc-LICENSE.txt" "$wasi_pack/LICENSE-wasi-libc.txt"
        cp "$repo/crates/velt_link/kit/licenses/musl-COPYRIGHT.txt" "$wasi_pack/COPYRIGHT"
        cp "$repo/crates/velt_link/kit/licenses/LLVM-LICENSE.txt" "$wasi_pack/LICENSE-LLVM.txt"
    fi
    for pack in "$packs"/*; do
        triple=$(basename "$pack")
        # The runtime bundles third-party crates: their notices and Velt's licenses go along.
        cp "$repo/NOTICE" "$repo/LICENSE-MIT" "$repo/LICENSE-APACHE" "$pack/"
        file="velt-$version-target-$triple.tar.gz"
        # No macOS metadata (`._*` files) in the archive.
        COPYFILE_DISABLE=1 tar -czf "$dist/$file" -C "$packs" "$triple"
        echo "target pack: $dist/$file ($(du -sk "$dist/$file" | cut -f1) KiB)"
        # The toolchain lists its packs' hashes (`velt target add` checks packs against them);
        # the release workflow replaces the list with every target's.
        (cd "$dist" && { command -v sha256sum >/dev/null && sha256sum "$file" || shasum -a 256 "$file"; }) \
            >> "$out/lib/targets/PACKS.sha256" || exit 1
    done
    rm -rf "$packs"
fi

# `velt` and the launcher, built by the toolchain they ship with: its std, its runtime and, where it has
# one, its bundled linker, as any program of a user's. On macOS the system's linker: lld takes no more than
# three copies of the unwind personality, which every codegen unit has (#4905).
linker=${VELT_LINKER:-}
case "$host" in *apple-darwin) linker=system ;; esac
# A build that fails ends the script, also in bash 3.2 (macOS's `sh`), where a failed `( … )` doesn't
# under `set -e`; and one left by an earlier packaging is never taken for this one's.
velt_program() {
    echo "building $1..."
    rm -f "$dist/programs/$2"
    (cd "$repo/packages/$1" && env -u VELT_STD -u VELT_CLI VELT_LINKER="$linker" VELT_STD_FUNCTIONS=off \
        "$out/bin/veltc" build --release -o "$dist/programs/$2") ||
        { echo "error: packages/$1 doesn't build" >&2; exit 1; }
    cp "$dist/programs/$2" "$out/bin/$2" || exit 1
}
mkdir -p "$dist/programs"
# The launcher first: once `velt` is there, the compiler asks it about packages.
velt_program velt-launcher velt-launcher
velt_program velt-cli velt

# std's functions compiled for release builds (veltc driver/std_functions.rs), with the programs of the
# repository's share/velt/warm/functions, which no toolchain needs. After velt, which fetches the pinned
# zig: its clang compiles them, as it does a user's program, whichever clang the steps before used.
env -u VELT_STD -u VELT_CLANG VELT_BUILD_CACHE=off VELT_SHARE="$repo/share/velt" \
    "$out/bin/veltc" cache std-functions --out "$out/lib/std-functions"

if [ "$archive" = 1 ]; then
    COPYFILE_DISABLE=1 tar -czf "$dist/$name.tar.gz" -C "$dist" "$name"
    echo "archive: $dist/$name.tar.gz"
fi
echo "dist:    $out"
