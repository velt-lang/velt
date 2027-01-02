#!/usr/bin/env bash
# Trial: velt/db/sqlite in a program and in a library on the device or emulator `adb` ($1) sees.
# What fails is said and counted; the next step runs all the same.
set -uo pipefail
cd "$(dirname "$0")"
adb=$1
triple=x86_64-linux-android
root=$(cd ../.. && pwd)
velt=$root/target/debug/velt
export VELT_STD=$root/std ANDROID_NDK_HOME=$ANDROID_NDK_LATEST_HOME
bin=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
on=/data/local/tmp/sq
failed=0
"$bin/${triple}29-clang" -O1 host.c -o host
"$velt" build --release --target $triple "$root/tests/golden/m1/hello.velt" -o hello
runs() { # what, command
  "$adb" shell "rm -rf $on/files; mkdir -p $on/files"
  for found in 0 1100; do
    echo "-- $1, $found rows before"
    "$adb" shell "cd / && SQL_DIR=$on/files timeout 120 $2; echo exit \$?" | tr -d '\r' | tee out.txt
    bash check.sh out.txt $found || failed=$((failed + 1))
  done
  "$adb" shell "ls -la $on/files"
}
"$adb" shell "mkdir -p $on"
"$adb" push host $on/host
for package in as-it-is temp-store; do
  if [ $package = temp-store ]; then
    # Temporary files in memory on Android, whose apps have no /tmp.
    python3 - "$root/db/packages/sqlite/package.velt" <<'P'
import sys
path = sys.argv[1]
text = open(path).read()
mark = '          _POSIX_THREAD_SAFE_FUNCTIONS: "1",\n        },\n'
assert text.count(mark) == 1
more = '        platforms: { android: { defines: { SQLITE_TEMP_STORE: "3" } } },\n'
open(path, "w").write(text.replace(mark, mark + more))
P
  fi
  for mode in "" --release; do
    echo "== $package ${mode:-debug}"
    "$velt" build $mode --target $triple -o app || { failed=$((failed + 1)); continue; }
    "$velt" build $mode --emit lib --target $triple -o libapp.so || failed=$((failed + 1))
    ls -l app libapp.so hello | awk '{print "SIZE", $5, $9}'
    "$adb" push app libapp.so $on/
    runs "a program" "$on/app"
    runs "a library" "$on/host $on/libapp.so"
  done
done
echo "== headers of the package, with the NDK"
(cd "$root/db/packages/sqlite" && rm -rf tests/errors && "$velt" native headers &&
  python3 -c 'import json; print("RECORD", sorted(json.load(open("c-headers.json"))["checked"]))') || failed=$((failed + 1))
echo "failed: $failed"
[ $failed = 0 ]
