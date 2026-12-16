#!/usr/bin/env sh
# Install a Velt dist directory (from scripts/package.sh, or an unpacked release .tar.gz) beside
# the other installed versions (#948, https://veltlang.com/docs/tooling/platforms/): as <root>/toolchains/<version>,
# with its launcher as <root>/bin/velt. Replaces an installed copy of the same version (a rebuild).
# Does not modify PATH; prints the command to do so.
#
# Usage: scripts/install.sh <dist dir> [<root>]     (root default: ~/.velt)
#
# To use a build without installing it, link it instead: velt toolchain link dev <dist dir>.
set -eu

if [ $# -lt 1 ]; then
    echo "usage: $0 <dist dir> [<root>]" >&2
    exit 2
fi
dist=$(cd "$1" && pwd)
root=${2:-"$HOME/.velt"}

for f in bin/velt bin/veltc bin/velt-launcher lib/libvelt_support.a; do
    [ -f "$dist/$f" ] || { echo "error: $dist is not a Velt dist directory (missing $f)" >&2; exit 1; }
done
# `velt <version> (<commit> <triple>)`
version=$("$dist/bin/velt" --version | awk '{ print $2 }')
[ -n "$version" ] || { echo "error: cannot read the version of $dist/bin/velt" >&2; exit 1; }

mkdir -p "$root/toolchains" "$root/bin"
root=$(cd "$root" && pwd)
dest="$root/toolchains/$version"
staging="$root/toolchains/.$version.$$"
# A failed install leaves no partial toolchain behind.
trap 'if [ -n "$staging" ]; then rm -rf "$staging"; fi' EXIT INT TERM
rm -rf "$staging"
cp -R "$dist" "$staging"
old=
if [ -d "$dest" ]; then
    old="$root/toolchains/.$version.old.$$"
    mv "$dest" "$old"
fi
mv "$staging" "$dest"
staging=
# The new copy is in place before the old one goes. An installed release's std is read-only
# (velt's installer leaves it so): writable again first, and a copy that still won't go is
# reported, not fatal.
if [ -n "$old" ]; then
    chmod -R u+w "$old" 2>/dev/null || true
    rm -rf "$old" 2>/dev/null || printf 'warning: could not remove %s; delete it by hand\n' "$old" >&2
fi
cp "$dist/bin/velt-launcher" "$root/bin/.velt.$$"
chmod +x "$root/bin/.velt.$$"
mv -f "$root/bin/.velt.$$" "$root/bin/velt"
if [ ! -s "$root/default" ]; then
    printf '%s\n' "$version" > "$root/default"
fi

# Compile std into the build cache in the background, so a first build compiles little more than
# its own code (`velt cache warm`; a velt older than the command just declines).
"$dest/bin/velt" cache warm --background >/dev/null 2>&1 || true

echo "installed velt $version into $dest (default: $(cat "$root/default"))"
echo
echo "Add the launcher to your PATH (append this line to ~/.profile, ~/.bashrc or ~/.zshrc):"
echo "  export PATH=\"$root/bin:\$PATH\""
echo
echo "Then check the installation with:  velt doctor"
