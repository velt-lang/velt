#!/usr/bin/env bash
# check.sh <output> <rows found>: whether a run's output ($1) is what the trial expects.
set -u
bad=0
for line in "SQL journal wal version 0" "SQL found $2" "SQL rolled back" \
  "SQL added 1100 of them on another worker 100" "SQL temporary files 19999" "SQL search 1"; do
  grep -qxF "$line" "$1" || { echo "missing: $line"; bad=1; }
done
exit $bad
