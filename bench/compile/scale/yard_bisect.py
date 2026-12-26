#!/usr/bin/env python3
"""yard_bisect.py GOOD BAD --mode MODE --size N --metric METRIC: the commits between GOOD and
BAD that grew one row of the yardstick (#5337), for the issue the nightly's yardstick files.

    yard_bisect.py GOOD BAD [--mode debug] [--size 10000] [--metric instr:lower]
                   [--threshold PERCENT] [--repo DIR] [--work DIR] [--keep] [--values FILE]
                   [--md FILE]

The commits are main's between GOOD (the last green run's) and BAD (the failing run's), the
first parent of each. Each is measured by one copy of the yardstick, this script's
yardstick.py, app.py and ui.py, whatever the commit has: the yardstick itself changes in such ranges,
and two copies would count different things. A measurement checks the commit out in a worktree
under --work (git worktree add --detach), builds its velt and runtime there with its own
toolchain (cargo build --release in the commit's tree, one target directory for the whole run),
and runs `yardstick.py --velt <it> --sizes N --modes MODE` with the commit's std. The row is
METRIC: a stage as `instr:<stage>` or `instr:all`, per source line; a count of the code such as
`lowered_stmts`; `rounds`, how often the program was checked; or `peak_mb`.

The range is split in halves: both ends are measured, and a half whose row grew more than
--threshold percent is split again, down to single commits. A half that grew less is not looked
into, so a growth undone inside it is not reported. Instructions and counts are exact, so their
threshold is 0.5% (where the pull request's yardstick warns). The peak memory is the median of
three native runs and moves between runs: a step counts only by how much its lowest run is over
the highest run before it, and its threshold is 2%.

Prints each commit that grew the row past the threshold, with the row before and after it, and
every commit measured: about 2 log2(n) measurements per culprit, each a release build and a
callgrind run (5-15 minutes at 10k lines, longer on a loaded machine). Two cases name no single
commit:
- a commit that doesn't build or measure (a broken commit, or an old one this yardstick can't
  measure) is skipped, as `git bisect skip` does: its neighbours are measured instead, and a
  growth inside a run of skipped commits names the run. GOOD and BAD must measure;
- creep: a half that grew past the threshold while neither of its halves did is a growth spread
  over its commits. Such halves are reported as creep, merged where they meet, with each
  measured step. Telling creep from a step needs the commits measured, so creep over the whole
  range measures every commit.

`--values FILE` (JSON: {commit: value}, a commit as any prefix of its hash; a value is a number,
a list of runs' numbers, or null for a commit that doesn't build) takes the rows from the file
instead of measuring them: a run measured before, or the tests'. Linux only when it measures
(yardstick.py's callgrind and taskset); needs python3, git, cargo and valgrind."""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
# No __pycache__ left in the checkout by the import.
sys.dont_write_bytecode = True
import yardstick  # noqa: E402

# The threshold of a metric whose runs differ (the peak memory), and of the exact ones.
NOISY_THRESHOLD = 2.0
EXACT_THRESHOLD = 0.5
# The file a measurement that failed leaves in its output directory: a rerun skips the commit.
FAILED = "failed"


def git(repo, *args):
    return subprocess.check_output(["git", "-C", repo, *args], text=True).strip()


def commits(repo, good, bad):
    """GOOD and main's commits after it up to BAD, oldest first, as full hashes."""
    try:
        good = git(repo, "rev-parse", "--verify", f"{good}^{{commit}}")
        later = git(repo, "rev-list", "--first-parent", "--reverse", f"{good}..{bad}").split()
    except subprocess.CalledProcessError:
        sys.exit(f"{repo}: no commits {good} and {bad}")
    if not later:
        sys.exit(f"no commits after {good[:10]} up to {bad}")
    return [good] + later


class Value:
    """A row at a commit: the runs' numbers (one for an exact count), their median, lowest and
    highest."""

    def __init__(self, runs):
        self.runs = [float(x) for x in runs]
        self.mid = statistics.median(self.runs)
        self.lo, self.hi = min(self.runs), max(self.runs)

    def __str__(self):
        if len(self.runs) == 1:
            return f"{self.mid:,.1f}"
        return f"{self.mid:,.1f} ({', '.join(f'{x:,.0f}' for x in self.runs)})"


def grew(before, after):
    """How much `after` is over `before`, in percent: its lowest run over the highest before."""
    return (after.lo - before.hi) / before.mid * 100 if before.mid else 0.0


