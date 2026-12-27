#!/usr/bin/env python3
"""Compare installed compilers with independent caches, one check at a time.

Run in a work directory with loader-main, loader-copy and loader-trial release
prefixes (including matching caches). Each home-*/new/ holds service20 and service99 from
app.py 20000 and 100000, classes from gen.py 100000, the chat benchmark and
the examples with their dependencies installed into that home. small/hello.velt
prints Hello, world!. Supply ICOUNT for hardware counts including children.
"""
import argparse
import csv
import os
from pathlib import Path
import re
import statistics
import subprocess
import time

ROOT = Path.cwd()
CASES = dict(service99="service99/main.velt", service20="service20/main.velt",
             classes="classes/velt/main.velt", hello="small/hello.velt",
             chat="bench/chat/velt/server.velt", http="examples/http_hello.velt",
             page="../page-kit/check/page.tsx", two="two/main.velt", three="three/main.velt")
ORDERS = (("main","trial","copy"), ("trial","copy","main"), ("copy","main","trial"),
          ("copy","trial","main"), ("trial","main","copy"), ("main","copy","trial"))


def once(args, name, arm, n):
    prefix = ROOT / ("loader-" + arm)
    if prefix.is_symlink() or not (prefix / "bin/veltc").is_file():
        raise RuntimeError(f"Check the prefix {prefix}")
    log = args.out / f"{name}-{arm}-{n}.log"
    home = ROOT / ("home-" + arm)
    e = dict(os.environ, VELT_HOME=str(home), VELT_NATIVE_FROM_SOURCE="1",
             VELT_CACHE_WARM="off", VELT_BUILD_STAMP="off", VELT_SEMA_THREADS=str(args.cores),
             VELT_STD=str(prefix/"std"), VELT_CLI=str(prefix/"bin/velt"))
    if n < 0:
        e["VELT_LOADER_STATS"] = "1"
        e["VELT_UNITS_SAY"] = "1"
    cmd = ["timeout", "-k5", "150", "taskset", "-c", f"0-{args.cores-1}" if args.cores>1 else "0"]
    if args.count:
        cmd.append(e["ICOUNT"])
    cmd.extend([prefix/"bin/veltc", "check", "-v", CASES[name]])
    load = os.getloadavg()[0]
    with log.open("wb") as stream:
        t = time.monotonic_ns()
        p = subprocess.Popen(cmd, cwd=home/"new", env=e, start_new_session=True,
                             stdout=stream, stderr=subprocess.STDOUT)
        _, status, usage = os.wait4(p.pid, 0)
        wall = (time.monotonic_ns()-t)/1e6
        p.returncode = os.waitstatus_to_exitcode(status)
    text = log.read_text()
    if status or "NOT counted" in text or "can't be used" in text:
        raise RuntimeError(log, status, text[-500:])
    def stage(key):
        return sum(float(x) for x in re.findall(r"^velt: "+key+r"\s+([0-9.]+) ms", text, re.M))
    if not stage("sema") or not stage("parse") or (n>0 and text.count("velt: parse ") != 1):
        raise RuntimeError(log, text[:400])
    return dict(name=name, arm=arm, run=n, cores=args.cores, load=load, wall=wall,
                total=stage("total"), parse=stage("parse"), sema=stage("sema"), loads=text.count("velt: parse "),
                peak_kib=usage.ru_maxrss,
                ir=int(re.search(r"icount (\d+) instructions",text)[1]) if args.count else 0,
                batch=sum(map(int,re.findall(r"loader batch (\d+) files",text))),
                again=text.count("loader reparse"))


def report(rows):
    for name in dict.fromkeys(r["name"] for r in rows):
        def data(arm, k):
            return [float(r[k]) for r in rows if r["name"]==name and r["arm"]==arm and int(r["run"])>0]
        print(name)
        for k in ("total","parse","sema","wall","peak_kib","ir","load"):
            if not data("main",k) or not min(data("main",k)):
                continue
            show = []
            for arm in ("main","copy","trial"):
                values = data(arm,k)
                if values:
                    mid = statistics.median(values)
                    pct = (mid/statistics.median(data("main",k))-1)*100
                    show.append(f"{arm} {min(values):.3f}/{mid:.3f} ({pct:+.3f}%) max {max(values):.3f}")
            print(k,*show)
        print(flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out",type=Path)
    parser.add_argument("cases",nargs="*",default=["service99","service20","chat","hello"])
    parser.add_argument("--rounds",type=int,default=15)
    parser.add_argument("--cores",type=int,default=4)
    parser.add_argument("--count",action="store_true")
    parser.add_argument("--report",action="store_true")
    parser.add_argument("--pair",action="store_true")
    args = parser.parse_args()
    file = args.out/"rows.csv"
    if args.report:
        with file.open() as f:
            report(list(csv.DictReader(f)))
        return
    args.out.mkdir()
    rows = []
    with file.open("x") as f:
        for i in range(-1,args.rounds+1):
            order = ORDERS[i%len(ORDERS)]
            if args.pair:
                order = ("main","trial") if i%2 else ("trial","main")
            for name in args.cases:
                for arm in order:
                    row = once(args,name,arm,i)
                    if not rows:
                        writer = csv.DictWriter(f, fieldnames=row)
                        writer.writeheader()
                    writer.writerow(row)
                    f.flush()
                    rows.append(row)
                    if i<0:
                        print(name,arm,"files",row["batch"],"reparsed",row["again"],flush=True)
            print("round",i,flush=True)
    report(rows)


if __name__ == "__main__":
    main()
