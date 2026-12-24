#!/usr/bin/env python3
"""Goldens in a program where a `Proxy` may stand for their classes' objects.

A class an `any` is converted to, in a program with a `new Proxy`, is lowered for objects that may be
proxies (velt_vir `lower/proxy_typed.rs`). This adds such a conversion for every class of a golden, in
a function that never runs, and compares what the program prints with the golden's `.out`: nothing
may change (#5909).

    scripts/never-made-proxy.py [-j N] [--velt target/debug/velt] [--keep DIR] [name part ...]

Prints one line for each golden that differs, then the counts:

    diff      other output, exit code 0
    stop <n>  ended with that code (a message may be on stderr: --keep has it)
    refused   the compiler reports errors
    blocks    the same output, but other counts of blocks allocated and freed than without the lines

Goldens that name `Proxy`, import a module, expect an exit code or stderr, or have `// check:` lines
are left out. The exit code is 1 when a golden differs.
"""

import argparse
import concurrent.futures
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
CLASS = re.compile(r"^(?:export )?class (\w+)(?=\s*(?:\{|extends|implements))", re.M)
MAIN = re.compile(r"^(?:async )?function main\(\)[^{]*\{\n", re.M)
WRAP = """
function neverWrap<T extends object>(t: T): T {
  return new Proxy(t as any, { get: (o: any, k: any) => o[k] }) as T;
}
export function neverMade(x: any): void {
%s}
"""
# Never true, which the compiler doesn't know. In `main` where there is one: a statement beside it
# would keep Velt from calling it.
CALL = "if (performance.now() < 0) {\n  neverMade(null);\n}\n"


def with_proxy(source: str) -> str:
    """`source` with the lines that make its classes ones a proxy may stand for."""
    classes = dict.fromkeys(CLASS.findall(source))
    source += WRAP % "".join(f"  neverWrap(x as {c});\n" for c in classes)
    main = MAIN.search(source)
    if main is None:
        return source + CALL
    return source[: main.end()] + CALL + source[main.end() :]


def goldens(parts: list[str]) -> list[pathlib.Path]:
    """The goldens this can say something about."""
    found = []
    for path in sorted((ROOT / "tests/golden").glob("*/*.velt")):
        if path.parent.name != "lang" and not re.fullmatch(r"m\d+", path.parent.name):
            continue
        if parts and not any(p in path.stem for p in parts):
            continue
        if not path.with_suffix(".out").exists():
            continue
        if path.with_suffix(".code").exists() or path.with_suffix(".stderr").exists():
            continue
        source = path.read_text(encoding="utf-8")
        if "Proxy" in source or "// check:" in source or "import " in source:
            continue
        if CLASS.search(source):
            found.append(path)
    return found


def run(velt: str, program: pathlib.Path) -> tuple[int, bytes, str]:
    """The exit code, standard output and standard error of `program`."""
    env = dict(os.environ, VELT_RC_STATS="1", VELT_DEBUG_ALLOC="1")
    env.setdefault("VELT_STD", str(ROOT / "std"))
    try:
        r = subprocess.run(
            [velt, "run", program.name],
            cwd=program.parent,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=120,
        )
    except subprocess.TimeoutExpired:
        return 124, b"", "timed out"
    return r.returncode, r.stdout.replace(b"\r\n", b"\n"), r.stderr.decode("utf-8", "replace")


def blocks(err: str) -> str | None:
    """The last count of blocks allocated and freed."""
    counts = re.findall(r"blocks=(\d+/\d+)", err)
    return counts[-1] if counts else None


def unequal(counts: str | None) -> bool:
    return counts is not None and len(set(counts.split("/"))) > 1


def check(velt: str, golden: pathlib.Path, work: pathlib.Path) -> str | None:
    """What is different about `golden` with the lines, if anything."""
    place = work / golden.parent.name
    program = place / golden.name
    program.write_text(with_proxy(golden.read_text(encoding="utf-8")), encoding="utf-8")
    code, out, err = run(velt, program)
    program.with_suffix(".stdout").write_bytes(out)
    program.with_suffix(".stderr").write_text(err, encoding="utf-8")
    expected = golden.with_suffix(".out").read_bytes().replace(b"\r\n", b"\n")
    if code == 1 and re.search(r"\berror: ", err):
        return "refused"
    if code != 0:
        return f"stop {code}"
    if out != expected:
        return "diff"
    if unequal(blocks(err)):
        plain = place / f"plain_{golden.name}"
        shutil.copy(golden, plain)
        if not unequal(blocks(run(velt, plain)[2])):
            return "blocks"
    return None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("-j", type=int, default=max(1, (os.cpu_count() or 2) // 2), help="programs at a time")
    ap.add_argument("--velt", default=str(ROOT / "target/debug/velt"))
    ap.add_argument("--keep", type=pathlib.Path, help="keep the programs and their output here")
    ap.add_argument("parts", nargs="*", help="only goldens with one of these in their name")
    a = ap.parse_args()
    chosen = goldens(a.parts)
    with tempfile.TemporaryDirectory() as tmp:
        work = a.keep.resolve() if a.keep else pathlib.Path(tmp)
        for d in {g.parent.name for g in chosen}:
            (work / d).mkdir(parents=True, exist_ok=True)
        counts: dict[str, int] = {}
        with concurrent.futures.ThreadPoolExecutor(a.j) as pool:
            results = pool.map(lambda g: check(a.velt, g, work), chosen)
            for golden, what in zip(chosen, results):
                counts[what or "same"] = counts.get(what or "same", 0) + 1
                if what:
                    print(f"{what:9} {golden.parent.name}/{golden.stem}", flush=True)
    print(", ".join(f"{k}: {v}" for k, v in sorted(counts.items())) or "no golden matches")
    return 0 if set(counts) <= {"same"} else 1


if __name__ == "__main__":
    sys.exit(main())
