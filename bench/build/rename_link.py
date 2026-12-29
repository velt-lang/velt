"""WORK=<new> VELT_ZIG=<pinned> python3 rename_link.py old plain [guided].
Only writes in WORK. The unlink and direct cases are isolated timing experiments.
"""
import json
import os
import random
import re
import statistics
import subprocess as sp
import sys
import tarfile
import time
from pathlib import Path
from publish_link import exchange

w = Path(os.environ["WORK"]).resolve()
w.mkdir()
text = 'import { readFile } from "velt/fs";\nconst text = await readFile("a.txt");\nconsole.log(text);\n'
def now():
    return time.time_ns() / 1e6
sides = {}
labels = ["old","plain","guided"][:len(sys.argv)-1] + ["control"]
for k, path in zip(labels, [*sys.argv[1:],sys.argv[1]]):
    root = Path(path).resolve()
    home = w / k
    home.mkdir()
    env = dict(PATH="/usr/bin:/bin", HOME=str(home), VELT_HOME=str(home/"velt"),
               VELT_LINKER="bundled", VELT_ZIG=os.environ["VELT_ZIG"])
    cli = root / "bin/velt"
    lld = root / "lib/velt/lld"
    sp.run([cli,"cache","warm"],cwd=home,env=env,check=True)
    (home/"src.velt").write_text(text)
    cmd = [cli,"build","-v","src.velt","-o","app"]
    archive = home/"link.tar"
    p = sp.run(cmd,cwd=home,env=dict(env,LLD_REPRODUCE=str(archive),VELT_STD_OBJECT_STATS="1",
               VELT_UNITS_SAY="1"),check=True,capture_output=True,text=True)
    assert "built whole-program" not in p.stderr
    if k in ("plain", "guided"):
        assert "object found" in p.stderr
    print(k,"hooks found",p.stderr.count("object found"),"output bytes",(home/"app").stat().st_size)
    with tarfile.open(archive) as f:
        f.extractall(home,filter="data")
    d = home/"link"
    rsp = (d/"response.txt").read_text()
    assert "--chroot ." in rsp
    (d/"audit.rsp").write_text(re.sub(r"(?m)^-rpath (?!/)","-rpath /",rsp))
    sides[k] = (home,env,cmd,[lld,"-flavor","gnu","@audit.rsp"])
rows = {k:{} for k in sides}
for i in range(-2,int(os.getenv("N","41"))):
    for k in random.sample(list(sides),len(sides)):
        home, env, cmd, lld = sides[k]
        d = home/"link"
        (home/"src.velt").write_text(text + f"console.log({i+100});\n")
        p = sp.run(cmd,cwd=home,env=env,capture_output=True,text=True,check=True)
        link = float(re.search(r"velt: link\s+([0-9.]+)",p.stderr)[1])
        assert link>0 and "up to date" not in p.stderr
        row = dict(stage=link)
        for mode in random.sample(["replace","unlink","direct","trace","exchange"],5):
            dst = d/mode
            tmp = dst if mode=="direct" else d/"fresh"
            args = [*lld,"-o",tmp.name]
            if mode=="trace":
                args += ["--time-trace=t.json","--time-trace-granularity=1"]
            a = now()
            sp.run(args,cwd=d,env=env,check=True)
            b = now()
            if mode=="unlink":
                dst.unlink(missing_ok=True)
            c = now()
            if mode=="exchange" and i!=-2:
                exchange(tmp,dst)
                tmp.unlink()
            elif mode!="direct":
                tmp.replace(dst)
            e = now()
            row[mode] = e-a
            row[mode+"-child"] = b-a
            row[mode+"-rename"] = e-c
            if mode=="unlink":
                row["unlink-only"] = c-b
            if mode=="trace":
                data = json.loads((d/"t.json").read_text())
                run, = [x for x in data["traceEvents"] if x["name"]=="ExecuteLinker"]
                start = (data["beginningOfTime"]+run["ts"])/1000
                row["startup"] = start-a
                row["execute"] = run["dur"]/1000
                row["tail+trace"] = b-start-row["execute"]
        if i==-1:
            assert all((d/m).read_bytes()==(d/"replace").read_bytes()
                       for m in ("direct","unlink","trace","exchange"))
        row["stage-replay"] = link-row["replace"]
        if i>=0:
            for field,value in row.items():
                rows[k].setdefault(field,[]).append(value)
(w/"timings.json").write_text(json.dumps(rows))
print("median ms",*sides)
for field in next(iter(rows.values())):
    print(field,*[round(statistics.median(r[field]),3) for r in rows.values()])
