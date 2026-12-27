#!/bin/bash
# Time just the materialized outputs of the compiler cut. Require byte-identical input.
set -eu
if [[ " $* " == *" -x ir "* && " $* " == *" - "* ]]; then
    f="$IR_DIR/$$"
    cat > "$f.in"
    if grep -q '^define void @velt_clang_check()' "$f.in"; then
        exec "$VELT_ZIG" clang "$@" < "$f.in"
    fi
    read -r n rest < <(wc -c "$f.in")
    for d in "$CUT"/"$n"-*; do
        [[ -s "$d/original" ]] || continue
        read -r p < "$d/original" || [[ -n $p ]]
        [[ $p == /* ]] || p="$D/$p"
        if cmp -s "$p" "$f.in"; then
            echo "$*" > "$f.args"
            if ! cmp -s "${p%.ll}.args" "$f.args"; then
                echo "target or optimization flags changed" >&2
                exit 75
            fi
            ln "$d/prepared.ll" "$f.ll"
            if [[ -f "$d/entry" ]]; then
                "$VELT_ZIG" clang "$@" < "$f.ll" > "$f.o"
                read -r object < "$CUT/object" || [[ -n $object ]]
                ld -r -o "$f.merged" "$f.o" "$object" @"$CUT/aliases"
                cat "$f.merged"
                exit 0
            fi
            exec "$VELT_ZIG" clang "$@" < "$f.ll"
        fi
    done
    echo "IR input differs from the planned cut" >&2
    exit 75
fi
exec "$VELT_ZIG" clang "$@"
