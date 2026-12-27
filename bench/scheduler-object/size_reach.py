"""Static explanation only. Fold known fact reads in saved IR and inspect references."""
from pathlib import Path
import json
import re
import subprocess
from collections import defaultdict, deque

import imports
from size_report import call, symbols

directory = Path("size-result/readfile")
merged = next(directory.glob("ir/*.merged")).read_bytes()
program = [p for p in directory.glob("*.o") if p.read_bytes() != merged]
program.extend(directory.glob("ir/*.o"))
base = symbols("readfile-base.sym")
trial = symbols(directory/"names")
delta = trial.copy()
delta.subtract(base)
roots = set(re.findall(r" U (\S+)", call("nm","-u",*program)))
own = set(re.findall(r" [TDB] (\S+)", call("nm","--defined-only",*program)))
source = Path("weak-size/sections.ll").read_text()
facts = json.loads(Path("size-cut/readfile/values.json").read_text())


def reach(fold):
    text = source
    if fold:
        text = re.sub(r"call zeroext i8 @rare_read_(\w+)\(\)",
                      lambda m: "add i8 0, " + str(facts[m[1]]), text)
    p = subprocess.run(["timeout","90","opt","-passes=mem2reg,sccp,simplifycfg,adce",
                        "-S","-o","-","-"],input=text,text=True,capture_output=True,check=True)
    links = defaultdict(set)
    for body, key in imports.definition.findall(p.stdout) + imports.global_.findall(p.stdout):
        name = imports.name(key)
        links[name].update(imports.name(x) for x in imports.symbol.findall(body)[1:])
    parents = {}
    todo = deque((k,[]) for k in sorted(roots))
    while todo:
        key, path = todo.popleft()
        if key in parents or key in own or key not in links:
            continue
        parents[key] = path + [key]
        todo.extend((x,parents[key]) for x in sorted(links[key]))
    return parents


full, fixed = reach(False), reach(True)
for k,n in delta.most_common(10):
    reason = "strong program definition" if k in own else (
        "still reached" if k in fixed else "only via unused facts" if k in full else "unknown")
    print(k,n,reason,"via", " > ".join(fixed.get(k,full.get(k,[]))))
