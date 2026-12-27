"""Replay the exact units of both builds with LLVM inliner remarks enabled."""
from pathlib import Path
import os
import shlex
import shutil
import subprocess
import sys
import runs
from build import env, root, run, new

dest = root / "remarks"
dest.mkdir(exist_ok=True)


def remark(f):
    log = f.with_suffix(".remarks")
    if log.exists() and log.stat().st_size:
        return
    args = shlex.split(f.with_suffix(".args").read_text())
    assert args[0] == "-O3" and args[-2:] == ["-o", "-"]
    with f.open("rb") as stream, log.open("wb") as err:
        subprocess.run(["timeout", "-k5", "300", os.environ["VELT_ZIG"], "clang",
                        "-Rpass=inline", "-Rpass-missed=inline", *args],
                       stdin=stream, stdout=subprocess.DEVNULL, stderr=err, check=True)
    print(f.name, log.stat().st_size, flush=True)


def own(name):
    folder = dest / name
    src = runs.rows[name]
    if not (folder / "base").is_file():
        home = folder / "home"
        if not home.exists():
            shutil.copytree(root / "warm", home, symlinks=True)
        run([new, "build", "--release", src, "-o", folder / "base"],
            env("base", home, folder), src.parent, folder / "build.log")
    ref = runs.work / (name + "-base")
    print(name, "same executable", ref.read_bytes() == (folder / "base").read_bytes(), flush=True)
    assert list(folder.glob("*.ll"))
    for f in folder.glob("*.ll"):
        remark(f)
    for f in (root / "automatic-word" / (name + "-word-320-ir")).glob("*.ll"):
        remark(f)


if __name__ == "__main__":
    for name in sys.argv[1:]:
        own(name)
    for f in (root / "hooks-word").glob("*.ll"):
        src = f.read_bytes()
        if b"velt_hook_sched_box" in src and src.count(b"invoke ") < 100:
            remark(f)
