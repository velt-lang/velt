#!/bin/bash
# cmp.sh <tree-mode> <probe>...: against Node
d=$1; shift; for p in "$@"; do if cmp -s node/$p.out $d/$p.out; then echo "$p $d = node"; else echo "$p $d DIFFERS: $(diff node/$p.out $d/$p.out | grep '^[<>]' | head -6 | tr '\n' ' ' | cut -c1-330)"; fi; done
