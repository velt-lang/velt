#!/usr/bin/env bash
# Trial: the first program and a part of the goldens on the Android device or emulator `adb` ($1) sees.
set -euo pipefail
cd "$(dirname "$0")/.."
adb=$1
triple=x86_64-linux-android
velt=$PWD/target/debug/velt
export VELT_STD=$PWD/std
"$velt" build tests/android/hello.velt --target $triple -o hello-android
"$adb" push hello-android /data/local/tmp/velt-hello
"$adb" shell /data/local/tmp/velt-hello | tee hello.out
diff <(sed 's/arm64/x64/' tests/android/hello.out) hello.out
# A server on the device, asked from here.
"$velt" build examples/http_hello.velt --release --target $triple -o server-android
"$adb" push server-android /data/local/tmp/velt-server
"$adb" forward tcp:18080 tcp:8080
"$adb" shell 'VELT_HELLO_SECONDS=8 /data/local/tmp/velt-server' &
server=$!
for _ in $(seq 20); do
  curl -sf http://127.0.0.1:18080/json && break
  sleep 0.5
done | tee server.out
grep -q 'Hello, World!' server.out
wait $server
mkdir -p device/g
python3 scripts/android_goldens.py "$velt" "$PWD" $triple "$PWD/device" --adb "$adb" --dirs std,lang,m3,m4 --nth 5/20 --jobs 4 | tee goldens.log
# The known failure (#3005) is the only one allowed.
! grep -E '^(FAIL|BUILD)' goldens.log | grep -v ' fetch_abort_custom_reason:'
