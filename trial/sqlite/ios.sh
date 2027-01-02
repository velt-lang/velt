#!/usr/bin/env bash
# Trial: velt/db/sqlite in an app and in a library in the iOS simulator $1. What fails is said and counted.
set -uo pipefail
cd "$(dirname "$0")"
device=$1
triple=aarch64-apple-ios-sim
root=$(cd ../.. && pwd)
velt=$root/target/debug/velt
export VELT_STD=$root/std
failed=0
"$velt" build --release --target $triple "$root/tests/golden/m1/hello.velt" -o hello
turn=0
for mode in "" --release; do
  echo "== ${mode:-debug}"
  turn=$((turn + 1))
  name=Sql$turn
  "$velt" build $mode --target $triple -o $name || { failed=$((failed + 1)); continue; }
  "$velt" build $mode --emit staticlib --target $triple -o libapp.a || failed=$((failed + 1))
  ls -l $name hello | awk '{print "SIZE", $5, $9}'
  python3 "$root/scripts/ios-app.py" $name $name.app --id "com.example.$name"
  xcrun simctl install "$device" $name.app
  for found in 0 1100; do
    echo "-- an app, $found rows before"
    rm -f "$PWD/out.txt"
    xcrun simctl launch --stdout="$PWD/out.txt" --stderr="$PWD/err.txt" "$device" "com.example.$name"
    for _ in $(seq 60); do grep -q "^TIME" out.txt 2>/dev/null && break; sleep 1; done
    cat out.txt err.txt
    bash check.sh out.txt $found || failed=$((failed + 1))
    sleep 2
  done
  data=$(xcrun simctl get_app_container "$device" "com.example.$name" data) && ls -la "$data/Documents"
  xcrun --sdk iphonesimulator clang -target arm64-apple-ios17.4-simulator -DLINKED -o host host.c libapp.a \
    -framework CoreFoundation || failed=$((failed + 1))
  rm -rf files && mkdir files
  for found in 0 1100; do
    echo "-- a library, $found rows before"
    SIMCTL_CHILD_SQL_DIR="$PWD/files" xcrun simctl spawn "$device" "$PWD/host" | tee out.txt
    bash check.sh out.txt $found || failed=$((failed + 1))
  done
  echo "-- for a device: linked only"
  "$velt" build $mode --target aarch64-apple-ios -o device &&
    xcrun vtool -show-build device | grep -E "platform|minos" || failed=$((failed + 1))
  nm -u device | grep -E "dlopen|system$|fork|popen" || true
done
echo "== headers of the package, with Xcode"
(cd "$root/db/packages/sqlite" && rm -rf tests/errors && "$velt" native headers &&
  python3 -c 'import json; print("RECORD", sorted(json.load(open("c-headers.json"))["checked"]))') || failed=$((failed + 1))
echo "failed: $failed"
[ $failed = 0 ]
