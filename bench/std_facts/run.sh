#!/usr/bin/env bash
# run.sh <program>: VELT names the compiler, VELT_STD its std. Prints whether the unit changes anything.
f=$1; b=${f%.velt}
cp "$f" "$b.mts"; timeout 20 node --experimental-strip-types --no-warnings "$b.mts" > "$b.n" 2>/dev/null; echo "exit $?" >> "$b.n"
env -u VELT_UNITS timeout 100 "$VELT" run "$f" > "$b.w" 2> "$b.we"; echo "exit $?" >> "$b.w"
VELT_UNITS=2 VELT_UNITS_KEPT_CHECK=1 timeout 200 "$VELT" run "$f" > "$b.u" 2> "$b.ue"; echo "exit $?" >> "$b.u"
cmp -s "$b.w" "$b.u" && u=same || u=UNITDIFF
[ "$(grep -c error "$b.we")" = "$(grep -c error "$b.ue")" ] && e=errors-same || e=ERRORSDIFF
cmp -s "$b.n" "$b.w" && n=node || n=node-differs
echo "$u $e $n $(basename "$b") $(grep -h -m1 -oE 'ICE.{0,120}' "$b.we" "$b.ue" | head -1)"
