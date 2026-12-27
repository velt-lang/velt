"""Relink with names retained to account for the difference after section GC."""
from collections import Counter
import gzip
from pathlib import Path
import re
import subprocess
import sys

from build import root
from modules import owner


def size(arm):
    path = root / ("readfile-" + arm)
    sym = Path(str(path) + ".sym")
    objects = [Path(str(path) + ".entry.o"), Path(str(path) + ".o"),
               *sorted(root.glob(path.name + ".cgu*.o")),
               *sorted(Path(str(path) + ".std").glob("hook*.o"))]
    subprocess.run(["timeout", "45", "cc", "-pie", "-Wl,--gc-sections", *objects,
                    root / "install/lib/libvelt_support.a", "-lm", "-pthread", "-ldl",
                    "-o", sym], check=True)
    sections = subprocess.check_output(["size", "-A", sym], text=True)
    group = Counter()
    for line in sections.splitlines():
        if line.startswith("."):
            key, size, *_ = line.split()
            group[key] = int(size)
    print(arm, "sections", *group.most_common(9))
    funcs = Counter()
    names = subprocess.check_output(["nm", "-S", sym], text=True)
    for line in names.splitlines():
        parts = line.split()
        if len(parts) != 4 or parts[2] not in ("t", "T"):
            continue
        name = parts[3]
        match = re.search(r'P\d+(sched(?:__\w+?)?)N\d+', name)
        if match:
            name = match[1]
        elif name.startswith("velt_hook_sched"):
            name = "sched_hooks"
        elif not name.startswith("std_sched"):
            name = owner(name.removeprefix("velt_obj_"))
        funcs[name] += int(parts[1], 16)
    print(arm, "named code", funcs.total(), "scheduler",
          sum(v for k, v in funcs.items() if k.startswith(("sched", "std_sched"))))
    if arm not in ("base", "B"):
        pair = next((root / arm / "lib/hooks").glob("*/lang_hooks_sched.o")).read_bytes()
        print(arm, "raw", len(pair), "gzip -9", len(gzip.compress(pair, mtime=0)))
    return funcs


base = size("base")
for arm in sys.argv[1:]:
    counts = size(arm)
    counts.subtract(base)
    print(arm, "difference", *counts.most_common(12))
