#!/bin/bash
# closerev.sh <n>...: DONE rows looked at by hand; text alone where the program has several files
for n in "$@"; do python3 mkdone.py $n > /tmp/o.$$ 2>&1; if grep -q 'no output\|no programs' /tmp/o.$$; then
 l=$(grep -hP "^$n\t" res?.tsv | head -1 | cut -f3); printf 'Done on main. Run on 879e1d9e8b (Linux x64, debug), programs of several files: %s.\n\nThe programs: branch `claude/issues-070-programs`, `issues-old/progs/%s`.\n\n<!-- crew -->\n' "$l" $n > cm/$n.md; fi
./close.sh $n cm/$n.md | tail -1; sleep 1; done
