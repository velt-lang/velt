#!/bin/bash
# waitany.sh <file> <regex> <seconds>
for i in $(seq 1 $3); do grep -qE "$2" $1 && { grep -E "$2" $1 | tail -2; exit 0; }; sleep 1; done; echo "not yet"; tail -1 $1 | cut -c1-150
