"""Linux, single-thread Velt programs with no extra native dependencies.
python3 layout-pairs.py link DIR BASE_EXE BASE_RUNTIME HEAD_EXE HEAD_RUNTIME
taskset -c 4 python3 layout-pairs.py time DIR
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
def measure():
    assert len(os.sched_getaffinity(0))==1, "pin this command to one core"
    samples = {}
    for seed in seeds:
        assert filecmp.cmp(work/f"a{seed:02}",work/f"c{seed:02}",shallow=False)
        for side in "abc":
            name=f"{side}{seed:02}"
            samples[name]=[]
            run([work/name], name, 20)
            assert filecmp.cmp(work/(name+".out"),work/"expected",shallow=False)
    with (work/"raw.tsv").open("x") as f:
        print("round","seed","side","ms","load",sep="\t",file=f)
        for turn in range(turns_count):
            for i in range(32):
                seed=1+(i+7*turn)%32
                for j in range(3):
                    side="abc"[(turn+seed+j)%3]
                    name=f"{side}{seed:02}"
                    ms=run([work/name], name, 20)
                    assert filecmp.cmp(work/(name+".out"),work/"expected",shallow=False)
                    samples[name].append(ms)
                    print(turn,seed,side,ms,os.getloadavg()[0],sep="\t",file=f,flush=True)
def report():
    times={(int(r["round"]),int(r["seed"]),r["side"]):float(r["ms"])
           for r in csv.DictReader((work/"raw.tsv").open(),delimiter="\t")}
    assert len(times)==96*turns_count
    ratios, noise=[], []
    print("seed main_pc mod64 head_pc mod64 main_best head_best copy_best main_med head_med copy_med ratio noise")
    for seed in seeds:
        pc,other=[address(f"{side}{seed:02}") for side in "ab"]
        turns=[[times[t,seed,s] for t in range(turns_count)] for s in "abc"]
        a,b,c=map(stats.median,turns)
        r=b/((a+c)/2)
        ratios.append(r)
        noise.append(c/a)
        print(seed,hex(pc),pc%64,hex(other),other%64,*map(min,turns),a,b,c,r,c/a)
    for name,rows in [("head",ratios),("control",noise)]:
        avg=100*(stats.mean(rows)-1)
        radius=2.039513*100*stats.stdev(rows)/(32**0.5)
        print(name, "mean change %",avg,"95% t interval over layouts",avg-radius,avg+radius)
if mode=="link":
    assert len(inputs)==4
    for i,side in enumerate("ab"):
        link(side,Path(inputs[2*i]).resolve(), Path(inputs[2*i+1]).resolve())
elif mode in ("time","report"):
    if mode=="time":measure()
    report()
else: raise SystemExit("use link, time or report")