def row(r, metric):
    """`metric` of a yardstick result: instructions per source line, other metrics as they are;
    the peak memory as its runs."""
    m = yardstick.metrics(r)
    if metric not in m:
        sys.exit(f"the run has no {metric}; it has {', '.join(sorted(m))}")
    if metric == "peak_mb" and r.get("peaks_mb"):
        return Value(r["peaks_mb"])
    v = m[metric]
    return Value([v / r["lines"] if metric.startswith("instr:") else v])


class Measure:
    """The row at a commit (None: it doesn't build or measure), measured at most once."""

    def __init__(self, a):
        self.a = a
        self.seen = {}
        self.given = None
        if a.values:
            with open(a.values) as f:
                self.given = json.load(f)

    def __call__(self, sha):
        if sha not in self.seen:
            v = self.from_file(sha) if self.given is not None else self.run(sha)
            self.seen[sha] = v
            print(f"{sha[:10]}: {v if v else 'skipped (does not build or measure)'}",
                  file=sys.stderr, flush=True)
        return self.seen[sha]

    def from_file(self, sha):
        found = [v for k, v in self.given.items() if sha.startswith(k)]
        if len(found) != 1:
            sys.exit(f"{self.a.values}: {'no' if not found else 'more than one'} value for {sha}")
        v = found[0]
        return None if v is None else Value(v if isinstance(v, list) else [v])

    def run(self, sha):
        a = self.a
        work = os.path.abspath(a.work)
        src = os.path.join(work, f"src-{sha[:10]}")
        out = os.path.join(work, f"out-{sha[:10]}")
        saved = os.path.join(yardstick.program_dir(out, a.mode, a.size), a.mode, "result.json")
        if os.path.exists(os.path.join(out, FAILED)):
            return None
        if not os.path.exists(saved):
            print(f"{sha[:10]}: building and measuring...", file=sys.stderr, flush=True)
            os.makedirs(out, exist_ok=True)
            log = os.path.join(out, "log")
            try:
                with open(log, "w") as f:
                    self.build_and_measure(sha, src, out, work, f)
            except (subprocess.CalledProcessError, OSError) as e:
                print(f"{sha[:10]}: {e}; its log: {log}", file=sys.stderr, flush=True)
                open(os.path.join(out, FAILED), "w").close()
            finally:
                if os.path.exists(src) and not a.keep:
                    subprocess.call(["git", "-C", a.repo, "worktree", "remove", "--force", src])
            if not os.path.exists(saved):
                return None
        with open(saved) as f:
            return row(json.load(f), a.metric)

    def build_and_measure(self, sha, src, out, work, log):
        a = self.a
        if not os.path.exists(src):
            subprocess.check_call(["git", "-C", a.repo, "worktree", "add", "-q", "--detach", src,
                                   sha], stdout=log, stderr=log)
        env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(work, "target"))
        # In the commit's tree, so that its rust-toolchain.toml picks the toolchain.
        for pkg, extra in (("veltc", ["--bin", "velt"]), ("velt_support", [])):
            subprocess.check_call(["cargo", "build", "--release", "-q", "-p", pkg, *extra],
                                  cwd=src, env=env, stdout=log, stderr=log)
        velt = os.path.join(work, "target", "release", "velt")
        subprocess.check_call([sys.executable, os.path.join(HERE, "yardstick.py"),
                               "--velt", velt, "--modes", a.mode,
                               "--ui-sizes" if yardstick.is_ui(a.mode) else "--sizes", str(a.size),
                               "--out", out],
                              env=dict(os.environ, VELT_STD=os.path.join(src, "std")),
                              stdout=log, stderr=log)


def near(value, shas, lo, hi):
    """The commit nearest the middle of (lo, hi) that measures, or None when none does."""
    mid = (lo + hi) // 2
    for d in range(hi - lo):
        for i in (mid + d, mid - d) if d else (mid,):
            if lo < i < hi and value(shas[i]) is not None:
                return i
    return None


def bisect(shas, value, threshold):
    """(culprits, creep) of a range whose ends measure: the pairs (i, j) of measured commits
    with nothing measurable between them where the row grew past `threshold` percent (j = i + 1
    names commit j; else one of i+1..j, the others skipped), and the halves (lo, mid, hi) that
    grew past it while neither of their halves did."""
    culprits, creep = [], []

    def split(lo, hi):
        if grew(value(shas[lo]), value(shas[hi])) <= threshold:
            return
        mid = near(value, shas, lo, hi)
        if mid is None:
            culprits.append((lo, hi))
            return
        halves = ((lo, mid), (mid, hi))
        if all(grew(value(shas[i]), value(shas[j])) <= threshold for i, j in halves):
            creep.append((lo, mid, hi))
            return
        split(lo, mid)
        split(mid, hi)

    split(0, len(shas) - 1)
    return culprits, creep


