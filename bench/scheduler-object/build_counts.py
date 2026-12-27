"""Linux hardware counter, one full driver tree. Use ICOUNT=/path/to/icount."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from build import compiler, env, inputs, root, run, warmed
import rule
import word

counter = os.environ["ICOUNT"]
work = root / os.environ.get("COUNT_DIR", "hardware")
work.mkdir(exist_ok=True)
limits = {"160": 160, "320": 320, "960": 960, "flat": -320}


def instructions(path):
    data = path.read_text()
    assert "NOT counted" not in data, path
    matches = re.findall(r"^icount (\d+) instructions$", data, re.M)
    assert len(matches) == 1, path
    return int(matches[0])


def measure(name, arm):
    dest = work / f"{name}-{arm}"
    if (dest / "edit.json").exists():
        return
    dest.mkdir()
    home = dest / "home"
    tree = dest / "src"
    for src, dst in ((warmed(arm), home), (root / ("old" if arm == "old" else "new"), tree)):
        subprocess.run(["cp", "-a", "--reflink=auto", src, dst], check=True)
    source = tree / inputs[name]
    src = source.read_text()
    assert 'console.log("edit' not in src
    exe = compiler(arm)
    e = dict(env(arm, home), VELT_CLANG=str(root / "iclang.sh"), VELT_JOBS="1")
    expected = rule.selected(root / (name + "-B"), rule.halves("install"))
    assert bool(expected) == (name in ("readfile", "http_hello", "chat"))
    if arm in limits:
        exe = root / "word/bin/veltc"
        e.update(VELT_TRIAL="B")
        if expected:
            e.update(IMPORT_LIMIT=str(limits[arm]), IMPORT_IN=str(root / "hooks-word" / expected),
                     FACT_PROGRAM=name, FACT_VALUE=str(word.answer(name)))
    if name == "chat":
        if arm == "old":
            assert any((tree / "packages/sqlite/target/velt-native").rglob("*.a"))
        else:
            assert (home / "cache/git-native/velt.db.sqlite").is_dir()
    out = dest / "out"
    for stage in ("first", "edit"):
        directory = dest / stage
        directory.mkdir()
        if stage == "edit":
            source.write_text(src.replace("console.log(", 'console.log("edit"); console.log(', 1))
            assert source.read_text() != src
        log = directory / "build.log"
        print(time.ctime(), name, arm, stage, "start", flush=True)
        run([counter, exe, "build", "--release", "--timings", source, "-o", out],
            dict(e, IR_DIR=str(directory)), source.parent, log)
        assert not any(s in log.read_text() for s in ("Building native", "sqlite3.c")), log
        if arm in limits:
            assert rule.selected(out, rule.halves("word")) == expected, out
        elif arm == "B":
            assert rule.selected(out, rule.halves("install")) == expected, out
        elif arm == "base":
            assert rule.selected(out, rule.halves("install")) is None, out
        files = list(directory.glob("*.ll"))
        assert files
        probes = list(directory.glob("*.probe"))
        assert len(probes) == (len(files) if arm in limits and expected else 0)
        section = subprocess.check_output(["size", "-A", out], text=True)
        code = int(re.search(r"^\.text\s+(\d+)", section, re.M)[1])
        gross = instructions(log)
        probe = sum(instructions(f) for f in probes)
        row = dict(name=name, arm=arm, stage=stage, gross=gross, probe=probe, net=gross-probe,
                   units=len(files), lines=sum(p.read_bytes().count(b"\n") for p in files),
                   definitions=sum(p.read_bytes().count(b"\ndefine ") for p in files),
                   bytes=out.stat().st_size, text=code)
        print(row, flush=True)
        (dest / (stage + ".json")).write_text(json.dumps(row))
        if name in ("hello", "readfile", "wordfreq"):
            output = directory / "output"
            run([out], e, tree, output)
            assert ("edit" in output.read_text().splitlines()) == (stage == "edit")


if __name__ == "__main__":
    for name in sys.argv[1].split(","):
        for arm in sys.argv[2].split(","):
            measure(name, arm)
