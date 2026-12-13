#!/usr/bin/env bash
# Build rows of #4195: `velt build --release` of hello, the 10k-line application of
# bench/compile/scale/app.py and the sigx app (examples/apps/sigx-ssr/app), with the pinned zig's
# clang (the default) against a system clang (`$VELT_CLANG`), each with a cold build cache (empty)
# and a warm one (the same build again; the build stamp is off, so the build runs and its objects
# come from the cache). One release `velt` builds every row: only the clang differs.
#
#   bench/compile/zig_clang_rows.sh VELT SYSTEM_CLANG WORK
#
# MODE=cg (Linux, the default): instructions under cachegrind, the `velt` process and every clang
#   or zig it starts, summed (the linker, the same for both, is not counted). cachegrind doesn't
#   follow what velt starts, so clang and zig are replaced by bench/compile/cg_wrap.c, which runs
#   the real one under cachegrind: zig in WORK/home is renamed `zig.real` behind it.
# MODE=time (macOS, Windows): wall seconds, best of RUNS (default 5), the two clangs interleaved.
#
# zig comes from WORK/home (`$VELT_HOME`), downloaded by a first build, as a user's would be:
# `$VELT_ZIG` would start `zig version` on every build. Prints one line per program and cache:
# program, cache, system, zig, delta (zig against the system clang). Needs python3 (and valgrind
# for MODE=cg). VELT must be a release build (`cargo build --release -p veltc`): a build that
# warns about a debug `velt` stops the script.
set -euo pipefail
VELT=$1 SYS=$2 WORK=$3
MODE=${MODE:-cg} RUNS=${RUNS:-5}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$WORK/src" "$WORK/home" "$WORK/out"
WORK=$(cd "$WORK" && pwd)
unset VELT_ZIG VELT_CLANG
export VELT_HOME="$WORK/home" VELT_STD="$ROOT/std" VELT_BUILD_STAMP=off

printf 'function main() {\n  console.log("hello");\n}\n' > "$WORK/src/hello.velt"
[ -f "$WORK/src/app10k/main.velt" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$WORK/src/app10k" >/dev/null
# The sigx app as `pnpm install` lays it out: @sigx/velt linked into node_modules. Its Velt half
# names the repository's packages by a path that goes through that link, so `packages` sits
# beside the app as the link's path reaches it.
if [ ! -d "$WORK/src/sigx/app" ]; then
  mkdir -p "$WORK/src/sigx"
  cp -R "$ROOT/examples/apps/sigx-ssr/app" "$WORK/src/sigx/"
  mkdir -p "$WORK/src/sigx/app/node_modules/@sigx"
  ln -s "$ROOT/examples/apps/sigx-ssr/sigx-velt" "$WORK/src/sigx/app/node_modules/@sigx/velt"
  ln -s "$ROOT/packages" "$WORK/src/sigx/packages"
fi

# The program's directory and entry.
where() {
  case $1 in
    hello) echo "$WORK/src hello.velt" ;;
    app10k) echo "$WORK/src/app10k main.velt" ;;
    sigx) echo "$WORK/src/sigx/app src/server.velt" ;;
  esac
}

# build CLANG PROGRAM CACHE_DIR LOG: one release build (CLANG `zig` or a path).
build() {
  local dir entry
  read -r dir entry <<< "$(where "$2")"
  local env=(env "VELT_BUILD_CACHE=$3")
  [ "$1" = zig ] || env+=("VELT_CLANG=$1")
  (cd "$dir" && "${env[@]}" "$VELT" build "$entry" --release -o "$WORK/out/$2") > "$4" 2>&1 || {
    cat "$4" >&2
    exit 1
  }
  if grep -q "debug build of the runtime\|is a debug build\|can't be used" "$4"; then
    cat "$4" >&2
    exit 1
  fi
}

# Download zig once (and say which clang each side is).
build zig hello "$WORK/cache-warmup" "$WORK/warmup.log"
"$VELT" doctor 2>/dev/null | grep -i "clang" >&2 || true
VELT_CLANG=$SYS "$VELT" doctor 2>/dev/null | grep -i "clang" >&2 || true

