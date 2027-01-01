import os,subprocess,time,itertools,statistics,csv,pathlib
from statistics import median
order=list(itertools.permutations("acd"))
runs=["perr-debug","perr-llvm","pobj-debug","pobj-llvm"]
results={p:{s:[] for s in "acd"} for p in runs}
with open(os.environ["TABLE"],"x") as f:
    w=csv.writer(f)
    w.writerow(["turn","program","side","ms","load1"])
    for turn in range(-1,41):
        for i in range(len(runs)):
            prog=runs[(i+turn)%len(runs)]
            expected=pathlib.Path(prog.split("-")[0]+".want").read_bytes()
            for s in order[(i+turn)%6]:
                start=time.monotonic_ns()
                got=subprocess.check_output(["./"+prog+"-"+s],stderr=subprocess.STDOUT)
                dt=(time.monotonic_ns()-start)/1000000
                assert got==expected
                load=os.getloadavg()[0]
                if load>=3: raise RuntimeError(load)
                if turn>=0:
                    results[prog][s].append(dt)
                    w.writerow([turn,prog,s,dt,load])
            f.flush()
for prog,rows in results.items():
    a,c,d=[median(rows[s]) for s in "acd"]
    print(prog,"a,c,d median",*[round(x,4) for x in (a,c,d)],"best",*[round(min(rows[s]),4) for s in "acd"],"delta %.2f%% copy %.2f%%"%((d/((a+c)/2)-1)*100,(c/a-1)*100))
