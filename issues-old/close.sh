#!/bin/bash
# close.sh <n> <file> [not_planned]: comment + close, logged
n=$1; r=${3:-completed}; grep -q "^$n	" closed.log 2>/dev/null && { echo "$n already"; exit; }
grep -qiE '\bagent\b|session|coordinator|C:/|D:/|scratchpad|/home/user' "$2" && { echo "$n: words!"; exit 1; }
grep -q 'crew -->' "$2" || printf '\n<!-- crew -->\n' >> "$2"
gh api repos/velt-lang/velt/issues/$n/comments -F body=@"$2" --jq .html_url && gh api -X PATCH repos/velt-lang/velt/issues/$n -f state=closed -f state_reason=$r --jq '[.number,.state]|@tsv' && printf '%s\t%s\n' $n $r >> closed.log