# The stand-ins that count clang and zig (MODE=cg).
if [ "$MODE" = cg ]; then
  mkdir -p "$WORK/wrap" "$WORK/logs"
  wrap() { cc -O2 -DREAL="\"$1\"" -DLOGDIR="\"$WORK/logs\"" "$ROOT/bench/compile/cg_wrap.c" -o "$2"; }
  wrap "$SYS" "$WORK/wrap/clang"
  SYS=$WORK/wrap/clang
  zig=$(echo "$WORK"/home/cache/zig/*/zig-*/zig)
  [ -f "$zig.real" ] || mv "$zig" "$zig.real"
  wrap "$zig.real" "$zig"
fi

# count CLANG PROGRAM CACHE_DIR TAG: instructions of one build, velt and its clang or zig.
count() {
  local log="$WORK/cg-$4.txt"
  local dir entry
  read -r dir entry <<< "$(where "$2")"
  local env=(env "VELT_BUILD_CACHE=$3")
  [ "$1" = zig ] || env+=("VELT_CLANG=$1")
  find "$WORK/logs" -name 'cg.*' -delete
  (cd "$dir" && "${env[@]}" valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$VELT" build "$entry" --release -o "$WORK/out/$2") \
    > "$log" 2>&1 || { tail -20 "$log" >&2; exit 1; }
  if grep -q "debug build of the runtime\|is a debug build\|can't be used" "$log"; then
    cat "$log" >&2
    exit 1
  fi
  mkdir -p "$WORK/logs-$4"
  find "$WORK/logs" -name 'cg.*' -exec cp {} "$WORK/logs-$4/" \;
  find "$WORK/logs" -name 'cg.*' -exec cat {} + | cat "$log" - | grep -E "I +refs" |
    awk '{gsub(",","",$NF); s+=$NF} END {print s}'
}

# seconds CLANG PROGRAM CACHE_DIR: wall seconds of one build.
seconds() {
  local t0 t1
  t0=$(python3 -c 'import time; print(time.perf_counter())')
  build "$1" "$2" "$3" "$WORK/time.log"
  t1=$(python3 -c 'import time; print(time.perf_counter())')
  python3 -c "print(f'{$t1 - $t0:.3f}')"
}

delta() { awk -v b="$1" -v h="$2" 'BEGIN{ if (b == 0) print "n/a"; else printf "%+.2f%%", (h-b)*100/b }'; }
min() { python3 -c "import sys; print(min(float(x) for x in sys.argv[1:]))" "$@"; }

printf "program\tcache\tsystem\tzig\tdelta\n"
for p in ${PROGS:-hello app10k sigx}; do
  if [ "$MODE" = cg ]; then
    for side in sys zig; do
      clang=$SYS; [ $side = zig ] && clang=zig
      rm -rf "$WORK/cache-$side-$p"
      eval "cold_$side=\$(count \"$clang\" $p \"$WORK/cache-$side-$p\" $side-$p-cold)"
      eval "warm_$side=\$(count \"$clang\" $p \"$WORK/cache-$side-$p\" $side-$p-warm)"
    done
  else
    cs=() cz=() ws=() wz=()
    for _ in $(seq 1 "$RUNS"); do
      for side in sys zig; do
        clang=$SYS; [ $side = zig ] && clang=zig
        rm -rf "$WORK/cache-$side-$p"
        c=$(seconds "$clang" $p "$WORK/cache-$side-$p")
        w=$(seconds "$clang" $p "$WORK/cache-$side-$p")
        if [ $side = sys ]; then cs+=("$c"); ws+=("$w"); else cz+=("$c"); wz+=("$w"); fi
      done
    done
    cold_sys=$(min "${cs[@]}") cold_zig=$(min "${cz[@]}")
    warm_sys=$(min "${ws[@]}") warm_zig=$(min "${wz[@]}")
  fi
  # shellcheck disable=SC2154
  printf "%s\tcold\t%s\t%s\t%s\n" "$p" "$cold_sys" "$cold_zig" "$(delta "$cold_sys" "$cold_zig")"
  # shellcheck disable=SC2154
  printf "%s\twarm\t%s\t%s\t%s\n" "$p" "$warm_sys" "$warm_zig" "$(delta "$warm_sys" "$warm_zig")"
done
