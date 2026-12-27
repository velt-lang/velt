"""Run a materialized scheduler cut with exact module checks, one Linux job at a time."""
from pathlib import Path
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time

from build import env, root, inputs, run, new
from build_counts import instructions, counter
import rare_plan
import rare_key
import rare_source
import runs
import inventory


def validate(name, dest):
    values = json.loads((dest / "values.json").read_text())
    if values != rare_source.proof(name):
        raise ValueError(f"{name}: inconsistent or missing fact")
    obj = Path((dest / "object").read_text())
    table = json.loads(obj.with_name("index.json").read_text())
    flags = {s for s in table["state"] if s.startswith("rare_flag_")}
    if not flags.issubset({"rare_flag_" + k for k in values}):
        raise ValueError("unanswered fact")
    entries = list(dest.glob("*/entry"))
    assert len(entries) == 1
    text = entries[0].with_name("prepared.ll").read_text()
    actual = re.findall(r"^@rare_flag_(\w+) = hidden constant i8 ([01])$", text, re.M)
    if sorted(actual) != sorted((k, str(v)) for k, v in values.items()):
        raise ValueError("wrong or missing fact definition")
    return (rare_key.compiler("install") == (root / "rare-compiler").read_text()
            and rare_key.inputs(dest) == (dest / "stamp").read_text())


def build(name):
    is_bench = name in runs.rows
    dest = root / os.getenv("CUT_DIR", "cut") / name
    out = root / os.environ.get("RARE_OUT", "measured") / name
    out.mkdir(parents=True, exist_ok=True)
    path = out / (name+"-rare")
    record = out / "results.json"
    if record.is_file():
        return json.loads(record.read_text())
    selected = (name != "hello" and (dest / "stamp").exists() and validate(name, dest))
    if not selected:
        print(name, "ordinary build", flush=True)
    home = out / "home"
    if not home.exists():
        subprocess.run(["cp", "-a", "--reflink=auto", root / "warm", home], check=True)
    if is_bench:
        src = runs.rows[name]
    elif name == "hello":
        src = root / "new" / inputs[name]
    else:
        src = root / "hardware" / (name+"-base/src") / inputs[name]
        original = (root / "new" / inputs[name]).read_text()
        assert src.read_text() in (original, original.replace(
            "console.log(", 'console.log("edit"); console.log(', 1))
        src.write_text(original)
    if name == "chat":
        assert (home / "cache/git-native/velt.db.sqlite").is_dir()
    folder = out / "ir"
    folder.mkdir(exist_ok=True)
    e = dict(env("base", home), VELT_CLANG=str(root / ("iclang.sh" if not selected
                                                      else "cut-clang.sh")),
             CUT=str(dest), IR_DIR=str(folder), VELT_JOBS="1")
    log = out / "build.log"
    print(time.ctime(), name, "build", flush=True)
    run([counter, new, "build", "--release", "--timings", src, "-o", path],
        e, src.parent, log)
    data = log.read_text()
    assert "Building native" not in data and "Cranelift" not in data
    ir = list(folder.glob("*.ll"))
    if selected:
        assert len(ir) == len(rare_plan.inputs(name))
        assert len(list(folder.glob("*.merged"))) == 1
    size = subprocess.check_output(["size", "-A", path], text=True)
    row = dict(name=name, selected=selected, file=path.stat().st_size,
               text=int(re.search(r"^\.text\s+(\d+)", size, re.M)[1]),
               lines=sum(p.read_bytes().count(b"\n") for p in ir),
               instructions=instructions(log))
    if is_bench:
        expected = runs.sample(name, runs.work / (name + "-base"))[1]
        assert runs.sample(name, path)[1] == expected
        count = runs.sample(name, path, True)
        before = json.loads((runs.work / (name + ".ir.json")).read_text())["base"]
        row.update(base=before, run=count, delta=round(100*(count/before-1), 3))
    if name in ("hello", "readfile"):
        run([path], e, root/"new", out/"stdout")
        assert (out/"stdout").read_bytes() == (root/(name+"-base--1-first.out")).read_bytes()
    record.write_text(json.dumps(row))
    return row


if __name__ == "__main__":
    signal.signal(signal.SIGALRM, runs.expired)
    for name in sys.argv[1:] or inventory.targets:
        print(build(name), flush=True)
