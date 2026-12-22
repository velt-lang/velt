#!/bin/bash
Z="/root/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig clang"
case " $* " in *" -c "*) t=$(mktemp); cat > $t; [ -n "$SUBST" ] && grep -q 'i32 @"velt_main"() #' $t && t=$SUBST; exec $Z "$@" $EXTRA < $t;; esac
exec $Z "$@"
