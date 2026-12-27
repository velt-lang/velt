"""Summarize the single-worker size trial and attribute ELF code growth."""
from collections import Counter
import csv
import json
from pathlib import Path
import re
import subprocess
import sys
import imports
import inventory


def call(*args):
    return subprocess.check_output(["timeout", "60", *args], text=True)


def symbols(path):
    sizes = Counter()
    for line in call("nm", "-S", "--defined-only", path).splitlines():
        p = line.split()
        if len(p) == 4 and p[2] in ("t", "T", "w", "W"):
            sizes[p[3]] += int(p[1], 16)
    return sizes


def growth():
    directory = Path("size-result/readfile")
    program = directory / "readfile-rare"
    sym = directory / "names"
    objects = [Path(str(program)+".entry.o"), Path(str(program)+".o"),
               *sorted(directory.glob("readfile-rare.cgu*.o")),
               *sorted(Path(str(program)+".std").glob("hook*.o"))]
    call("cc", "-pie", "-Wl,--gc-sections", *objects,
         "install/lib/libvelt_support.a", "-lm", "-pthread", "-ldl", "-o", sym)
    base = symbols(Path("readfile-base.sym"))
    trial = symbols(sym)
    original = set()
    for f in Path("hardware/readfile-base/first").glob("*.ll"):
        original.update(imports.name(k) for _, k in imports.definition.findall(f.read_text()))
    bodies = {imports.name(k): b for b,k in imports.definition.findall(
        Path("weak-size/sections.ll").read_text())}
    delta = trial.copy()
    delta.subtract(base)
    print("base", base.total(), "trial", trial.total())
    for k,n in delta.most_common(10):
        body = bodies.get(k, "")
        keys = sorted(set(re.findall(r"@rare_read_(\w+)", body)))
        print(k, n, base[k], trial[k], "in base IR", k in original, "reads", keys)
    print("aggregate losses", sum(x for x in delta.values() if x < 0))


def summary():
    rows = []
    for name in ("readfile", *inventory.programs, "chan_wake"):
        result = json.loads((Path("size-result") / name / "results.json").read_text())
        assert result["selected"]
        first = name == "readfile"
        if first:
            b = json.loads(Path("hardware/readfile-base/first.json").read_text())
            file, text = b["bytes"], b["text"]
            before, after = b["gross"], result["instructions"]
        else:
            p = Path("runs") / (name+"-base")
            file = p.stat().st_size
            text = int(re.search(r"^\.text\s+(\d+)", call("size", "-A", p), re.M)[1])
            before, after = result["base"], result["run"]
        row = dict(program=name, measure="build" if first else "run", base=before,
                   trial=after, pct=round(100*(after/before-1),3), base_file=file,
                   file=result["file"], file_pct=round(100*(result["file"]/file-1),3),
                   base_text=text, text=result["text"], text_pct=round(100*(result["text"]/text-1),3),
                   lines=result["lines"])
        rows.append(row)
    writer = csv.DictWriter(sys.stdout, fieldnames=rows[0], lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)


if __name__ == "__main__":
    growth() if "growth" in sys.argv else summary()
