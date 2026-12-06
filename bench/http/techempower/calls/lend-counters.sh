#!/bin/bash
# Local-only: lent tasks and turns that lent (sched_lead.velt `takes`, `turn`), on the debug line.
# Usage: lend-counters.sh <tree> (after add-counters.sh)
set -e
cd "$1"
perl -0pi -e 's/(export const C_WAKE = new Atomic<usize>\(0\);\n)/$1export const C_LEND = new Atomic<usize>(0);\nexport const C_LTURN = new Atomic<usize>(0);\n/' std/lang/hooks/sched_mem.velt
perl -0pi -e 's/(  q\.pushIo\(w, k\);\n  q\.unlock\(w, mode\);\n  return true;\n)/  m.C_LEND.add(1, "relaxed");\n$1/' std/lang/hooks/sched_lead.velt
perl -0pi -e 's/(  if \(lends\) \{\n    m\.st\(e \+ t\.E_LEAD_FOR, w\);\n)/$1    m.C_LTURN.add(1, "relaxed");\n/' std/lang/hooks/sched_lead.velt
perl -0pi -e 's/(wakes=\$\{m\.C_WAKE\.load\(\)\})/$1 lend=\${m.C_LEND.load()} lturns=\${m.C_LTURN.load()}/' std/lang/hooks/sched_debug.velt
grep -c "C_LEND\|C_LTURN" std/lang/hooks/sched_lead.velt std/lang/hooks/sched_debug.velt
