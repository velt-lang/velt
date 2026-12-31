#!/usr/bin/env bash
# Time and memory to check and build the app; caches of the app's own packages empty (std's are warm).
cd "$(dirname "$0")/../app"; . ../env.sh
row() { # name command…
  local name=$1; shift
  python3 -c '
import os, resource, subprocess, sys, time
t = time.time(); r = subprocess.run(sys.argv[2:], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
s = time.time() - t; m = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss // 1024
print(f"{sys.argv[1]:34} {s:7.2f} s  {m:5d} MB  exit {r.returncode}")' "$name" "$@"
}
touchapp() { echo "// $RANDOM$RANDOM" >> src/pages/BookList.tsx; }
cp src/pages/BookList.tsx ../out/keep.tsx
row "velt check" velt check
row "velt check, nothing changed" velt check
touchapp; row "velt check, one page changed" velt check
touchapp; row "velt build (debug)" velt build -o ../out/app-debug
touchapp; row "velt build, one page changed" velt build -o ../out/app-debug
touchapp; row "velt build --release" velt build --release -o ../out/app-r
touchapp; row "velt build --release, page changed" velt build --release -o ../out/app-r
row "browser script (esbuild)" bash build.sh browser
row "tsc --strict" ../bench/node/node_modules/.bin/tsc -p .
row "sigx server for Node (esbuild)" bash ../bench/node/build.sh list
cp ../out/keep.tsx src/pages/BookList.tsx
ls -l ../out/app-r | awk '{printf "server program %.1f MB\n", $5/1048576}'
