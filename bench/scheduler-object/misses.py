"""Report LLVM inlines that become misses with the general pair."""
from collections import defaultdict
from pathlib import Path
import re
import sys
from marks import programs


def decisions(paths):
    result = defaultdict(lambda: defaultdict(set))
    for path in paths:
        for line in path.read_text().splitlines():
            m = re.search(r"'([^']+)' (not )?inlined into '([^']+)' (.+) \[-Rpass", line)
            if not m:
                continue
            callee, missed, caller, reason = m.groups()
            pair = tuple(s.removeprefix("velt_import_").removeprefix("velt_obj_")
                         for s in (caller, callee))
            result[pair][bool(missed)].add(reason)
    return result


for name in programs:
    own = decisions((Path("remarks") / name).glob("*.remarks"))
    pair = decisions([Path(sys.argv[1]), *(Path("automatic-word") /
                       (name + "-word-320-ir")).glob("*.remarks")])
    print("PROGRAM", name)
    for edge in sorted(own.keys() & pair.keys()):
        if own[edge][False] and not pair[edge][False] and pair[edge][True]:
            print(*edge, sorted(own[edge][False]), sorted(pair[edge][True]))
    for edge in sorted(pair):
        if "sched" in edge[1] and edge[0].startswith("_V4main") and pair[edge][True]:
            print("ENTRY", *edge, sorted(pair[edge][True]))
