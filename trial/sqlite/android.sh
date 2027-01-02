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
# The app: started by the system under a user of its own, in its own folder, its lines in Logcat.
app() {
  "$adb" uninstall com.velt.trial > /dev/null 2>&1
  bash app/pack.sh libapp.so "$bin/${triple}29-clang" trial.apk || { failed=$((failed + 1)); return; }
  ls -l trial.apk | awk '{print "SIZE", $5, $9}'
  "$adb" install trial.apk || { failed=$((failed + 1)); return; }
  for run in "0" "1100" "2200 --ez bare true"; do
    found=${run%% *}
    echo "-- an app, $found rows before (${run#* })"
    "$adb" logcat -c || sleep 2
    "$adb" shell "am start -W -n com.velt.trial/.MainActivity ${run#"$found"}" | tail -n 3
    for _ in $(seq 60); do "$adb" logcat -d -s velt-trial:I | grep -q ENDED && break; sleep 1; done
    "$adb" logcat -d -v raw | tr -d '\r' | grep -aE "^(SQL|WHERE|TIME|ENDED|panic|Uncaught)" | tee out.txt
    bash check.sh out.txt "$found" && grep -q "^ENDED 0" out.txt || { failed=$((failed + 1)); "$adb" logcat -d -b crash | tail -n 20; }
    "$adb" shell am force-stop com.velt.trial
  done
}
for package in as-it-is phones; do
  modes=("" --release)
  if [ $package = phones ]; then
    python3 phones.py "$root/db/packages/sqlite/package.velt"
    modes=(--release)
  fi
  for mode in "${modes[@]}"; do
    echo "== $package ${mode:-debug}"
    "$velt" build $mode --target $triple -o program || { failed=$((failed + 1)); continue; }
    "$velt" build $mode --emit lib --target $triple -o libapp.so || failed=$((failed + 1))
    ls -l program libapp.so hello | awk '{print "SIZE", $5, $9}'
    for f in program libapp.so hello; do echo "GZIP $(gzip -9c $f | wc -c) $f"; done
    "$adb" push program libapp.so $on/
    runs "a program" "$on/program"
    runs "a library" "$on/host $on/libapp.so"
    app
  done
done
echo "== a library with tasks and no sqlite"
(cd "$root/tests/android/library" && "$velt" build --release --emit lib --target $triple -o "$OLDPWD/tasks.so")
echo "SIZE $(stat -c %s tasks.so) tasks.so, GZIP $(gzip -9c tasks.so | wc -c)"
echo "== headers of the package, with the NDK"
(cd "$root/db/packages/sqlite" && rm -rf tests/errors && "$velt" native headers &&
  python3 -c 'import json; print("RECORD", sorted(json.load(open("c-headers.json"))["checked"]))') || failed=$((failed + 1))
echo "failed: $failed"
[ $failed = 0 ]
