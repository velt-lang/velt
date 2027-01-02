#!/bin/bash
# body.sh <n>...: text of issues, comments count, whitespace squeezed
for n in "$@"; do jq -r --argjson n $n '.[]|select(.number==$n)|"=== #\(.number) [\(.labels|map(.name)|join(","))] c\(.comments) \(.title)\n\(.body//"")"' /home/user/iss/all.json | tr -d '\r' | grep -v '^ *$' | cut -c1-900 | head -c ${B:-2600}; echo; done
