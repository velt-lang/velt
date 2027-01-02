#!/bin/bash
python3 -c "
import json
for n,m in json.load(open('fix.json')): print(n,m or 'null')" | while read n m; do gh api -X PATCH repos/velt-lang/velt/issues/$n -F milestone=$m --jq .number >/dev/null 2>>ms.err || sleep 15; printf '%s\t%s\n' $n $m >> ms.log; sleep 0.7; done
