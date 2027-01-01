from pathlib import Path
from statistics import median,mean,stdev
from collections import defaultdict
import csv,sys
def interval(rows):
    avg=mean(rows)
    half=2.039513*stdev(rows)/32**0.5
    return f"{avg:+.2f} [{avg-half:.2f},{avg+half:.2f}]"
for k in sys.argv[1:]:
    stem=Path(k+"-clock").read_text().strip()
    sides="abcr" if k=="abi" else "abcd"
    print(f"\n{stem} UTC, load ranges over measured turns. Median ms A / C / B / {sides[-1].upper()}. Mean % [95% interval] against mean(A,C), copy C/A, last column vs B.")
    for path in sorted(Path(".").glob("*/"+stem+".tsv")):
        measurements=list(csv.DictReader(path.open(),delimiter="\t"))
        name=path.parent.name.replace("charges","invoice").replace("draw","renderer").replace("w_","").replace("cranelift","CL")
        if len(measurements)!=384:
            print(name,"incomplete, omitted")
            continue
        data=defaultdict(list)
        for row in measurements:data[int(row["seed"]),row["side"]].append(float(row["ms"]))
        ms={s:[] for s in sides}
        ratios={s:[] for s in "bctv"}
        for n in range(1,33):
            for s in sides:
                assert len(data[n,s])==3
                ms[s].append(median(data[n,s]))
            a,b,c,t=[ms[s][-1] for s in sides]
            ref=(a+c)/2
            for key,r in zip("bctv",[b/ref,c/a,t/ref,t/b]):ratios[key].append((r-1)*100)
        loads=[float(row["load"]) for row in measurements]
        assert max(loads)<4
        print(name, f"{min(loads):.2f}-{max(loads):.2f}", " / ".join(f"{median(ms[s]):.3f}" for s in "acb"+sides[-1]),"B",interval(ratios["b"]),sides[-1].upper(),interval(ratios["t"]),"C",interval(ratios["c"]),"vs B",interval(ratios["v"]))
