#!/usr/bin/env bash
# Trial: a library in a host that loads it late, and what a program's log entries look like, on the
# Android device or emulator `adb` ($1) sees.
set -euo pipefail
cd "$(dirname "$0")/.."
adb=$1
triple=x86_64-linux-android
velt=$PWD/target/debug/velt
export VELT_STD=$PWD/std
ndk=$(echo "$ANDROID_NDK_LATEST_HOME"/toolchains/llvm/prebuilt/*/bin)
on=/data/local/tmp
failed=0
"$velt" build tests/android/hello.velt --target $triple -o hello-android
"$adb" push hello-android $on/velt-hello
"$adb" shell $on/velt-hello | tee hello.out
diff <(sed 's/arm64/x64/' tests/android/hello.out) hello.out || failed=1

"$ndk/${triple}29-clang" -O1 tests/android/library/host.c -o host
"$adb" push host $on/velt-host
for mode in "" --release; do
  echo "== the library ${mode:-debug}"
  (cd tests/android/library && "$velt" build $mode --emit lib --target $triple -o "$OLDPWD/libapp.so")
  "$ndk/llvm-readelf" -d -l libapp.so | grep -E "FLAGS|TLS|LOAD|SONAME|NEEDED"
  "$ndk/llvm-readelf" -r libapp.so | grep -E "TPOFF|TLSDESC|DTPMOD" | awk '{print $3}' | sort | uniq -c || true
  "$adb" push libapp.so $on/libapp.so
  for turn in $(seq 20); do
    timeout 60 "$adb" shell "$on/velt-host $on/libapp.so; echo code \$?" > host.txt || true
    diff host.txt <(cat tests/android/library/host.out; echo "code 0") || { failed=1; break; }
  done
  echo "$turn runs"
done
"$adb" logcat -d -b crash | tail -40

for mode in "" --release; do
  echo "== the log ${mode:-debug}"
  name=velt-log${mode#-}
  "$velt" build $mode --target $triple trial/log.velt -o log-android
  "$adb" push log-android $on/$name
  "$adb" logcat -c || sleep 2 # the entries have a name of their own besides
  "$adb" shell "$on/$name > /dev/null 2> /dev/null; echo code \$?"
  sleep 2
  "$adb" logcat -d -v brief | grep -a LOG > log.txt || true
  cut -c1-200 log.txt
  for text in "LOG one line" "LOG two" "LOG lines" "LOG the long line's end" "LOG an error" "LOG the uncaught end"; do
    grep -qF "$text" log.txt || { echo "not in the log: $text"; failed=1; }
  done
  grep -qE "^I/.*LOG one line" log.txt && grep -qE "^E/.*LOG an error" log.txt || { echo "the entries' kinds"; failed=1; }
done
exit $failed
