#!/bin/bash
# From the repository root, with D an empty work directory, S the source and OLD a 0.6.0 install.
set -euo pipefail
source "$S/bench/pinned_zig.sh"
mkdir -p "$D"/{old,new}/small "$D"/install/{bin,lib,share}
for pair in old:v0.6.0 new:HEAD; do
    tree=$D/${pair%:*}
    git -C "$S" archive "${pair#*:}" examples/{package.velt,http_hello.velt,wordfreq.velt,wordfreq.out} packages/http-server bench/chat/velt | tar -C "$tree" -x
    cp "$tree"/examples/wordfreq.velt "$tree"/small/
    printf '%s\n' 'console.log("Hello, world!");' > "$tree"/small/hello.velt
    printf '%s\n' 'import { readFile } from "velt/fs";' 'const text = await readFile("examples/wordfreq.out");' 'console.log(text);' > "$tree"/small/readfile.velt
done
git -C "$S" archive v0.6.0 packages/sqlite | tar -C "$D/old" -x
cp -a "$OLD"/lib/{velt,targets} "$D/install/lib/"
w="$D/install/share/velt/warm"
mkdir -p "$w"
cp -a "$S/share/velt/warm/server" "$w/"
for list in programs.txt all.txt; do
    while read -r p; do
        [[ -z "$p" || "$p" == '#'* ]] && continue
        cp "$S/share/velt/warm/$p" "$w/"
        basename "$p"
    done < "$S/share/velt/warm/$list" > "$w/$list"
done
mkdir -p "$D/install/packages/http-server"
cp -a "$S/packages/http-server/"{src,package.velt} "$D/install/packages/http-server/"
tar -C "$S" --exclude='*.test.velt' -cf - std | tar -C "$D/install" -xf -
cp "$CARGO_TARGET_DIR/release/velt" "$D/install/bin/veltc"
cp "$CARGO_TARGET_DIR/release/libvelt_support.a" "$D/install/lib/"
