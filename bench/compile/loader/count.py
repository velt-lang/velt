"""Run from the measurement directory. Four cores, populated home, enforced fresh checks."""
import csv
import json
import os
from pathlib import Path
import re
import resource
import statistics
import subprocess
import sys
import time

root = Path.cwd()
cases = {"service99":"service99/main.velt", "service20":"service20/main.velt",
         "chat":"bench/chat/velt/server.velt","hello":"small/hello.velt"}
bins = root / "profile-prefix"
slots = ["other","read","hash","parse","resolve","snapshot","register","globals"]
counter = Path(os.environ.get("ICOUNT", "icount"))
def cpu():
    r = resource.getrusage(resource.RUSAGE_CHILDREN)
    return r.ru_utime + r.ru_stime

def once(case, i):
    path = root/"profiles"/f"{case}-{i}.log"
    e = dict(os.environ, VELT_HOME=str(root/"profile-home"), VELT_CACHE_WARM="off",
             VELT_BUILD_STAMP="off", VELT_NATIVE_FROM_SOURCE="1", VELT_SEMA_THREADS="4",
             VELT_STD=str(bins/"std"))
    cmd = ["timeout","-k5","150", "taskset", "-c", "0-3", counter, bins/"bin/veltc",
           "check","-v", cases[case]]
    load = os.getloadavg()[0]
    with path.open("w") as log:
        begin = cpu()
        t = time.monotonic_ns()
        p = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT, cwd=root/"new",
                           env=e, start_new_session=True)
        wall = (time.monotonic_ns()-t)/1e6
        total_cpu = (cpu()-begin)*1000
    out = path.read_text()
    if p.returncode or "NOT counted" in out or "can't be used" in out:
        raise RuntimeError(case, p.returncode, out[-1200:])
    readings = re.findall(r"^load-stats (.*)$",out,re.M)
    assert readings, out[-600:]
    gross = int(re.search(r"icount (\d+) instructions",out)[1])
    stages = {k:sum(float(x) for x in re.findall(r"^velt: "+k+r"\s+([0-9.]+) ms",out,re.M))
              for k in ("parse","sema","total")}
    res = dict(name=case,run=i,load=load,wall=wall,cpu=total_cpu,instr=gross,
               stage_load=stages["parse"],stage_check=stages["total"],loads=len(readings))
    arrays = [json.loads(row) for row in readings]
    for j,key in enumerate(["ms","cpu","ir","calls"]):
        def read(a):
            return a[0][j] if j<3 else a[1]
        values = [sum(col)/(1e6 if j<2 else 1) for col in zip(*map(read,arrays))]
        res[key+"_all"] = sum(values)
        for label,n in zip(slots,values):
            res[key+"_"+label] = n
        if j<3:
            res[key+"_share"] = 100*(values[1]+values[3])/[stages["total"],total_cpu,gross][j]
    return res

def report(rows):
    for name in cases:
        r = [x for x in rows if x["name"]==name]
        if not r:
            continue
        def med(key):
            return statistics.median(float(x[key]) for x in r)
        print(name,len(r),"medians")
        for key in ["cpu","ir","ms","calls"]:
            print(key,*(f"{k}={med(key+'_'+k):.3f}" for k in ["all",*slots]))
        for k in ["load","stage_load","stage_check","wall","cpu","instr","ms_share","cpu_share","ir_share"]:
            print(k,round(med(k),4),end=" ")
        print(flush=True)

if __name__ == "__main__":
    if sys.argv[1]=="show":
        report(list(csv.DictReader(open(sys.argv[2]))))
    else:
        rows = []
        with open(sys.argv[2],"x") as f:
            for i in range(int(sys.argv[1])+1):
                for name in cases:
                    row = once(name,i)
                    if i == 0:
                        continue
                    if not rows:
                        w = csv.DictWriter(f, fieldnames=row)
                        w.writeheader()
                    w.writerow(row)
                    f.flush()
                    rows.append(row)
                    print(name, i, row["ir_share"], flush=True)
        report(rows)
