#!/bin/bash
# Variant 3 (#4535 plan): the worker that waits for all lends at most MAX tasks per turn of a
# sleeping worker's reactor; the rest go home (the sleeper is woken). Usage: v3.sh <tree> <MAX>
set -e
cd "$1"
perl -0pi -e 's/export const E_SIZE: usize = 1200;/\/** Tasks lent in the current turn (sched_lead.velt `takes`). *\/\nexport const E_LENT: usize = 1200;\nexport const E_SIZE: usize = 1208;/' std/lang/hooks/sched_task.velt
perl -0pi -e 's/(  if \(lends\) \{\n    m\.st\(e \+ t\.E_LEAD_FOR, w\);\n)/$1    m.st(e + t.E_LENT, 0);\n/' std/lang/hooks/sched_lead.velt
perl -0pi -e "s/  if \(h !== m\.ld\(w \+ t\.E_LEAD_FOR\) \|\| !t\.movable\(k\)\) \{\n    return false;\n  \}\n/  if (h !== m.ld(w + t.E_LEAD_FOR) || !t.movable(k) || m.ld(w + t.E_LENT) >= $2) {\n    return false;\n  }\n  m.st(w + t.E_LENT, m.ld(w + t.E_LENT) + 1);\n/" std/lang/hooks/sched_lead.velt
grep -c "E_LENT" std/lang/hooks/sched_lead.velt std/lang/hooks/sched_task.velt
