"""Linux, single-thread Velt programs with no extra native dependencies.
python3 e30-match.py link DIR NAME
taskset -c 4 python3 e30-match.py time DIR
The original program objects, entry shim and .std hook objects stay beside each executable.
"""
import csv, filecmp, os, signal, shutil, statistics as stats, subprocess, sys, time
from pathlib import Path

mode, dest, *inputs = sys.argv[1:]
work = Path(dest).resolve()
work.mkdir(exist_ok=True)
quiet = Path.home() / "velt-build/QUIET"
seeds = range(1, 33)
turns_count = int(os.environ.get("TURNS", "5"))
cl = os.environ.get("LAYOUT_CL") == "1"
env = dict(os.environ, VELT_THREADS="1", VELT_HOME=str(work / "home"))
def alarm(*args):
    raise TimeoutError("program exceeded time limit")
signal.signal(signal.SIGALRM, alarm)
def run(cmd, log, limit):
    if mode == "time":
        assert quiet.samefile(os.environ["MINE"])
        assert os.getloadavg()[0] < 4, os.getloadavg()
    else: assert not quiet.exists()
    with (work / (log + ".out")).open("wb") as out, (work / (log + ".err")).open("wb") as err, (work / "pids").open("a") as pids:
        t = time.perf_counter_ns()
        child = subprocess.Popen(cmd, cwd=work, stdout=out, stderr=err, start_new_session=True, env=env)
        assert child.pid > 1
        print(child.pid, log, file=pids, flush=True)
        signal.alarm(limit)
        try:
            rc = child.wait()
        except TimeoutError:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()
            raise
        finally:
            signal.alarm(0)
        elapsed = (time.perf_counter_ns() - t) / 1e6
        assert rc == 0, (log, rc)
        if mode=="time": assert (work / (log + ".err")).stat().st_size==0
    return elapsed
def address(name):
    lines = (work / (name + ".map")).read_text().splitlines()
    symbol = os.environ.get("LAYOUT_SYMBOL", "_V4main" if cl else "velt_main")
    hits = [int(x.split()[0],16) for x in lines if x.split()[-1:] == [symbol]]
    assert len(hits)==1, hits
    return hits[0]
def link(side, binary, runtime):
    # velt_link::system::unix_args on Linux. Prove the unshuffled link matches the original.
    obj = binary.with_suffix(".o")
    cgus = sorted(binary.parent.glob(binary.name+".cgu*.o"), key=lambda p: int(p.stem.split(".cgu")[-1]))
    hooks = list(binary.with_suffix(".std").glob("hook*.o"))
    hooks.sort(key=lambda p: int(p.stem[4:]))
    libs = ["-lutil", "-lrt", "-lpthread", "-lm", "-ldl", "-lc"]
    args = ["cc", "-fuse-ld=lld", "-Wl,--threads=1", "-pie", "-Wl,--gc-sections", "-s", obj, *cgus, *hooks, binary.with_suffix(".entry.o"),
            "-static-libgcc", "-Wl,--as-needed", *libs, runtime, *libs, "-Wl,--no-as-needed"]
    original = work / (side + "0")
    order=runtime.parent/"src/crates/velt_link/startup_order/linux.txt"
    assert order.is_file()
    run([*args,"-Wl,--symbol-ordering-file="+str(order),"-Wl,--no-warn-symbol-ordering", "-o", original], side+"0", 60)
    assert filecmp.cmp(original, binary, shallow=False), ("unshuffled link differs", binary)
    out = Path(str(binary)+"..ir.out").read_bytes()
    if side=="a": (work/"expected").write_bytes(out)
    assert (work/"expected").read_bytes()==out
    for seed in seeds:
        name = f"{side}{seed:02}"
        pattern = ".text*" if cl else ".text.*"
        flags = [f"-Wl,--shuffle-sections={pattern}={seed}", "-Wl,-Map="+name+".map"]
        run([*args, *flags, "-o", name], name, 60)
        pc = address(name)
        print(name, hex(pc), pc%64, flush=True)
        if side=="a":
            shutil.copy2(work/name,work/("c"+name[1:]))
    offsets = {address(f"{side}{s:02}")%64 for s in seeds}
    assert len(offsets)>1, (side, offsets)
    print("offsets",side,sorted(offsets))

