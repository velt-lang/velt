#!/bin/bash
# Keep the compiler identity the same for warm-up, counted builds and diagnostic builds.
set -eu
if [[ -n ${IR_DIR:-} && " $* " == *" -x ir "* && " $* " == *" - "* ]]; then
    f="$IR_DIR/$$"
    cat > "$f.ll"
    if [[ -n ${SPEED_OBJECT:-} && $1 == -Os ]] && grep -q 'velt_hook_sched' "$f.ll"; then
        shift
        set -- -O3 "$@"
    fi
    echo "$*" > "$f.args"
    exec "$VELT_ZIG" clang "$@" < "$f.ll"
fi
exec "$VELT_ZIG" clang "$@"
