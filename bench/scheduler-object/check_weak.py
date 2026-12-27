"""Prove ELF symbol selection and compare nodePoll relocations in a retained-symbol link."""
from pathlib import Path
import json
import re
import subprocess
import sys
from weak import node
from build import root


def output(*args):
    return subprocess.check_output(["timeout", "60", *args], text=True)


def check(name):
    path = root / "final-cut" / name
    program = path / (name+"-rare")
    plan = root / "weak-cut" / name
    shared = set(json.loads((plan/"shared.json").read_text()))
    state = set(json.loads((root/"weak/index.json").read_text())["state"])
    words = {k for k in state if k.startswith(".s.")}
    present = min(shared & words)
    absent = min(words - shared)
    objects = [Path(str(program)+".entry.o"), Path(str(program)+".o"),
               *sorted(path.glob(name+"-rare.cgu*.o")),
               *sorted(Path(str(program)+".std").glob("hook*.o"))]
    sym = path / "names"
    roots = [present, absent, "object_node_address", "program_node_address"]
    output("cc", "-pie", "-Wl,--gc-sections", *("-Wl,-u,"+k for k in roots),
           *objects, root / "install/lib/libvelt_support.a", "-lm", "-pthread", "-ldl", "-o", sym)
    symbols = {}
    for line in output("nm", "--defined-only", sym).splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[2] in state | set(roots) | {node}:
            addr, kind, key = parts
            assert key not in symbols, key
            symbols[key] = (int(addr, 16), kind)
    for k in [present, absent, node]:
        print(k, symbols[k])
    assert symbols[present][1].upper() in ("B","D")
    assert symbols[absent][1].upper() in ("V","W")
    relocs = {int(a,16): int(v,16) for a,v in re.findall(
        r"^(\w+)\s+\w+\s+R_X86_64_RELATIVE\s+([0-9a-f]+)$", output("readelf", "-rW", sym), re.M)}
    for side in roots[2:]:
        assert relocs[symbols[side][0]] == symbols[node][0], side
        print(side, relocs[symbols[side][0]])
    print("unique symbols", len(symbols))


if __name__ == "__main__":
    check(sys.argv[1])
