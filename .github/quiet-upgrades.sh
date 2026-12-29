#!/usr/bin/env bash
set -euo pipefail

cd packages/http-server
file=tests/upgrade_memory.test.velt
# The package test above runs the parent as usual. Here run the child with
# the same settings it gets there, so its successful samples are visible.
export VELT_DEBUG_ALLOC=0 VELT_RC_STATS=1 NO_COLOR=1
sed -i '/const median =/i\    console.log("windows", windows.join(", "));' "$file"
grep -q 'console.log("windows"' "$file"
bad=0
for i in {1..20}; do
  echo "new test $i"
  VELT_THREADS=1 VELT_RESCUE=0 ../../target/debug/velt.exe test "$file" 2>&1 | tee "$RUNNER_TEMP/new-$i.log" || bad=1
  grep -q '^windows ' "$RUNNER_TEMP/new-$i.log" || bad=1
  grep -q 'test result: ok. 1 passed' "$RUNNER_TEMP/new-$i.log" || bad=1
done

# One window of 400, with the old worker settings. Report both snapshots
# and the difference per connection, even if the old assertion fails.
sed 's/const each = ((process.memoryUsage().heapUsed as number) - before) \/ 400;/const after = process.memoryUsage().heapUsed as number;\n  const each = (after - before) \/ 400;\n  console.log("old before, after, per connection", before, after, each);/' "$RUNNER_TEMP/before.velt" > "$file"
grep -q 'console.log("old before' "$file"
echo "old test"
../../target/debug/velt.exe test "$file" 2>&1 | tee "$RUNNER_TEMP/old.log" || echo 'The old test failed.'
grep -q 'old before, after, per connection' "$RUNNER_TEMP/old.log"
exit "$bad"
