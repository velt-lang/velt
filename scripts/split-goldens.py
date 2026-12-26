#!/usr/bin/env python3
"""Goldens cut into a package and a program, run whole and by units (#7066).

A package in std's unit (`VELT_UNITS_PACKAGES`) is checked before its program exists, so an answer
about the whole program that its check settles alone is wrong for some program. Few goldens have a
package; this makes one of any: part of a golden's functions, classes and types become a package,
the rest is the program that imports it. A cut golden counts when the whole build still does what the
golden expects; then the build by units must do the same: output, errors and exit.

    scripts/split-goldens.py [--errors] [--cut half|all|bases] [--shard i/n] [--limit n] [filter...]

--errors: the goldens that expect compile errors. --cut: what goes into the package: the first half
of the declarations, all of them, or the classes and interfaces that others extend, whose
subclasses are the program's then. Prints what differs, with the cut program kept in the work directory, and how
many had the package in the unit or why it was checked with the program. Exit 1 on a difference.
"""
import argparse
import collections
import os
import random
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DECLARATION = re.compile(
    r"^(?:@\w[^\n]*\n)*(export )?(abstract class|class|async function\*?|function\*?|interface|type|enum)"
    r"\s+([A-Za-z_$][\w$]*)",
    re.M,
)
MANIFEST = (
    'import type {{ Package }} from "velt/package";\n\n'
    'export const pkg: Package = {{ version: "0.1.0", name: "{}"{} }};\n'
)

# Cut goldens known to differ, with why no program goes wrong: not counted as a difference.
KNOWN = {
    ("tests/golden/lang/errors/undefined_unsupported.velt", "all"): (
        "a function of the package that nobody calls sorts a (T | undefined)[], which is refused whole"
        " and, by units, once it is called or the package itself is checked"
    ),
}


def chunks(source):
    """The top-level statements of `source`, each with the comments before it."""
    out, current, depth, state, templates = [], [], 0, None, []
    for line in source.split("\n"):
        starts = line and not line[0].isspace() and not line.startswith(("}", ")", "]", "."))
        if current and starts and depth == 0 and state is None and not templates:
            out.append("\n".join(current))
            current = []
        current.append(line)
        i = 0
        while i < len(line):
            c = line[i]
            if state == "*":
                if line.startswith("*/", i):
                    state, i = None, i + 1
            elif state == "`":
                if c == "\\":
                    i += 1
                elif c == "`":
                    state = None
                elif line.startswith("${", i):
                    templates.append(depth)
                    depth, state, i = depth + 1, None, i + 1
            elif state:
                if c == "\\":
                    i += 1
                elif c == state:
                    state = None
            elif line.startswith("//", i):
                break
            elif line.startswith("/*", i):
                state, i = "*", i + 1
            elif c in "\"'`":
                state = c
            elif c in "{([":
                depth += 1
            elif c in "})]":
                depth -= 1
                if templates and depth == templates[-1]:
                    templates.pop()
                    state = "`"
            i += 1
        if state in ('"', "'"):
            state = None
    return out + ["\n".join(current)]


def cut(source, how):
    """The package's module and the program's, or None where there is nothing to cut."""
    imports, declared, rest = [], [], []
    for chunk in chunks(source):
        code = "\n".join(l for l in chunk.split("\n") if not l.startswith("//")).lstrip("\n")
        found = DECLARATION.match(code)
        if code.startswith("import "):
            imports.append(chunk)
        elif found and found[3] != "main":
            declared.append((found[3], code))
        else:
            rest.append(chunk)
    if len(declared) < 2:
        return None
    n = len(declared) if how == "all" else len(declared) // 2
    if how == "bases":
        # What others extend or implement, and the types it may name.
        based = set()
        for _, code in declared:
            for clause in re.findall(r"\b(?:extends|implements)\s+([^{]+)", code):
                based.update(re.findall(r"[A-Za-z_$][\w$]*", clause))
        types = ("interface", "type", "enum")
        base = lambda d: d[0] in based or DECLARATION.match(d[1])[2] in types
        if not any(name in based for name, _ in declared):
            return None
        declared.sort(key=lambda d: not base(d))
        n = sum(map(base, declared))
        if n == len(declared):
            return None
    names = [name for name, _ in declared[:n]]
    if len(set(names)) != len(names):
        return None
    exported = [
        re.sub(r"^((?:@\w[^\n]*\n)*)(?!export )", r"\1export ", code, count=1)
        for _, code in declared[:n]
    ]
    library = "\n".join(imports + exported) + "\n"
    imported = f'import {{ {", ".join(names)} }} from "lib";'
    own = [code for _, code in declared[n:]]
    return library, "\n".join(imports + [imported] + own + rest) + "\n"


def goldens(errors):
    kind = ".err" if errors else ".out"
    for directory, _, files in os.walk(os.path.join(ROOT, "tests", "golden")):
        # A package of its own, or a program that waits for others.
        if "package.velt" in files or re.search(r"http_server|tls|\.pending", directory):
            continue
        for name in files:
            if name.endswith(".velt") and name[:-5] + kind in files:
                yield os.path.join(directory, name)


