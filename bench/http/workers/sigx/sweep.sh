#!/usr/bin/env bash
# usage: VELT_BIN=<velt-provider> [VELT_SERVE_BIN=<velt-provider-serve>] bench/http/workers/sigx/sweep.sh <out file> [procs list] [runs]
# run.sh for every page, process count and runtime, the runtimes interleaved at each point, so
# a drift of the machine shows in all of them alike. Appends run.sh's lines to <out file>; a
# runtime that is not installed is skipped. summarize.py turns the file into tables.
set -uo pipefail
out=$1
procs_list=${2:-"1 2 4"}
runs=${3:-3}
here=$(cd "$(dirname "$0")" && pwd)
runtimes=(velt node)
[[ -n ${VELT_SERVE_BIN:-} ]] && runtimes+=(velt-serve)
[[ -n ${VELT_SIGX_BIN:-} ]] && runtimes+=(velt-sigx)
command -v bun > /dev/null && runtimes+=(bun)
for page in /small /table; do
  for procs in $procs_list; do
    for rt in "${runtimes[@]}"; do
      "$here/run.sh" "$rt" "$procs" "$page" "$runs" | tee -a "$out"
    done
  done
done
