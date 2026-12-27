#!/bin/bash
# Keep the driver's full icount, with the nested import probe charged separately.
set -eu
if [[ " $* " == *" -x ir "* && " $* " == *" - "* ]]; then
    f="$IR_DIR/$$"
    cat > "$f.ll"
    echo "$*" > "$f.args"
    if [[ -n ${IMPORT_LIMIT:-} ]]; then
        if ! "$ICOUNT" python3 "$D/transform.py" "$f.ll" 2> "$f.probe"; then
            cat "$f.probe" >&2
            exit 1
        fi
    fi
    exec "$VELT_ZIG" clang "$@" < "$f.ll"
fi
exec "$VELT_ZIG" clang "$@"
