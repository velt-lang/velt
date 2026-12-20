#!/usr/bin/env python3
"""yard_gate.py --base DIR --head DIR: a pull request's yardstick, its head against its base.

DIR is a `yardstick.py --out` directory of each (`app-<size>/<mode>/result.json`), measured by
one yardstick with each side's velt and std. Per mode, size and stage, the instructions per
source line of the head against the base:

- a stage more than `--fail` percent (3) over the base fails: the bar a regression must clear
  to merge without the owner (#5337);
- more than `--warn` percent (0.5) over it is a warning: callgrind counts exactly, so a small
  growth is real, and the review decides on it;
- the head over the nightly's budgets (budgets.tsv, with their tolerance) fails as the nightly
  would, unless the base is over that budget too: then main is, the nightly's issue says so,
  and the pull request only warns (a growth against the base is judged by the bars above).
  `--accepted` (the pull request's `ci:yardstick-accepted` label, which the owner or a
  maintainer gives) turns that into a warning, unless a stage grew past `--fail`: such a
  growth is the owner's to accept.

Stages under 1% of a run's instructions are not compared, as in yardstick.py. Prints a Markdown
table (and writes it to `--md`); `--github` adds the warnings and failures as annotations.
Exits 1 on a failure."""
import argparse
import glob
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
# No __pycache__ left in the checkout by the import.
sys.dont_write_bytecode = True
import yardstick  # noqa: E402


def results(out):
    """{(mode, size): result} of the measurements in a `yardstick.py --out` directory."""
    found = {}
    for path in glob.glob(os.path.join(out, "app-*", "*", "result.json")):
        with open(path) as f:
            r = json.load(f)
        found[(r["mode"], r["size"])] = r
    return found


def per_line(r):
    """Instructions per source line of each stage of `r` it compares, and in all."""
    m = {}
    for key, v in yardstick.metrics(r).items():
        if key.startswith("instr:") and not yardstick.small_stage(key, v, r):
            m[key] = v / r["lines"]
    return m


def compare(base, head, warn, fail):
    """Rows (mode, size, metric, base, head, percent, verdict) of every compared stage of the
    measurements both sides have; verdict is "", "warn" or "fail"."""
    rows = []
    for key in sorted(set(base) & set(head), key=lambda k: (k[0], k[1])):
        mb, mh = per_line(base[key]), per_line(head[key])
        for metric in sorted(set(mb) & set(mh), key=lambda m: (m == "instr:all", m)):
            b, h = mb[metric], mh[metric]
            pct = (h - b) / b * 100 if b else 0.0
            verdict = "fail" if pct > fail else "warn" if pct > warn else ""
            rows.append((key[0], key[1], metric, b, h, pct, verdict))
    return rows


def over_budget(runs, budgets):
    """{(mode, size, metric): message} of the rows of `runs` over the nightly's budgets
    (yardstick.py `check`)."""
    _, rows, _ = yardstick.check(list(runs.values()), budgets)
    tol, _, _ = yardstick.read_budgets(budgets)
    return {(m, s, k): f"{m} {s} {k}: {per:.0f} over budget {b:.0f} "
                       f"(+{tol[yardstick.kind(k)]:.0%})"
            for m, s, k, per, b, over in rows if over}


def budget_failures(base, head, budgets):
    """The head's rows over the nightly's budgets: those the base is under (this change's), and
    those it is over too (main's)."""
    on_head, on_base = over_budget(head, budgets), over_budget(base, budgets)
    return ([msg for key, msg in on_head.items() if key not in on_base],
            [msg for key, msg in on_head.items() if key in on_base])


def table(rows):
    out = ["| mode | size | stage | base | head | change | |", "|---|---|---|---:|---:|---:|---|"]
    for mode, size, metric, b, h, pct, verdict in rows:
        mark = {"fail": "**over the bar**", "warn": "grew"}.get(verdict, "")
        out.append(f"| {mode} | {size // 1000}k | {metric} | {b:,.0f} | {h:,.0f} | "
                   f"{pct:+.2f}% | {mark} |")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--base", required=True)
    ap.add_argument("--head", required=True)
    ap.add_argument("--budgets", default=os.path.join(HERE, "budgets.tsv"))
    ap.add_argument("--warn", type=float, default=0.5)
    ap.add_argument("--fail", type=float, default=3.0)
    ap.add_argument("--accepted", action="store_true")
    ap.add_argument("--md")
    ap.add_argument("--github", action="store_true")
    a = ap.parse_args()
    base, head = results(a.base), results(a.head)
    if not head:
        sys.exit(f"no measurements in {a.head}")
    missing = sorted(set(head) - set(base))
    if missing:
        sys.exit(f"the base has no measurement of {missing}: {a.base}")
    rows = compare(base, head, a.warn, a.fail)
    over_bar = [r for r in rows if r[6] == "fail"]
    grew = [r for r in rows if r[6] == "warn"]
    budgets, mains = budget_failures(base, head, a.budgets)
    errors = [f"{m} {s // 1000}k {k}: {p:+.2f}% against the base (the bar is +{a.fail:g}%)"
              for m, s, k, _, _, p, _ in over_bar]
    warnings = [f"{m} {s // 1000}k {k}: {p:+.2f}% against the base"
                for m, s, k, _, _, p, _ in grew]
    warnings += [f"{f} (main is over it too: the nightly's)" for f in mains]
    if a.accepted and not over_bar:
        warnings += [f"{f} (accepted: ci:yardstick-accepted)" for f in budgets]
    else:
        errors += budgets
    text = "#### Yardstick, head against base (instructions per source line)\n\n" + table(rows)
    if errors or warnings:
        text += "\n" + "".join(f"- **{e}**\n" for e in errors) + "".join(f"- {w}\n" for w in warnings)
    print(text)
    if a.md:
        with open(a.md, "w") as f:
            f.write(text)
    if a.github:
        for w in warnings:
            print(f"::warning title=yardstick::{w}")
        for e in errors:
            print(f"::error title=yardstick::{e}")
    if errors:
        sys.exit(1)


if __name__ == "__main__":
    main()
