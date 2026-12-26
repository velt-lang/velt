# group.py <log>...: the red goldens in the groups asked for, names only; the error goldens apart from programs that no longer compile
import subprocess,sys,re,collections
S=sys.argv[1]
out=subprocess.run([sys.executable,"-I",S+"/cluster.py"]+sys.argv[2:],capture_output=True,text=True).stdout.split("\n")
g=collections.OrderedDict((k,[]) for k in ["ICE","crash","panic","other output","only an Error can be thrown","reads or tests of a caught Error","lock or task rule","std cast Error as E","other compile error","error golden, builds","error golden, other text"])
c=None;n=0
for l in out[1:]:
    m=re.match(r"(\d+) x (.*)",l)
    if m: c=m.group(2); continue
    for f in [x.strip() for x in l.split(",") if x.strip()]:
        n+=1; err="/errors/" in f or c.startswith("expected compile")
        if c.startswith("ICE"): k="ICE"
        elif c.startswith("crash"): k="crash"
        elif c.startswith("panic"): k="panic"
        elif c.startswith("expected compile"): k="error golden, builds"
        elif c.startswith("other"): k="other output"
        elif err: k="error golden, other text"
        elif "only an `Error` can be thrown" in c: k="only an Error can be thrown"
        elif "cannot cast `Error` as `E`" in c: k="std cast Error as E"
        elif "caught error is always" in c or "on type `Error`" in c or "for type `Error`" in c or "found for type" in c: k="reads or tests of a caught Error"
        elif "RwLock" in c or "must stay on the task" in c or "weak collection" in c: k="lock or task rule"
        else: k="other compile error"
        g[k].append(f)
print("total",n)
for k,v in g.items(): print(f"{k} ({len(v)}): "+", ".join(sorted(x.replace('lang/','',1) for x in v)))
