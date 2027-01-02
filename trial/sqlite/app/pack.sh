#!/usr/bin/env bash
# pack.sh <libapp.so> <x86_64 clang of the NDK> <out.apk>: the trial's app, signed with a key made here.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lib=$(realpath "$1") clang=$2 out=$3
tools=$(ls -d "$ANDROID_HOME"/build-tools/35.* | sort -V | tail -1)
platform=$(ls -d "$ANDROID_HOME"/platforms/android-35*/android.jar | head -1)
work=$(mktemp -d)
"$tools/aapt2" link -o "$work/base.apk" -I "$platform" --manifest "$here/AndroidManifest.xml"
javac -source 11 -target 11 -Xlint:-options -cp "$platform" -d "$work/classes" "$here/MainActivity.java"
"$tools/d8" --min-api 29 --lib "$platform" --output "$work" "$work"/classes/com/velt/trial/*.class
mkdir -p "$work/lib/x86_64"
cp "$lib" "$work/lib/x86_64/libapp.so"
"$clang" -shared -fPIC -O1 -Wl,-z,max-page-size=16384 -Wl,-soname,libglue.so -o "$work/lib/x86_64/libglue.so" \
  "$here/glue.c" "$work/lib/x86_64/libapp.so"
# Uncompressed: the loader maps them from the package.
(cd "$work" && zip -q base.apk classes.dex && zip -q -0 base.apk lib/x86_64/*.so)
"$tools/zipalign" -P 16 4 "$work/base.apk" "$work/aligned.apk"
keytool -genkeypair -keystore "$work/key" -storepass trial-key -alias trial -keyalg RSA -dname CN=trial -validity 30 2>/dev/null
"$tools/apksigner" sign --ks "$work/key" --ks-pass pass:trial-key --out "$out" "$work/aligned.apk"