def prep():
    name=inputs[0]
    prev=Path("pairs")/("layout-"+name)
    for side,folder in (("a","ref"),("b","candidate"),("d","borrow")):
        folder=Path(folder).resolve()
        target=folder/name
        expected=Path(str(target)+"-count.out").read_bytes()
        Path(str(target)+"..ir.out").write_bytes(expected)
        if side!="a" and (prev/"b32.map").exists():
            assert expected==(work/"expected").read_bytes()==(prev/"expected").read_bytes()
            earlier="a" if side=="b" else "b"
            assert filecmp.cmp(prev/(earlier+"0"),target,shallow=False)
            for i in seeds:
                for suff in ("",".map"):
                    shutil.copy2(prev/f"{earlier}{i:02}{suff}",work/f"{side}{i:02}{suff}")
            print(side,"reused verified pair")
            continue
        link(side,target,folder/"libvelt_support.a")
    for seed in seeds:
        for side in "abcd":
            assert (work/f"{side}{seed:02}").is_file()
    (work/"ready").write_text(name+"\n")
def fresh(sides):
    # Fresh files on all sides in the same window, including the control.
    for seed in seeds:
        for side in sides:
            binary=work/f"{side}{seed:02}"
            dest=work/f"run-{side}{seed:02}"
            dest.write_bytes(binary.read_bytes())
            dest.chmod(0o755)
def measure(sides):
    assert len(os.sched_getaffinity(0))==1 and turns_count==3
    assert (work/"ready").exists()
    fresh(sides)
    raw=work/(os.environ["DEST"]+".tsv")
    with raw.open("x") as f:
        print("round","seed","side","ms","load",sep="\t",file=f)
        for turn in range(-1,turns_count):
            for i in range(32):
                seed=1+(i+7*turn)%32
                for j in range(len(sides)):
                    side=sides[(turn+seed+j)%len(sides)]
                    name=f"{side}{seed:02}"
                    if side=="c":
                        assert filecmp.cmp(work/("run-"+name),work/f"run-a{seed:02}",shallow=False)
                    ms=run([work/("run-"+name)], name, 15)
                    assert filecmp.cmp(work/(name+".out"),work/"expected",shallow=False),name
                    if turn>=0:print(turn,seed,side,ms,os.getloadavg()[0],sep="\t",file=f,flush=True)
def report(sides):
    raw=work/(os.environ["DEST"]+".tsv")
    rows=list(csv.DictReader(raw.open(),delimiter="\t"))
    times={(int(r["round"]),int(r["seed"]),r["side"]):float(r["ms"]) for r in rows}
    assert len(times)==turns_count*32*len(sides)
    loads=[float(r["load"]) for r in rows]
    print(work.name,"loads",min(loads),max(loads))
    assert max(loads)<4
    for side in sides:
        if side!="c":
            off={address(f"{side}{s:02}")%64 for s in seeds}
            assert len(off)>1,side
    med={side:[stats.median(times[t,k,side] for t in range(turns_count)) for k in seeds] for side in sides}
    print("median ms by side", {s:round(stats.median(v),3) for s,v in med.items()})
    a,b,c,d=map(med.get,sides)
    ref=[(x+y)/2 for x,y in zip(a,c)]
    for name,num,den in [("control",c,a),("main",b,ref),(sides[-1],d,ref),("vs main",d,b)]:
        ratios=[(x/y-1)*100 for x,y in zip(num,den)]
        avg=stats.mean(ratios)
        ci=2.039513*stats.stdev(ratios)/32**.5
        print(name,*[round(x,3) for x in (avg,avg-ci,avg+ci)])
if mode=="link": prep()
elif mode=="abi":
    n=inputs[0]
    src=Path("reg/layout-"+n)
    assert (src/"expected").read_bytes()==(work/"expected").read_bytes()
    for i in seeds:
        for suffix in ("",".map"):
            shutil.copy2(src/f"b{i:02}{suffix}",work/f"r{i:02}{suffix}")
elif mode in ("time","report"):
    sides=inputs[0]
    if mode=="time":measure(sides)
    report(sides)
else: raise SystemExit(mode)
