#!/bin/bash
# Keep the compiler identity the same for warm-up, counted builds and diagnostic builds.
set -eu
if [[ -n ${IR_DIR:-} && " $* " == *" -x ir "* && " $* " == *" - "* ]]; then
    f="$IR_DIR/$$"
    cat > "$f.ll"
    if [[ -n ${SPEED_OBJECT:-} && $1 == -Os ]] && grep -q 'velt_hook_sched' "$f.ll"; then
        shift
        set -- -O3 "$@"
        # emit_parts_object sets size attributes separately from the clang flag.
        sed -i '/^attributes /s/ minsize optsize//g' "$f.ll"
        if [[ -n ${RARE_READER:-} ]]; then
            python3 "$D/rare_source.py" read "$f.ll"
        elif [[ -n ${HOT_OUT:-} ]]; then
            python3 "$D/hot.py" prep "$f.ll" "$HOT_OUT"
        elif [[ -n ${IMPORT_OUT:-} ]]; then
            if [[ -n ${FACT_READER:-} ]]; then
                python3 "$D/word.py" read "$f.ll"
            fi
            python3 "$D/imports.py" prepare "$f.ll" "$IMPORT_OUT"
        fi
    elif [[ -n ${IMPORT_LIMIT:-} ]]; then
        python3 "$D/imports.py" inject "$f.ll" "$IMPORT_IN" "$IMPORT_LIMIT"
        if [[ -n ${FACT_PROGRAM:-} ]]; then
            python3 "$D/word.py" define "$f.ll" "$FACT_PROGRAM" "${FACT_VALUE:-}"
        fi
    elif [[ -n ${HOT_IN:-} ]] && grep -qE 'velt_hook_sched_(box|start)"' "$f.ll"; then
        python3 "$D/hot.py" inject "$f.ll" "$HOT_IN"
    fi
    echo "$*" > "$f.args"
    exec "$VELT_ZIG" clang "$@" < "$f.ll"
fi
if [[ -n ${HOT_IN:-} && " $* " == *" -x ir "* && " $* " == *" - "* ]]; then
    f="$HOT_IN/$$.ll"
    cat > "$f"
    if grep -qE 'velt_hook_sched_(box|start)"' "$f"; then
        python3 "$D/hot.py" inject "$f" "$HOT_IN"
    fi
    exec "$VELT_ZIG" clang "$@" < "$f"
fi
exec "$VELT_ZIG" clang "$@"
