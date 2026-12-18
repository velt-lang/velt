#!/usr/bin/env python3
"""$VELT_LINKER of a counting build (README.md): renames the mimalloc calls in copies of the
program's objects, so the compiler's own output stays as it was, and links shim.c's counters."""
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
CALLS = ["malloc", "zalloc", "malloc_aligned", "zalloc_aligned", "realloc", "realloc_aligned", "free"]


def counted(path, out):
    """A copy of the object `path` in `out` that calls the counters; other arguments as they are."""
    if not path.endswith(".o") or not os.path.exists(path):
        return path
    with open(path, "rb") as f:
        data = f.read()
    for call in CALLS:
        # Names of one length, so the string table keeps its offsets.
        data = data.replace(f"_mi_{call}\0".encode(), f"_zi_{call}\0".encode())
    copy = os.path.join(out, f"{len(os.listdir(out))}_{os.path.basename(path)}")
    with open(copy, "wb") as f:
        f.write(data)
    return copy


with tempfile.TemporaryDirectory() as tmp:
    shim = os.path.join(tmp, "shim.o")
    subprocess.run(["cc", "-O2", "-fno-omit-frame-pointer", "-c", os.path.join(HERE, "shim.c"), "-o", shim], check=True)
    objects = os.path.join(tmp, "objects")
    os.mkdir(objects)
    args = []
    for arg in sys.argv[1:]:
        if arg.startswith("@"):
            with open(arg[1:]) as f:
                args += [counted(line.strip().strip('"'), objects) for line in f if line.strip()]
        else:
            args.append(counted(arg, objects))
    sys.exit(subprocess.run(["cc", *args, shim]).returncode)
