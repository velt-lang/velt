"""Partition the actual remaining LLVM input. Separate the first refusal from all blockers."""
from collections import Counter, defaultdict
from pathlib import Path
import csv
import json
import re
import sys
import imports
import inventory
from rare_object import signature
from rare_plan import inputs


def report(name):
    folder = Path("cut") / name
    table = json.loads(Path((folder / "object").read_text()).with_name("index.json").read_text())
    general = table["headers"]
    with (folder / "functions.csv").open() as stream:
        decisions = {r["symbol"]: r["decision"] for r in csv.DictReader(stream)}
    headers, globals_, declared = {}, set(), set()
    for path in inputs(name):
        text = path.read_text()
        globals_.update(imports.name(k) for _, k in imports.global_.findall(text))
        declared.update(imports.name(k) for _, k in imports.declaration.findall(text))
        for b, k in imports.definition.findall(text):
            h = b.split("\n", 1)[0]
            if "available_externally" not in h:
                headers[imports.name(k)] = h
    rows = defaultdict(Counter)
    blockers = Counter()
    details = []
    total = 0
    for p in folder.glob("*/prepared.ll"):
        text = p.read_text()
        total += text.count("\n")
        other = text.count("\n")
        for b, s in imports.definition.findall(text):
            n = b.count("\n")+1
            other -= n
            k = imports.name(s)
            h = b.split("\n", 1)[0]
            why = decisions.get(k, "")
            if "available_externally" in h:
                category = "copies for inlining"
            elif why:
                reason, _, dep = why.partition(" ")
                if reason == "dependency":
                    if dep not in headers:
                        category = "absent callee"
                    else:
                        category = "incompatible callee"
                else:
                    category = {"one": "single caller", "state": "absent state",
                                "specialized": "specialized callee", "gone": "gone from nm",
                                "no": "no general body", "signature": "own signature",
                                "external": "absent external", "site": "site-specific",
                                "clone": "cloned"}.get(reason, reason)
                reasons = set()
                for target in table["functions"].get(k, {}).get("refs", []):
                    if target in table["helpers"]:
                        continue
                    if target in table["state"]:
                        if not target.startswith("rare_flag_") and target not in globals_:
                            reasons.add("state")
                    elif target in general:
                        if target not in headers:
                            reasons.add("callee")
                        elif signature(headers[target]) != signature(general[target]):
                            reasons.add("signature")
                        elif decisions.get(target) in ("gone", "one caller", "clone"):
                            reasons.add("specialized")
                    elif target in table["externs"] and target not in declared and not target.startswith("llvm."):
                        reasons.add("external")
                if category in ("absent callee", "incompatible callee", "absent state",
                                "absent external", "specialized callee"):
                    blockers["+".join(sorted(reasons)) or "single caller"] += n
                details.append([n, k, category, why, " ".join(sorted(reasons)), headers.get(dep, ""),
                                general.get(dep, "")])
            elif inventory.eligible(k):
                category = "small unmarked scheduler"
            elif inventory.scheduler.match(k):
                category = "specialized scheduler"
            elif k.startswith(("_V3std", "std_")):
                category = "other std"
            else:
                category = "program or generated code"
            rows[category][k] += n
        rows["outside bodies"]["headers, data and declarations"] += other
    assert sum(c.total() for c in rows.values()) == total
    print(name, total, flush=True)
    for reason, group in sorted(rows.items(), key=lambda p: -p[1].total()):
        print(reason, group.total(), flush=True)
    print("Dependencies by combination", blockers, flush=True)
    with open(name+"-top.tsv", "w") as stream:
        for reason, group in sorted(rows.items(), key=lambda p: -p[1].total()):
            for symbol, lines in group.most_common(10):
                print(reason, group.total(), lines, symbol, sep="\t", file=stream)
    with open(name+"-decisions.csv", "w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["lines", "function", "reason", "first", "dependencies", "own", "general"])
        writer.writerows(sorted(details, reverse=True))


if __name__ == "__main__":
    for name in sys.argv[1:]:
        report(name)
