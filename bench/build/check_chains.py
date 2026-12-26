#!/usr/bin/env python3
"""Errors as a user makes and mends them: does `velt check` over a used cache say what one from
nothing says?

    bench/build/check_chains.py VELT WORK [--jobs N] [--always] [--list FILE] PROGRAM[:EDITED][@module]...

For each program, in one place and over one cache: a check, then for each kind of error (a wrong
type, a name that doesn't exist, a promise nobody waits for, a thrown type the function doesn't
allow) three edits: the error put in, moved down two lines, and taken out. After each the user's
check (no VELT_ variable set but the cache's) is compared with one from nothing (`VELT_UNITS=off`,
no build cache): the exit code, the output and the messages, byte for byte. A program with errors
of its own is as good as one without. A small program is checked whole whatever is on disk: with
`--always` the user's checks take std's unit all the same (`VELT_UNITS=always`).

PROGRAM, EDITED, the caches and `--list` are as in edit_chains.py. EDITED may be a file of a package
the program uses: give such a program a run of its own, as the package is every program's. With
`@module` the errors are made in a new module that the program imports.

A row per step goes to WORK/steps.tsv: program, step, result (`same`, `DIFF`, or `STOP`: the compiler stopped itself or didn't end), how the user's check
went (`unit`, `whole` or `silent`: it said nothing of std's unit), its exit code, the milliseconds of
both, and whether the error was seen: `seen` when the messages name what the edit put in, `gone` when
they are the first check's again, else `NOT SEEN` or `NOT GONE`. A program with errors of syntax
shows none of the edits. The texts of a step that is not `same` are kept in WORK/w/<program>, and
the exit code is then 1.
"""

import argparse
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import edit_chains as ec

# Each kind: what goes into a function's body, what goes to the end of the file, what a message names.
KINDS = {
    "type": ('  const editedType: number = "text";\n', "", '"text"|f64, found string'),
    "name": ("  editedMissing(1);\n", "", "editedMissing"),
    "promise": (
        "  editedLater();\n",
        "\nasync function editedLater(): Promise<number> {\n  return 1;\n}\n",
        "editedLater",
    ),
    "throws": (
        "",
        "\nfunction editedThrows(): void throws RangeError {\n"
        '  throw new TypeError("edited");\n}\n',
        "editedThrows",
    ),
}
MODULE = "export function editedModule(): number {\n  return 1;\n}\n"


def with_error(text, kind, moved):
    """`text` with the error of `kind` in its `main`, else its first function, or at its end."""
    body, end, _ = KINDS[kind]
    gap = "\n\n" if moved else ""
    if not body:
        return text.rstrip("\n") + "\n" + gap + end
    f = re.search(ec.FUNCTION.format("main"), text, re.M) or re.search(
        ec.FUNCTION.format(r"\w+"), text, re.M
    )
    if f:
        return text[: f.end()] + gap + body + text[f.end() :].rstrip("\n") + "\n" + end
    return text.rstrip("\n") + "\n\nfunction editedFn(): void {\n" + gap + body + "}\n" + end


def steps(text):
    yield "check", None, text
    for kind in KINDS:
        yield f"{kind} in", kind, with_error(text, kind, False)
        yield f"{kind} moved", kind, with_error(text, kind, True)
        yield f"{kind} out", None, text


class Checks(ec.Chains):
    def check(self, program, env):
        start = time.monotonic()
        try:
            p = subprocess.run(
                [self.velt, "check", self.repo / program],
                env={**self.env, **env},
                cwd=self.repo,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                errors="replace",
                timeout=300,
            )
            code, out, text = p.returncode, p.stdout, p.stderr
        except subprocess.TimeoutExpired:
            code, out, text = "timeout", "", ""
        lines = text.split("\n")
        said = [line for line in lines if line.startswith("velt-units:")]
        rest = "\n".join(line for line in lines if not line.startswith("velt-units:"))
        # A stop of the compiler names its thread's number, another one each time.
        rest = re.sub(r"(thread '[^']*' )\(\d+\)", r"\1(n)", rest)
        return (code, out, rest), said, int((time.monotonic() - start) * 1000)

    def chain(self, arg):
        files, _, module = arg.partition("@")
        program, _, edited = files.partition(":")
        path = self.repo / (edited or program)
        original = path.read_text()
        directory = self.work / "w" / re.sub(r"\W", "_", arg)
        directory.mkdir(parents=True, exist_ok=True)
        own = path.with_name(f"edited_{path.stem.replace('.', '_')}_module.velt")
        target, text = path, original
        first = None
        try:
            if module:
                name = own.name.removesuffix(".velt")
                path.write_text(
                    f'import {{ editedModule }} from "./{name}";\n'
                    + original.rstrip("\n")
                    + "\nconst editedOne = editedModule();\n"
                )
                target, text = own, MODULE
            for i, (step, kind, source) in enumerate(steps(text)):
                target.write_text(source)
                user, units, ms = self.check(program, {"VELT_UNITS_SAY": "1", **self.asked})
                fresh, _, ms0 = self.check(program, {"VELT_UNITS": "off", "VELT_BUILD_CACHE": "off"})
                first = first or fresh
                result = "same" if user == fresh else "DIFF"
                if "ICE: " in user[2] + fresh[2] or not {user[0], fresh[0]} <= {0, 1}:
                    result = "STOP"
                if result != "same":
                    self.failed = True
                    (directory / f"{i}.edited.velt").write_text(source)
                    for which, (code, out, said) in (("user", user), ("fresh", fresh)):
                        kept = f"exit {code}\n-- stdout\n{out}\n-- stderr\n{said}"
                        (directory / f"{i}.{which}.txt").write_text(kept)
                if kind:
                    seen = "seen" if re.search(KINDS[kind][2], fresh[2]) else "NOT SEEN"
                else:
                    seen = "" if i == 0 else "gone" if fresh == first else "NOT GONE"
                whole = any("whole" in u or "can't serve" in u for u in units)
                unit = any("loaded from disk" in u for u in units) and not whole
                side = "unit" if unit else "whole" if units else "silent"
                self.row(arg, step, result, side, user[0], ms, ms0, seen)
        except Exception as e:  # one program's trouble must not end the others' chains
            self.failed = True
            self.row(arg, "SCRIPT ERROR", repr(e)[:300])
        finally:
            path.write_text(original)
            own.unlink(missing_ok=True)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("velt", type=Path)
    p.add_argument("work", type=Path)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--list", type=Path, help="a file of programs, one a line")
    p.add_argument("--always", action="store_true", help="the user's checks with VELT_UNITS=always")
    p.add_argument("programs", nargs="*")
    a = p.parse_args()
    programs = a.programs + (a.list.read_text().split() if a.list else [])
    checks = Checks(a.velt.resolve(), ec.copied(a.work))
    checks.asked = {"VELT_UNITS": "always"} if a.always else {}
    with ThreadPoolExecutor(a.jobs) as pool:
        list(pool.map(lambda g: [checks.chain(x) for x in g], ec.together(checks.repo, programs)))
    sys.exit(1 if checks.failed else 0)


if __name__ == "__main__":
    main()
