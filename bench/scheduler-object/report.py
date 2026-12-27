"""Join the saved instruction counts. Include failed rows by failing the report."""
from collections import Counter
import csv
import json
from pathlib import Path
import re
import statistics
import sys
import subprocess
import rule
import runs
from build import root

arms = ("160", "320", "960", "flat")
folder = root / "automatic-word"


def calls(name):
    counts = Counter()
    table = {}
    text = (runs.work / (name + ".calls")).read_text()
    assert "totals:" in text
    for line in text.splitlines():
        m = re.match(r"(c?)fn=\((\d+)\)(?: (.*))?", line)
        if m:
            prefix, i, sym = m.groups()
            if sym:
                table[i] = sym
            if prefix:
                target = table[i]
        elif line.startswith("calls=") and re.search(r"sched|velt\.heap|P4syncP.*channel", target):
            counts[target] += int(line.split()[0].split("=")[1])
    return counts


def runtimes(closing=False):
    out = []
    changes = {a: {} for a in arms}
    from marks import programs
    for name in sorted(programs if closing else rule.programs):
        record = json.loads((runs.work / (name + ".ir.json")).read_text())
        base = record["base"]
        row = dict(program=name, base=base, Os=record["B"],
                   base_bytes=(runs.work / (name + "-base")).stat().st_size)
        binaries = []
        def code(path):
            output = subprocess.check_output(["size", "-A", path], text=True)
            return int(re.search(r"^\.text\s+(\d+)", output, re.M)[1])
        row["base_text"] = code(runs.work / (name + "-base"))
        for arm in arms:
            path = folder / f"{name}-word-{arm}"
            data = json.loads(path.with_suffix(".json").read_text())
            delta = 100 * (data["ir"] / base - 1)
            changes[arm][name] = delta
            row[arm] = data["ir"]
            row[arm + "_pct"] = round(delta, 3)
            row[arm + "_imports"] = data["imports"]
            row[arm + "_bytes"] = data["size"]
            row[arm + "_text"] = code(path)
            binaries.append(path.read_bytes())
        row["distinct_files"] = len(set(binaries))
        row["O3_pair_top_calls"] = " | ".join(f"{k} {v}" for k, v in calls(name).most_common(3))
        out.append(row)
    assert len(out) == (5 if closing else 51)
    write("async.csv", out)
    for arm, d in changes.items():
        worst = max(d, key=d.get)
        print(arm, "n", len(d), "median", round(statistics.median(d.values()), 3),
              "worst", worst, round(d[worst], 3), "over 3%", sum(p > 3 for p in d.values()))


def builds(closing=False):
    out = []
    for name in (("readfile", "http_hello", "chat") if closing else
                 ("hello", "wordfreq", "readfile", "http_hello", "chat")):
        for stage in ("first", "edit"):
            base = None
            for arm in ("base", "old", "B", *(() if closing else arms)):
                p = root / "hardware" / (name + "-" + arm) / (stage + ".json")
                row = json.loads(p.read_text())
                if base is None:
                    base = row
                for field in ("gross", "net", "bytes", "text"):
                    row[field + "_pct"] = round(100 * (row[field] / base[field] - 1), 3)
                out.append(row)
                print(name, stage, arm, row["gross_pct"], row["net_pct"], row["text_pct"])
    write("builds.csv", out)


def write(name, rows):
    with (root / name).open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    if "builds" in sys.argv:
        builds("closing" in sys.argv)
    else:
        runtimes("closing" in sys.argv)
