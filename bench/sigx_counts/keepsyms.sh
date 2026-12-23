#!/usr/bin/env bash
# Linker wrapper that keeps a release build's symbols (velt build --release links with -s):
#   VELT_LINKER=bench/sigx_counts/keepsyms.sh velt build --release prog.velt -o prog
args=(); for a in "$@"; do [[ $a == -s ]] || args+=("$a"); done
exec cc "${args[@]}"
