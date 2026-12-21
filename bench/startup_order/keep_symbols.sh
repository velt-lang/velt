#!/usr/bin/env bash
# A `$VELT_LINKER` for gen.sh: the system linker's arguments without `-s`, so the release program
# keeps its symbols, linked by `cc` with lld as `velt build --release` links on Linux.
args=()
for a in "$@"; do
  [ "$a" = "-s" ] || args+=("$a")
done
exec "${CC:-cc}" -fuse-ld=lld "${args[@]}"
