#!/bin/bash
# ms.sh <res file>...: milestone 10 on MUST, 11 on LATER; logged, so a second run goes on
touch ms.log; cat "$@" | while IFS=$'\t' read -r n c rest; do case $c in MUST) m=10;; LATER) m=11;; *) continue;; esac
grep -q "^$n	$m$" ms.log && continue
if gh api -X PATCH repos/velt-lang/velt/issues/$n -F milestone=$m --jq .number >/dev/null 2>>ms.err; then printf '%s\t%s\n' $n $m >> ms.log; else sleep 20; fi; sleep 0.8; done
