#!/bin/bash
# run1.sh <program.velt>: main (debug, checking allocator), v0.6.0 and Node side by side -> <program>.out/
p=$(readlink -f "$1"); o="$p.out"; mkdir -p "$o"; W=/home/user/w
h=$(mktemp -d /home/user/w/tmp.XXXX); cd "$h"; ulimit -c 0
LIM="prlimit --as=12000000000"; T=${T:-60}; b=$(basename "$p"); cp "$p" "$h/$b"
run(){ n=$1; shift; setsid -w timeout -k 2 $T $LIM "$@" > "$o/$n" 2>&1 < /dev/null; echo "exit $?" >> "$o/$n"; }
[ -n "$NOMAIN" ] || run main env VELT_HOME=${VH:-$W/vh} VELT_STD=${ST:-$W/sort/std} VELT_ZIG=$W/vh/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig VELT_DEBUG_ALLOC=1 ${TG:-$W/target}/debug/velt run ${REL:+--release} "$h/$b"
[ -n "$NOOLD" ] || run v060 env -u VELT_STD VELT_HOME=$W/vh060 $W/v060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt run "$h/$b"
case $b in *.veltx) ;; *) cp "$p" "$h/t.mts"; (LIM=; run node node --no-warnings --experimental-transform-types "$h/t.mts");; esac
sed -i "s#$h/##g" "$o"/*
case "$h" in /home/user/w/tmp.*) rm -r "$h";; esac
