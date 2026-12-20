#!/usr/bin/env python3
"""yard_bisect.py GOOD BAD --mode MODE --size N --metric METRIC: the commits between GOOD and
BAD that grew one row of the yardstick (#5337), for the issue the nightly's yardstick files.

    yard_bisect.py GOOD BAD [--mode debug] [--size 10000] [--metric instr:lower]
                   [--threshold 0.5] [--repo DIR] [--work DIR] [--keep] [--values FILE]
                   [--md FILE]

The commits are main's between GOOD (the last green run's) and BAD (the failing run's), the
first parent of each. Each is measured by one copy of the yardstick, this script's
yardstick.py and app.py, whatever the commit has: the yardstick itself changes in such ranges,
and two copies would count different things. A measurement checks the commit out in a worktree
under --work (git worktree add --detach), builds its velt and runtime there (cargo build
--release, one target directory for the whole run), and runs `yardstick.py --velt <it> --sizes N
--modes MODE` with the commit's std; the row is METRIC (a stage as `instr:<stage>`, `instr:all`,
`peak_mb`, or a count of the code such as `lowered_stmts`) per source line.

The range is split in halves: both ends are measured, and a half whose row grew more than
--threshold percent (0.5: callgrind counts exactly, and the pull request's yardstick warns from
there) is split again, down to single commits. A half that grew less is not looked into, so a
growth undone inside it is not reported. Prints each commit that grew the row past the
threshold, with the row before and after it, and every commit measured; about 2 log2(n)
measurements per culprit, each a release build and a callgrind run (5-15 minutes at 10k lines).

`--values FILE` (JSON: {commit: value}, a commit as any prefix of its hash) takes the rows from
the file instead of measuring them: a run measured before, or the tests'. Linux only when it
measures (yardstick.py's callgrind and taskset); needs python3, git, cargo and valgrind."""
import argparse
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
# No __pycache__ left in the checkout by the import.
sys.dont_write_bytecode = True
import yardstick  # noqa: E402


def git(repo, *args):
    return subprocess.check_output(["git", "-C", repo, *args], text=True).strip()


def commits(repo, good, bad):
    """GOOD and main's commits after it up to BAD, oldest first, as full hashes."""
    good = git(repo, "rev-parse", "--verify", f"{good}^{{commit}}")
    later = git(repo, "rev-list", "--first-parent", "--reverse", f"{good}..{bad}").split()
    if not later:
        sys.exit(f"no commits after {good[:10]} up to {bad}")
    return [good] + later


def row(r, metric):
    """`metric` of a yardstick result per source line."""
    m = yardstick.metrics(r)
    if metric not in m:
        sys.exit(f"the run has no {metric}; it has {', '.join(sorted(m))}")
    return m[metric] / r["lines"]


class Measure:
    """The row at a commit, measured at most once."""

    def __init__(self, a):
        self.a = a
        self.seen = {}
        self.given = None
        if a.values:
            with open(a.values) as f:
                self.given = json.load(f)

    def __call__(self, sha):
        if sha not in self.seen:
            self.seen[sha] = self.from_file(sha) if self.given is not None else self.run(sha)
            print(f"{sha[:10]}: {self.seen[sha]:,.1f}", file=sys.stderr, flush=True)
        return self.seen[sha]

    def from_file(self, sha):
        found = [v for k, v in self.given.items() if sha.startswith(k)]
        if len(found) != 1:
            sys.exit(f"{self.a.values}: {'no' if not found else 'more than one'} value for {sha}")
        return float(found[0])

    def run(self, sha):
        a = self.a
        work = os.path.abspath(a.work)
        src = os.path.join(work, f"src-{sha[:10]}")
        out = os.path.join(work, f"out-{sha[:10]}")
        saved = os.path.join(out, f"app-{a.size}", a.mode, "result.json")
        if not os.path.exists(saved):
            print(f"{sha[:10]}: building and measuring...", file=sys.stderr, flush=True)
            if not os.path.exists(src):
                subprocess.check_call(["git", "-C", a.repo, "worktree", "add", "-q", "--detach",
                                       src, sha])
            env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(work, "target"))
            for pkg, extra in (("veltc", ["--bin", "velt"]), ("velt_support", [])):
                subprocess.check_call(["cargo", "build", "--release", "-q", "-p", pkg, *extra,
                                       "--manifest-path", os.path.join(src, "Cargo.toml")],
                                      env=env)
            velt = os.path.join(work, "target", "release", "velt")
            subprocess.check_call([sys.executable, os.path.join(HERE, "yardstick.py"),
                                   "--velt", velt, "--sizes", str(a.size), "--modes", a.mode,
                                   "--out", out],
                                  env=dict(os.environ, VELT_STD=os.path.join(src, "std")),
                                  stdout=subprocess.DEVNULL)
            if not a.keep:
                subprocess.check_call(["git", "-C", a.repo, "worktree", "remove", "--force",
                                       src])
        with open(saved) as f:
            return row(json.load(f), a.metric)


