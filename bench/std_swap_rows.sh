#!/bin/bash
# What a std change costs: per program, the instructions of `velt build --release` with a warm
# build cache and of the built program's run (macOS `/usr/bin/time -l`), the median of RUNS
# (default 5) interleaved builds, for one velt with two std trees (std is read at compile time).
# Each std gets a home of its own, warmed by a first build that is not counted; every counted
# build is of a source of its own (a comment appended), so no build of the program itself is
# reused. PREBUILT=0 builds with `VELT_PREBUILT_HOOKS=0` (the prebuilt hook modules compiled into
# the program, as a build that finds no prebuilt object does); otherwise the warming build fills
# them (`VELT_PREBUILT_HOOKS=fill`) and the counted builds link them.
#
# usage: VELT=<release velt> WORK=<dir> bench/std_swap_rows.sh <base std> <head std> <program>...
# A program is a `.velt` file, run with arguments `a b`, or a package directory (built from inside
# it, run for two seconds: a server's start-up and idle). A file is copied beside itself, so its
# package's relative paths still resolve. Prints `<program> build|run base=<n> head=<n> <%>`.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
: "${VELT:?set VELT to a release velt}" "${WORK:?set WORK to a work directory}"
base_std=$1
head_std=$2
shift 2
RUNS=${RUNS:-5}
mkdir -p "$WORK"
if [ "${PREBUILT:-}" = 0 ]; then warm_pre=0; pre=0; else warm_pre=fill; pre=; fi
med() { sort -n | awk '{a[NR]=$1} END {print a[int((NR+1)/2)]}'; }
instr() { awk '/instructions retired/ {print $1}'; }

# copy <program> <tag>: a copy of the program with `// <tag>` appended; sets DIR and FILE.
copy() {
  if [ -d "$1" ]; then
    DIR="$1.rows-$2"
    rsync -a --delete --exclude .velt "$1/" "$DIR/"
    echo "// $2" >> "$DIR/src/main.velt"
    FILE=
  else
    DIR=$(dirname "$1")
    FILE="$DIR/$(basename "$1" .velt).rows-$2.velt"
    cp "$1" "$FILE"
    echo "// $2" >> "$FILE"
  fi
}

# build <std> <home> <prebuilt> <out>: one release build of DIR/FILE; prints its instructions.
build() {
  (cd "$DIR" && VELT_HOME=$2 VELT_STD=$1 VELT_PREBUILT_HOOKS=$3 \
    /usr/bin/time -l "$VELT" build --release $FILE -o "$4" 2>&1 >/dev/null | instr)
}

# run <program> <binary>: the instructions of one run.
run() {
  if [ -d "$1" ]; then
    /usr/bin/time -l perl -e 'setpgrp; alarm shift; exec @ARGV' 2 "$2" 2>&1 >/dev/null | instr
  else
    perl -e 'setpgrp; alarm shift; exec @ARGV' 60 /usr/bin/time -l "$2" a b 2>&1 >/dev/null | instr
  fi
}

# clean: the copy made by `copy`.
clean() {
  if [ -n "$FILE" ]; then
    rm -f -- "$FILE"
  else
    case "$DIR" in *.rows-*) rm -rf -- "$DIR" ;; esac
  fi
}

for prog in "$@"; do
  name=$(basename "$prog" .velt)
  for s in base head; do
    std=$base_std
    [ $s = head ] && std=$head_std
    mkdir -p "$WORK/home-$s"
    copy "$prog" warm
    build "$std" "$WORK/home-$s" $warm_pre "$WORK/warm" > /dev/null
    clean
    : > "$WORK/$name.build.$s"
    : > "$WORK/$name.run.$s"
  done
  for i in $(seq 1 "$RUNS"); do
    for s in base head; do
      std=$base_std
      [ $s = head ] && std=$head_std
      copy "$prog" "$s-$i"
      build "$std" "$WORK/home-$s" "$pre" "$WORK/$name.$s" >> "$WORK/$name.build.$s"
      clean
      (cd "$WORK" && run "$prog" "$WORK/$name.$s") >> "$WORK/$name.run.$s"
    done
  done
  for kind in build run; do
    a=$(med < "$WORK/$name.$kind.base")
    b=$(med < "$WORK/$name.$kind.head")
    awk -v n="$name" -v k=$kind -v a="$a" -v b="$b" \
      'BEGIN { printf "%s %s base=%d head=%d %+.2f%%\n", n, k, a, b, (b - a) * 100 / a }'
  done
done
