"""Writes the ring programs of the rows into a folder: each runs with no arguments.

    python3 mk_rings.py <crew memory page as text> <out dir>

The page is velt/cloud-46a45e54-ring-programs: sections "=== <path>" followed by the file. The va/*
programs read their number of rounds from the environment there; here it is fixed.
"""
import os
import sys

ROUNDS = {"async_one": 100000, "async_two": 100000}
DEFAULT = 300000

page, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
files = {}
name = None
for line in open(page):
    if line.startswith("=== "):
        name = line[4:].strip()
        files[name] = []
    elif name:
        files[name].append(line)
for path, lines in files.items():
    if not path.endswith(".velt"):
        continue
    kind, base = path.split("/")
    base = base[: -len(".velt")]
    src = "".join(lines)
    if kind == "va":
        n = ROUNDS.get(base, DEFAULT)
        src = src.replace('Number(process.env.N ?? "1000")', str(n))
        base = "var_" + base
        if "async function main" in src:
            src += "await main();\n"
        else:
            src += "main();\n"
    elif "\nmain();" not in src:
        src += "main();\n"
    open(os.path.join(out, base + ".velt"), "w").write(src)
    print(base)
