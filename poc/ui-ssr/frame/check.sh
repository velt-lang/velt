#!/usr/bin/env bash
# The frozen types: what must compile does, what must not is refused for the reason in its first line. About 10 seconds.
cd "$(dirname "$0")/examples"; . ../../env.sh; bad=0
velt check right/main.velt || bad=1
velt run right/target.velt | diff - right/target.txt || bad=1
declare -A why=([server_on_page]="expected ServerOut, found WebOut" [page_on_server]="expected WebOut, found ServerOut" [phone_in_window]="expected PhoneOut, found NativeOut"
  [request_everywhere]='no field `request`' [wrong_prop]="expected f64, found string" [children_not_declared]='no field `children`' [slot_value]="expected f64, found string"
  [model_type]="expected Model<string>, found Signal<f64>" [element_of_other]="found Node")
for f in wrong/*.velt; do n=$(basename $f .velt); velt check $f 2>&1 | grep -qF "${why[$n]}" || { echo "$f: not refused with: ${why[$n]}"; bad=1; }; done
../../bench/node/node_modules/.bin/tsc -p both || bad=1
grep -rnE "^(export )?let " ../reactive/src/cells.velt ../core/src ../server/src ../html/src && { echo "a variable of the module"; bad=1; }
[ $bad = 0 ] && echo "types: $(ls wrong | wc -l) wrong programs refused, the right ones compile, tsc agrees"; exit $bad
