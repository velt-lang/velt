#!/bin/bash
# r.sh <file>: run with main's compiler, multi-file programs in place
cd $(dirname $1); W=/home/user/w; VELT_HOME=${VH:-$W/vh} VELT_STD=${ST:-$W/sort/std} VELT_BUILD_CACHE=off VELT_ZIG=$W/vh/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig VELT_DEBUG_ALLOC=1 timeout 60 ${TG:-$W/target}/debug/velt run $(basename $1) 2>&1 | head -${3:-12} | cut -c1-200
