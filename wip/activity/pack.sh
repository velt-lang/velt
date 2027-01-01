#!/usr/bin/env bash
# The trial's app package from libapp.so ($1) for one ABI ($2), signed with a key made here: $3.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lib=$1 abi=$2 out=$3
tools=$(echo "$ANDROID_HOME"/build-tools/35.0.1)
platform=$ANDROID_HOME/platforms/android-35/android.jar
work=$(mktemp -d)
"$tools/aapt2" link -o "$work/base.apk" -I "$platform" --manifest "$here/AndroidManifest.xml"
javac -source 11 -target 11 -Xlint:-options -cp "$platform" -d "$work/classes" "$here"/java/com/velt/trial/*.java
"$tools/d8" --min-api 29 --lib "$platform" --output "$work" "$work"/classes/com/velt/trial/*.class
mkdir -p "$work/lib/$abi"
cp "$lib" "$work/lib/$abi/libapp.so"
# The library uncompressed (-0), so that the loader maps it from the package.
(cd "$work" && zip -q base.apk classes.dex && zip -q -0 base.apk "lib/$abi/libapp.so")
"$tools/zipalign" -P 16 4 "$work/base.apk" "$work/aligned.apk"
"$tools/zipalign" -c -P 16 4 "$work/aligned.apk"
keytool -genkeypair -keystore "$work/key" -storepass trial-key -alias trial -keyalg RSA -dname CN=trial -validity 30
"$tools/apksigner" sign --ks "$work/key" --ks-pass pass:trial-key --out "$out" "$work/aligned.apk"
