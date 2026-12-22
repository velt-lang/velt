#!/usr/bin/env python3
"""Which functions of a program could #5375 hit: the params that a velt with the bug marks `frozen`
and a fixed one does not. A release build may read such a param's fields once although a call
writes them.

How to:
 1. Build this branch: cargo build --release -p veltc --bin velt && \\
    cargo build --release -p velt_rt -p velt_rt_shared
 2. For a program's entry file, with velt 0.6.0's binary and std and this branch's:
      scripts/frozen_marks.py --old VELT_060 STD_060 --new target/release/velt std src/main.velt
    (several entry files: one after another; std may be `-` for the one a velt finds itself)
 3. No line printed below the summary: no function of the program is affected.
 4. For each line, read the function: it is wrong if, in a loop, it reads a field (an array's
    length) of that param that a function it calls in the loop changes, through that param or
    through another one that may be the same object (`total(b, b)`, `total(b.part, b)`). `LOOP`
    marks the likely ones; read all of them, as a read in a small helper is not seen.
 5. A program that either velt does not build is reported as SKIP: it was not checked.

Checked on 137 small programs v0.6.0 gets wrong: each has a line here, 119 of them with LOOP."""
import argparse
import os
import re
import subprocess
import sys
import tempfile


def functions(vir):
    """Function symbol -> its VIR text."""
    out = {}
    for chunk in re.split(r"\n(?=fn#)", vir):
        m = re.match(r"fn#\d+ \S+ (.*?)\((?=[^()]*(?:\([^)]*\)[^()]*)*\) ->)", chunk)
        if m:
            out[m[1]] = chunk
    return out


def params(text):
    """Param number -> (its marks, its name)."""
    found = re.finditer(r"\n  param _(\d+): \S+ \[(.*?)\](?: // (.*))?", text)
    return {int(m[1]): (set(m[2].split()), (m[3] or f"_{m[1]}").strip()) for m in found}


def loops(text):
    """The text of each loop of a function (the blocks of a cycle)."""
    blocks, cur = {}, None
    for line in text.split("\n"):
        m = re.match(r"\s*(bb\d+):", line)
        if m:
            cur = m[1]
            blocks[cur] = []
        elif cur:
            blocks[cur].append(line)
    nexts = {b: [x for x in re.findall(r"\bbb\d+\b", " ".join(ls[-3:])) if x in blocks]
             for b, ls in blocks.items()}

    def reach(b):
        seen, work = set(), list(nexts[b])
        while work:
            x = work.pop()
            if x not in seen:
                seen.add(x)
                work += nexts[x]
        return seen
    reached = {b: reach(b) for b in blocks}
    done = set()
    for b in blocks:
        if b in reached[b] and b not in done:
            cycle = {x for x in reached[b] if b in reached[x]}
            done |= cycle
            yield "\n".join("\n".join(blocks[x]) for x in cycle)


def in_loop(text, i):
    """A loop of the function reads through param `i` and calls a function."""
    names = {f"_{i}"}
    for _ in range(4):
        for m in re.finditer(r"\n\s*(_\d+) = (?:use )?(_\d+)\s*(?:;|//|\n)", text):
            if m[2] in names:
                names.add(m[1])
    n = "(?:" + "|".join(names) + ")"
    return any(re.search(r"\(\*" + n + r"\b", body) and re.search(r"\bcall ", body)
               for body in loops(text))


def vir(side, path, home):
    velt, std = side
    env = dict(os.environ, VELT_HOME=home)
    if std != "-":
        env["VELT_STD"] = os.path.abspath(std)
    r = subprocess.run([os.path.abspath(velt), "build", "--emit=vir", path], env=env,
                       capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else None


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("--old", nargs=2, required=True, metavar=("VELT", "STD"))
    ap.add_argument("--new", nargs=2, required=True, metavar=("VELT", "STD"))
    ap.add_argument("files", nargs="+")
    args = ap.parse_args()
    seen, lines, skipped = 0, [], 0
    with tempfile.TemporaryDirectory() as home:
        for path in args.files:
            old, new = (vir(side, path, os.path.join(home, name))
                        for side, name in ((args.old, "old"), (args.new, "new")))
            if old is None or new is None:
                skipped += 1
                print(f"SKIP {path}: {'the old' if old is None else 'the new'} velt does not build it")
                continue
            old, new = functions(old), functions(new)
            seen += len(old)
            for name in old.keys() & new.keys():
                after = params(new[name])
                for i, (marks, param) in params(old[name]).items():
                    if "frozen" in marks and "frozen" not in after.get(i, (set(), ""))[0]:
                        lines.append(("LOOP" if in_loop(old[name], i) else "    ", name, param, path))
    print(f"{len(args.files) - skipped} programs, {skipped} skipped, {seen} functions, "
          f"{len(lines)} params to look at")
    for line in sorted(set(lines), key=lambda x: (x[0] != "LOOP", x)):
        print("\t".join(line))


if __name__ == "__main__":
    sys.exit(main())
