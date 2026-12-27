"""Materialize the program cut outside the timed driver for the Linux experiment."""
import csv
import json
from pathlib import Path
import re
import sys
from collections import Counter, defaultdict

from build import root
import inventory
import imports
from rare_object import prototype, signature
import rare_source
import rare_key
import rule


def baseline(name):
    if name in inventory.programs or name == "chan_wake":
        return inventory.locations(name)[0]
    return root / "hardware" / (name+"-base") / "first"


def inputs(name):
    folder = baseline(name)
    return list(inventory.units(folder))


def plan(name):
    dest = root / "cut" / name
    dest.mkdir(parents=True, exist_ok=True)
    enabled = rare_source.proof(name)
    if enabled["isolates"] or any(enabled[k] for k in rare_source.test_only):
        print(name, "requires ordinary compilation")
        return
    base = inventory.locations(name)[1]
    if name in inventory.programs or name == "chan_wake":
        # The fast and general pairs have the same compile-time choice of pads.
        half = rule.selected(base.parent / (name+"-full"), rule.halves("fast"))
    else:
        half = rule.selected(root / (name+"-B"), rule.halves("install"))
    assert half
    obj = root / "hooks-rare" / half
    table = json.loads((obj / "index.json").read_text())
    defs = table["functions"]
    ready_headers = table["headers"]
    headers, global_defs, externs = {}, {}, set()
    single, owner = set(), {}
    refs = defaultdict(set)
    used = {}
    counts = Counter()
    candidates = {}
    with open("inventory.csv") as f:
        for row in csv.DictReader(f):
            if row["program"] == name:
                candidates[row["function"]] = row["status"]
    files = inputs(name)
    assert files and candidates, name
    for p in files:
        text = p.read_text()
        for line, k in imports.global_.findall(text):
            key = imports.name(k)
            if "available_externally " not in line:
                global_defs[key] = line
        externs.update(imports.name(k) for _, k in imports.declaration.findall(text))
        for b, k in imports.definition.findall(text):
            h, body = b.split("\n", 1)
            key = imports.name(k)
            if "available_externally " in h:
                continue
            if key not in headers:
                owner[key], headers[key] = p, h
            elif signature(h) != signature(headers[key]):
                single.add(key)
            for s in set(map(imports.name, imports.symbol.findall(body))):
                if s != key:
                    refs[s].add(key)
    for k, h in headers.items():
        if "internal " in h and len(refs[k]) <= 1 and not re.search(r"\b(?:noinline|cold)\b", h):
            single.add(k)

    def same(k):
        return k in headers and signature(headers[k]) == signature(ready_headers[k])

    def reason(k):
        if candidates[k] != "candidate":
            return candidates[k]
        if k not in defs:
            return "no template"
        if k in single:
            return "one caller"
        if not same(k):
            return "signature"
        if re.search(r'_L[0-9a-f]{8}_', k):
            return "site"
        for target in defs[k]["refs"]:
            if target in table["helpers"]:
                continue
            if target in table["state"]:
                if target.startswith("rare_flag_") and target[10:] in enabled:
                    continue
                if target not in global_defs:
                    return "state " + target
            elif target in ready_headers:
                if target in single or candidates.get(target, "") in ("gone", "clone", "one caller"):
                    return "specialized " + target
                if not same(target):
                    return "dependency " + target
            elif target in table["externs"]:
                if target not in externs and not target.startswith("llvm."):
                    return "external " + target
        return "ready"

    report = []
    for k in sorted(candidates):
        why = reason(k)
        report.append([k, why, headers.get(k, ""), ready_headers.get(k, "")])
        counts[why.split()[0]] += 1
        if why == "ready":
            used[k] = defs[k]
    with (dest / "functions.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["symbol", "decision", "own", "general"])
        writer.writerows(report)
    needs = {s for f in used.values() for s in f["refs"]}
    linkage = needs & set(headers) - set(used)
    shared = needs & set(global_defs) & set(table["state"])
    print(name, half, counts, "state", len(shared), "program definitions", len(linkage), flush=True)
    assert used
    (dest / "values.json").write_text(json.dumps(enabled))
    (dest / "object").write_text(str(obj / "sections.o"))
    (dest / "aliases").write_text("".join(f"--defsym={k}=rare_{k}\n" for k in sorted(used)))
    before = after = mains = 0
    selected = set()
    for p in files:
        text = p.read_text()
        before += text.count("\n")
        unit = dest / (str(p.stat().st_size)+"-"+p.stem)
        unit.mkdir(exist_ok=True)
        (unit / "original").write_text(str(p))
        def cut(m):
            body, k = m[1], imports.name(m[2])
            head = body.split("\n", 1)[0]
            if k in used:
                if "available_externally" in head:
                    return body
                selected.add(k)
                return prototype(head)
            if k in linkage and owner[k] == p:
                return body.replace("define internal ", "define hidden ", 1)
            return body

        prepared = imports.definition.sub(cut, text)
        for k in shared:
            prefix = "@" + k + " = private "
            prepared = prepared.replace(prefix, "@"+k+" = hidden ")
        if re.search(r'^define [^@\n]+@"?velt_main"?\(', prepared, re.M):
            mains += 1
            (unit / "entry").touch()
            prepared += "".join(f"\n@rare_flag_{k} = hidden constant i8 {v}\n"
                                for k, v in enabled.items())
        (unit / "prepared.ll").write_text(prepared)
        after += prepared.count("\n")
    assert set(used) == selected and mains == 1
    (dest / "stamp").write_text(rare_key.inputs(dest))
    print(name, before, "to", after, flush=True)


if __name__ == "__main__":
    for program in sys.argv[1:]:
        plan(program)
