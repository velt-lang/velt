#!/usr/bin/env bash
# Instructions retired by `velt build` with a dependency of about 2,000 files (13 MB), by where
# the dependency comes from, under cachegrind. Run it once per compiler and compare.
#
#   bench/dep_noop.sh <velt binary> <std dir> <work dir> [rows...]
#
# Rows: path-every path-one url-every url-one registry-every registry-one none,
# rebuild-registry-one rebuild-url-one rebuild-path-one (a rebuild after an edit to the program).
# Each row prints its instruction count, the lowest of three runs. The cachegrind output of each
# run stays in the work dir for cg_annotate.
set -euo pipefail

velt=$(realpath "$1")
std=$(realpath "$2")
work=$3
shift 3
rows=("$@")
if [ ${#rows[@]} -eq 0 ]; then
  rows=(none path-one path-every url-one url-every registry-one registry-every
        rebuild-path-one rebuild-url-one rebuild-registry-one)
fi
mkdir -p "$work"
work=$(realpath "$work")

export VELT_STD=$std
export VELT_HOME=$work/home
export VELT_CLANG_PROBE_LIMIT_MS=100000
unset VELT_REGISTRY VELT_LAUNCHER

# 40 directories of 50 files, each about 6.5 KB.
make_package() {
  local dir=$1
  mkdir -p "$dir/src"
  cat > "$dir/package.velt" <<'MANIFEST'
export const pkg: Package = { name: "big", version: "1.0.0" };
MANIFEST
  python3 - "$dir" <<'PY'
import os, sys
root = sys.argv[1]
filler = "// " + "x" * 76 + "\n"
lines = ["export * from \"./lib_one\";"]
for d in range(40):
    os.makedirs(f"{root}/src/d{d:02}", exist_ok=True)
    for f in range(50):
        n = d * 50 + f
        with open(f"{root}/src/d{d:02}/f{f:02}.velt", "w") as out:
            out.write(f"export function f{n}(): i64 {{ return {n}; }}\n" + filler * 80)
open(f"{root}/src/lib_one.velt", "w").write("export function one(): i64 { return 1; }\n")
open(f"{root}/src/lib.velt", "w").write("export { one } from \"./lib_one\";\n")
PY
}

program() {
  local dir=$1 how=$2
  mkdir -p "$dir/src"
  if [ "$how" = one ]; then
    cat > "$dir/src/main.velt" <<'MAIN'
import { one } from "big";
console.log(one());
MAIN
  else
    python3 - "$dir" <<'PY'
import sys
dir = sys.argv[1]
out = ["import { one } from \"big\";"]
for d in range(40):
    for f in range(50):
        n = d * 50 + f
        out.append(f"import {{ f{n} }} from \"big/d{d:02}/f{f:02}\";")
out.append("let total: i64 = one();")
out.extend(f"total += f{n}();" for n in range(2000))
out.append("console.log(total);")
open(f"{dir}/src/main.velt", "w").write("\n".join(out) + "\n")
PY
  fi
}

manifest() {
  local dir=$1 dep=$2
  cat > "$dir/package.velt" <<MANIFEST
export const pkg: Package = {
  name: "app",
  version: "1.0.0",
  dependencies: { $dep },
};
MANIFEST
}

# The tree, once: the registry and the archive hold the same files.
tree=$work/tree
if [ ! -d "$tree" ]; then
  make_package "$tree"
  (cd "$tree" && "$velt" publish >/dev/null 2>&1)
  tar -czf "$work/big.tar.gz" -C "$work" tree
fi

serve_pid=
start_server() {
  [ -n "$serve_pid" ] && return
  python3 -u -m http.server --bind 127.0.0.1 0 --directory "$work" > "$work/server.log" 2>&1 &
  serve_pid=$!
  until grep -q "Serving HTTP" "$work/server.log"; do python3 -c "import time; time.sleep(0.1)"; done
  port=$(grep -o 'port [0-9]*' "$work/server.log" | cut -d' ' -f2)
}
trap '[ -z "$serve_pid" ] || kill "$serve_pid"' EXIT

setup_row() {
  local dir=$1 source=$2 imports=$3
  mkdir -p "$dir"
  case "$source" in
    path) manifest "$dir" "big: { path: \"$tree\" }" ;;
    registry) manifest "$dir" 'big: "^1.0.0"' ;;
    url)
      start_server
      manifest "$dir" "big: { url: \"http://127.0.0.1:$port/big.tar.gz\", strip: 1, sha256: \"$(sha256sum "$work/big.tar.gz" | cut -d' ' -f1)\" }"
      ;;
    none)
      cat > "$dir/package.velt" <<'MANIFEST'
export const pkg: Package = { name: "app", version: "1.0.0" };
MANIFEST
      ;;
  esac
  if [ "$source" = none ]; then
    mkdir -p "$dir/src"
    echo 'console.log(1);' > "$dir/src/main.velt"
  else
    program "$dir" "$imports"
  fi
  (cd "$dir" && "$velt" build >/dev/null)
  # Past the stamp's racy window, then a build that writes the stamps, then one that uses them.
  python3 -c 'import time; time.sleep(4)'
  (cd "$dir" && "$velt" build >/dev/null)
}

instructions() {
  local dir=$1 row=$2 best=
  for i in 1 2 3; do
    [ "$3" = edit ] && echo "// edit $i" >> "$dir/src/main.velt"
    local out=$work/cg.$row.$i
    (cd "$dir" && valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$out" \
      "$velt" build > /dev/null 2> "$out.log")
    local n
    n=$(grep -E 'I +refs:' "$out.log" | sed -E 's/.*refs: *//; s/,//g')
    if [ -z "$best" ] || [ "$n" -lt "$best" ]; then best=$n; fi
  done
  echo "$best"
}

for row in "${rows[@]}"; do
  case "$row" in
    rebuild-*) rest=${row#rebuild-}; mode=edit ;;
    *) rest=$row; mode=noop ;;
  esac
  source=${rest%%-*}
  imports=${rest#*-}
  dir=$work/app-$rest
  [ -f "$dir/.ready" ] || { setup_row "$dir" "$source" "$imports"; touch "$dir/.ready"; }
  printf '%-24s %s\n' "$row" "$(instructions "$dir" "$row" "$mode")"
done
