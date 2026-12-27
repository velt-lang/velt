"""Count one warmed first build and one edit through both velt and the pinned clang."""
from pathlib import Path
import os
import re
import shutil
import subprocess
import sys
import time

from build import compiler, env, inputs, root, warmed


def total(files):
    return sum(int(re.search(r"^summary: (\d+)", f.read_text(), re.M)[1]) for f in files)


def measure(name, arm):
    dest = root / ("count-" + name + "-" + arm)
    dest.mkdir(exist_ok=True)
    home = dest / "home"
    if not home.exists():
        subprocess.run(["cp", "-a", "--reflink=auto", warmed(arm), home], check=True)
    tree = dest / "src"
    if not tree.exists():
        original = root / ("old" if arm == "old" else "new")
        subprocess.run(["cp", "-a", "--reflink=auto", original, tree], check=True)
    source = tree / inputs[name]
    src = source.read_text()
    assert 'console.log("edit' not in src
    e = dict(env(arm, home), VELT_CLANG=str(root / "cgclang.sh"), VELT_JOBS="2")
    if name == "chat" and arm != "old":
        assert (home / "cache/git-native/velt.db.sqlite").is_dir()
    try:
        for i, stage in enumerate(("first", "edit")):
            directory = dest / stage
            directory.mkdir()
            if i:
                source.write_text(src.replace("console.log(", 'console.log("edit"); console.log(', 1))
                assert source.read_text() != src
            cmd = ["timeout", "-k10", "5400", "valgrind", "--quiet", "--tool=cachegrind",
                   "--cache-sim=no", "--trace-children=no",
                   "--cachegrind-out-file=" + str(directory / "compiler.cg"),
                   compiler(arm), "build", "--release", "--timings", source, "-o", dest / "out"]
            log = directory / "build.log"
            print(time.ctime(), arm, stage, "start", flush=True)
            with log.open("wb") as stream:
                subprocess.run(cmd, cwd=source.parent, env=dict(e, CG_DIR=str(directory)),
                               stderr=stream, stdout=stream, check=True)
            data = log.read_text()
            assert not any(s in data for s in ("Building native", "can't be used",
                                               "linked a debug build")), log
            velt = total([directory / "compiler.cg"])
            clang = total(directory.glob("clang-*.cg"))
            units = len(list(directory.glob("*.args")))
            assert units and clang
            print(name, arm, stage, "units", units, "velt", velt, "clang", clang,
                  "total", velt + clang, "bytes", (dest / "out").stat().st_size, flush=True)
    finally:
        source.write_text(src)


if __name__ == "__main__":
    for arm in sys.argv[2:]:
        measure(sys.argv[1], arm)