class Program:
    """The directory a cut golden is run in."""

    def __init__(self, directory, velt):
        self.directory, self.velt = directory, velt
        self.units = os.path.join(directory, "units")
        for d in ("lib/src", "app", "units"):
            os.makedirs(os.path.join(directory, d), exist_ok=True)
        self.write("lib/package.velt", MANIFEST.format("lib", ""))
        depends = ', dependencies: { lib: { path: "../lib" } }'
        self.write("app/package.velt", MANIFEST.format("app", depends))

    def write(self, path, text):
        with open(os.path.join(self.directory, path), "w", encoding="utf-8") as f:
            f.write(text)

    def with_packages(self):
        return [u for u in os.listdir(self.units) if "-" in u and u.endswith(".unit")]

    def run(self, command, units):
        env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_UNITS")}
        env.update(
            NO_COLOR="1",
            VELT_STD=os.path.join(ROOT, "std"),
            VELT_BUILD_CACHE=os.path.join(self.directory, "cache"),
            VELT_BUILD_STAMP="off",
            VELT_CACHE_WARM="off",
        )
        if units:
            env.update(
                VELT_UNITS="2",
                VELT_UNITS_PACKAGES="all",
                VELT_UNITS_DISK=self.units,
                VELT_UNITS_MAKE="1",
                VELT_UNITS_SAY="1",
            )
            # Each cut golden has a package of its own: 25 MB that no other takes.
            for unit in self.with_packages():
                os.unlink(os.path.join(self.units, unit))
        try:
            ran = subprocess.run(
                [self.velt, command, "main.velt"],
                cwd=os.path.join(self.directory, "app"),
                env=env,
                capture_output=True,
                text=True,
                errors="replace",
                timeout=120,
            )
        except subprocess.TimeoutExpired:
            return None, ""
        said = "\n".join(l for l in ran.stderr.split("\n") if not l.startswith("velt-units"))
        return (ran.returncode, ran.stdout, said), ran.stderr


def expected(golden, result, errors):
    """Does the whole build of a cut golden do what the golden expects?"""
    if result is None:
        return False
    code, out, said = result
    with open(golden[:-5] + (".err" if errors else ".out"), encoding="utf-8") as f:
        want = f.read()
    if not errors:
        return out == want
    # The places are others, and the names of the files.
    messages = [l.split(" error: ", 1)[-1] for l in want.split("\n") if " error: " in l]
    return code != 0 and messages and all(m.strip() in said for m in messages)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--errors", action="store_true")
    p.add_argument("--cut", choices=["half", "all", "bases"], default="half")
    p.add_argument("--shard", default="0/1")
    p.add_argument("--limit", type=int, default=sys.maxsize)
    p.add_argument("--velt", default=os.path.join(ROOT, "target", "debug", "velt"))
    p.add_argument("--work", default=os.path.join(ROOT, "target", "split-goldens"))
    p.add_argument("filter", nargs="*")
    a = p.parse_args()
    shard, shards = map(int, a.shard.split("/"))
    kind = ("errors-" if a.errors else "outputs-") + a.cut
    program = Program(os.path.join(os.path.abspath(a.work), f"{kind}{shard}"), os.path.abspath(a.velt))
    found = sorted(g for g in goldens(a.errors) if not a.filter or any(f in g for f in a.filter))
    # The same order everywhere: a run cut short is a sample.
    random.Random(7066).shuffle(found)
    how, differ, ran = collections.Counter(), 0, 0
    for golden in found[shard::shards]:
        if ran == a.limit:
            break
        with open(golden, encoding="utf-8") as f:
            source = f.read()
        if re.search(r'from "\.|// requires|import\(|__filename|import\.meta', source):
            continue
        parts = cut(source, a.cut)
        if parts is None:
            continue
        program.write("lib/src/lib.velt", parts[0])
        program.write("app/main.velt", parts[1])
        command = "check" if a.errors else "run"
        whole, _ = program.run(command, False)
        if not expected(golden, whole, a.errors):
            how["not the golden's any more, cut"] += 1
            continue
        units, said = program.run(command, True)
        ran += 1
        why = re.search(r"with the program: (.*)", said)
        known = KNOWN.get((os.path.relpath(golden, ROOT).replace(os.sep, "/"), a.cut))
        if units != whole and known:
            how["known to differ: " + known] += 1
        elif units != whole:
            differ += 1
            kept = os.path.join(program.directory, "differ", os.path.basename(golden)[:-5])
            os.makedirs(kept, exist_ok=True)
            for name, text in zip(("lib.velt", "main.velt"), parts):
                with open(os.path.join(kept, name), "w", encoding="utf-8") as f:
                    f.write(text)
            pairs = zip(*(list(map(str, r or ["timed out"] * 3)) for r in (whole, units)))
            first = next((x, y) for x, y in pairs if x != y)
            print(f"DIFFERS {os.path.relpath(golden, ROOT)} ({why[1] if why else 'in the unit'})")
            lines = [t.split("\n") for t in first]
            at = next((i for i, (x, y) in enumerate(zip(*lines)) if x != y), min(map(len, lines)))
            for name, text in zip(("whole", "units"), lines):
                print(f"    {name}: {(text[at:at + 1] or ['<end>'])[0][:300]}", flush=True)
        if why:
            how["with the program: " + why[1]] += 1
        elif "built whole-program" in said:
            how["built whole"] += 1
        elif program.with_packages():
            how["IN THE UNIT"] += 1
        else:
            how["without a unit"] += 1
        if ran % 25 == 0:
            print(f"{ran} run, {differ} differ", flush=True)
    print(f"END {ran} run, {differ} differ")
    for what, n in how.most_common():
        print(f"{n:6} {what}")
    sys.exit(1 if differ else 0)


if __name__ == "__main__":
    main()
