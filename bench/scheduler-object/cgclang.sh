#!/bin/bash
# Count the driver and any cc1 children but no toolchain detection or linker.
set -eu
if [[ " $* " == *" -x ir "* && " $* " == *" - "* ]]; then
    echo "$*" > "$CG_DIR/clang-$$.args"
    cat > "$CG_DIR/clang-$$.ll"
    # All measured compiles share one slot. Drain the pipe before waiting.
    exec 9>"$D/cgclang.lock"
    flock -x 9
    exec valgrind --quiet --tool=cachegrind --cache-sim=no --trace-children=yes \
        --log-file="$CG_DIR/clang-%p.log" --cachegrind-out-file="$CG_DIR/clang-%p.cg" \
        "$VELT_ZIG" clang "$@" < "$CG_DIR/clang-$$.ll"
fi
exec "$VELT_ZIG" clang "$@"
