#!/usr/bin/env bash
# The component package without tags (b/shared) in the terminal: two more milk, the list turned, a new row, bread dropped.
cd "$(dirname "$0")/../b/terminal"
. ../../env.sh
velt build -o ../../out/terminal || exit 1
echo "tab tab enter enter tab tab tab tab tab enter tab enter tab tab enter" | ../../out/terminal | sed 's/\x1b\[7m/</g; s/\x1b\[1m//g; s/\x1b\[0m/>/g' > ../../out/terminal.txt
diff - ../../out/terminal.txt < expected.txt && echo "terminal: rows keep their count when they move, and only what changed is rendered"