def grew(before, after):
    return (after - before) / before * 100 if before else 0.0


def bisect(shas, value, threshold):
    """The indices of the commits that grew the row past `threshold` percent, splitting the
    halves that did."""
    found = []

    def split(lo, hi):
        if grew(value(shas[lo]), value(shas[hi])) <= threshold:
            return
        if hi - lo == 1:
            found.append(hi)
            return
        mid = (lo + hi) // 2
        split(lo, mid)
        split(mid, hi)

    split(0, len(shas) - 1)
    return found


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("good")
    ap.add_argument("bad")
    ap.add_argument("--mode", default="debug")
    ap.add_argument("--size", type=int, default=10000)
    ap.add_argument("--metric", default="instr:lower")
    ap.add_argument("--threshold", type=float, default=0.5)
    ap.add_argument("--repo", default=yardstick.ROOT)
    ap.add_argument("--work", default=os.path.join(
        os.environ.get("CARGO_TARGET_DIR", os.path.join(yardstick.ROOT, "target")),
        "bench", "compile", "yard-bisect"))
    ap.add_argument("--keep", action="store_true",
                    help="keep each commit's worktree (they are removed after the measurement)")
    ap.add_argument("--values")
    ap.add_argument("--md")
    a = ap.parse_args()
    if a.values is None and shutil.which("valgrind") is None:
        sys.exit("measuring needs valgrind (and Linux); --values reads rows measured before")
    shas = commits(a.repo, a.good, a.bad)
    value = Measure(a)
    found = bisect(shas, value, a.threshold)
    what = f"{a.mode} {a.size // 1000}k {a.metric} per line"
    text = [f"#### Yardstick bisect: {what}, {shas[0][:10]}..{shas[-1][:10]} "
            f"({len(shas) - 1} commits)\n",
            f"Commits that grew it more than {a.threshold:g}%:\n"]
    if found:
        text += ["| commit | subject | before | after | change |", "|---|---|---:|---:|---:|"]
        for i in found:
            b, h = value(shas[i - 1]), value(shas[i])
            subject = git(a.repo, "log", "-1", "--format=%s", shas[i]).replace("|", "\\|")
            text.append(f"| {shas[i][:10]} | {subject} | {b:,.1f} | {h:,.1f} | "
                        f"{grew(b, h):+.2f}% |")
    else:
        text.append(f"none: {shas[-1][:10]} is within {a.threshold:g}% of {shas[0][:10]} "
                    "or no single commit grew it that much")
    text += ["", f"Measured {len(value.seen)} of {len(shas)} commits:", ""]
    for sha in shas:
        if sha in value.seen:
            text.append(f"- {sha[:10]}: {value.seen[sha]:,.1f}")
    out = "\n".join(text) + "\n"
    print(out)
    if a.md:
        with open(a.md, "w") as f:
            f.write(out)


if __name__ == "__main__":
    main()
