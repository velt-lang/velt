#!/bin/bash
set -euo pipefail
case " $* " in
    *" -x ir "*)
        slot="$UNIT_COUNTS/cc-$$"
        cat > "$slot.ll"
        exec "$ICOUNT" "$PINNED_ZIG" "$@" < "$slot.ll" 2> "$slot.count"
        ;;
    *) exec "$PINNED_ZIG" "$@" ;;
esac
