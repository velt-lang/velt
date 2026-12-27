"""Identify scheduler bodies in whole-program units and compare the actual ELF symbols."""
import csv
from collections import Counter, defaultdict
from pathlib import Path
import re
import subprocess
import sys
import imports
from marks import programs

scheduler = re.compile(r'^_V3stdP4langP5hooksP\d+sched(?:__\w+?)?N\d+\w+')
clone = re.compile(r"\.(?:specialized|constprop|isra|llvm|part|clone)(?:[.$]|$)")
targets = [*programs, "chan_wake", "readfile", "http_hello", "chat", "hello"]


def locations(name):
    if name in programs or name == "chan_wake":
        return Path("remarks") / name, Path("runs") / (name+"-base")
    return Path("ir-"+name+"-base/first"), Path(name+"-base")


def eligible(name):
    return scheduler.match(name) and not re.search(r"_T\d|\$|_7bclosure|_7banon|_C\d", name)


def units(folder):
    for p in sorted(folder.glob("*.ll")):
        if "-Wno-override-module" in p.with_suffix(".args").read_text():
            yield p


def inventory(name):
    folder, base = locations(name)
    paths = list(units(folder))
    assert paths, folder
    objects = list(base.parent.glob(base.name + "*.o"))
    assert objects
    names = subprocess.check_output(["nm", "--defined-only", *objects], text=True)
    symbols = {line.split()[-1] for line in names.splitlines() if len(line.split()) >= 3}
    clones = defaultdict(list)
    for symbol in symbols:
        if m := clone.search(symbol):
            clones[symbol[:m.start()]].append(symbol)
    candidates = {}
    refs = defaultdict(set)
    for path in paths:
        text = path.read_text()
        for body, k in imports.definition.findall(text):
            symbol = imports.name(k)
            head, rest = body.split("\n", 1)
            if "available_externally" in head:
                continue
            for called in set(re.findall(r'@"(_V3stdP4langP5hooksP\d+sched\w+)"', rest)):
                if called != symbol:
                    refs[called].add(symbol)
            if not eligible(symbol):
                continue
            lines = 1 + body.count("\n")
            marked = "noinline" in head or " cold " in head
            if marked or lines > 800:
                candidates[symbol] = dict(program=name, function=symbol, lines=lines,
                                          marked=int(marked), internal=int("internal " in head),
                                          header=head)
    for symbol, row in candidates.items():
        callers = refs[symbol]
        reason = "candidate"
        if symbol not in symbols:
            reason = "gone"
        if clones[symbol]:
            reason = "clone"
        if reason == "candidate" and row["internal"] and not row["marked"] and len(callers) <= 1:
            reason = "one caller"
        yield row | dict(callers=len(callers), status=reason, copies=" ".join(clones[symbol]))


if __name__ == "__main__":
    result = []
    for name in sys.argv[1:] or targets:
        rows = list(inventory(name))
        result.extend(rows)
        print(name, len(rows), Counter(r["status"] for r in rows),
              sum(r["lines"] for r in rows if r["status"] == "candidate"), flush=True)
    with open("inventory.csv", "w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=result[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(result)