def creep_runs(creep):
    """The creeping halves merged where they meet: lists of the measured indices in each run."""
    runs = []
    for lo, mid, hi in sorted(creep):
        if runs and runs[-1][-1] == lo:
            runs[-1] += [mid, hi]
        else:
            runs.append([lo, mid, hi])
    return runs


def subject(repo, sha):
    return git(repo, "log", "-1", "--format=%s", sha).replace("|", "\\|")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("good")
    ap.add_argument("bad")
    ap.add_argument("--mode", default="debug")
    ap.add_argument("--size", type=int, default=10000)
    ap.add_argument("--metric", default="instr:lower")
    ap.add_argument("--threshold", type=float,
                    help=f"percent ({EXACT_THRESHOLD:g}; {NOISY_THRESHOLD:g} for peak_mb)")
    ap.add_argument("--repo", default=yardstick.ROOT)
    ap.add_argument("--work", default=os.path.join(
        os.environ.get("CARGO_TARGET_DIR", os.path.join(yardstick.ROOT, "target")),
        "bench", "compile", "yard-bisect"))
    ap.add_argument("--keep", action="store_true",
                    help="keep each commit's worktree (they are removed after the measurement)")
    ap.add_argument("--values")
    ap.add_argument("--md")
    a = ap.parse_args()
    if a.threshold is None:
        a.threshold = NOISY_THRESHOLD if a.metric == "peak_mb" else EXACT_THRESHOLD
    if a.values is None and shutil.which("valgrind") is None:
        sys.exit("measuring needs valgrind (and Linux); --values reads rows measured before")
    shas = commits(a.repo, a.good, a.bad)
    value = Measure(a)
    for end, name in ((shas[0], "GOOD"), (shas[-1], "BAD")):
        if value(end) is None:
            sys.exit(f"{name} {end[:10]} doesn't build or measure; pick another end")
    culprits, creep = bisect(shas, value, a.threshold)
    what = f"{a.mode} {yardstick.size_name(a.mode, a.size)} {a.metric}"
    if a.metric.startswith("instr:"):
        what += " per line"
    text = [f"#### Yardstick bisect: {what}, {shas[0][:10]}..{shas[-1][:10]} "
            f"({len(shas) - 1} commits)\n",
            f"Commits that grew it more than {a.threshold:g}%:\n"]
    if culprits:
        text += ["| commit | subject | before | after | change |", "|---|---|---:|---:|---:|"]
        for i, j in culprits:
            b, h = value(shas[i]), value(shas[j])
            if j == i + 1:
                name, subj = shas[j][:10], subject(a.repo, shas[j])
            else:
                name = f"{shas[i + 1][:10]}..{shas[j][:10]}"
                subj = (f"one of these {j - i}: {', '.join(s[:10] for s in shas[i + 1:j])} "
                        "don't build or measure")
            text.append(f"| {name} | {subj} | {b} | {h} | {grew(b, h):+.2f}% |")
    else:
        text.append("none")
    for run in creep_runs(creep):
        b, h = value(shas[run[0]]), value(shas[run[-1]])
        text += ["", f"Creep: {shas[run[0]][:10]}..{shas[run[-1]][:10]} grew it {grew(b, h):+.2f}% "
                 f"in steps under {a.threshold:g}% each:", "",
                 "| commit | subject | before | after | change |", "|---|---|---:|---:|---:|"]
        for i, j in zip(run, run[1:]):
            vi, vj = value(shas[i]), value(shas[j])
            name = shas[j][:10] if j == i + 1 else f"{shas[i + 1][:10]}..{shas[j][:10]}"
            subj = subject(a.repo, shas[j]) if j == i + 1 else f"{j - i} commits"
            text.append(f"| {name} | {subj} | {vi} | {vj} | {grew(vi, vj):+.2f}% |")
    skipped = [s for s in shas if s in value.seen and value.seen[s] is None]
    text += ["", f"Measured {len(value.seen)} of {len(shas)} commits"
             + (f" ({len(skipped)} skipped: they don't build or measure)" if skipped else "")
             + ":", ""]
    for sha in shas:
        if sha in value.seen:
            text.append(f"- {sha[:10]}: {value.seen[sha] if value.seen[sha] else 'skipped'}")
    out = "\n".join(text) + "\n"
    print(out)
    if a.md:
        with open(a.md, "w") as f:
            f.write(out)


if __name__ == "__main__":
    main()
