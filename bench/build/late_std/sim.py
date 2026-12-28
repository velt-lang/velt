# sim.py <dump>: which std files a load by the rule has, and what asks for the later ones
import sys,os,collections
STD=os.environ.get("VELT_STD","std")
def lines(p):
    r=p[4:] if p.startswith("std/") else p
    for f in (f"{STD}/{r}.velt",f"{STD}/{r}/index.velt"):
        if os.path.exists(f): return sum(1 for _ in open(f,errors="replace"))
    return 0
def sim(path):
    M={};I=collections.defaultdict(list);L=collections.defaultdict(set);E=[]
    for l in open(path):
        w=l.rstrip("\n").split(" ")
        if w[0]=="M": M[w[2]]=dict(std=w[1]=="1",eff=w[4]=="1")
        elif w[0]=="I": I[w[1]].append((w[2],w[3],w[5].split(",") if len(w)>5 and w[5] else []))
        elif w[0]=="L": L[w[1]]|=set(w[2].split(","))
        elif w[0]=="E": E.append((int(w[1]),w[2],int(w[3]),w[4],w[5]))
    # whether a target has effects that make it needed at once
    loaded=set();late={}
    def load(ps):
        q=list(ps);new=[]
        while q:
            p=q.pop()
            if p in loaded or p not in M: continue
            loaded.add(p);new.append(p)
            for t,k,names in I[p]:
                if M[p]["std"] and k=="B" and not M.get(t,{}).get("eff") and not (set(names)&L[p]): 
                    for n in names: late[(p,n)]=t
                    continue
                q.append(t)
        return new
    roots=[p for p in M if not M[p]["std"]]
    # what no import leads to: the prelude, globals and demanded modules
    imported={t for p in I for t,_,_ in I[p]}
    load(roots); load([p for p in M if p not in imported])
    first=set(loaded); by=collections.Counter();byl=collections.Counter()
    for st,outer,depth,mod,name in E:
        t=late.get((mod,name))
        if t is None or t in loaded or mod not in loaded: continue
        kind={0:"collect",1:"bodies",2:"walk",3:"after"}[st]
        if st==0 or (st==1 and depth==0): kind+=" top"
        elif st==1: kind+=" "+outer+(" nested" if depth>1 else "")
        n=load([t]); by[kind]+=len(n); byl[kind]+=sum(map(lines,n))
    tot=[p for p in M if M[p]["std"]]
    return dict(now=(len(tot),sum(map(lines,tot))),first=(len([p for p in first if M[p]["std"]]),sum(lines(p) for p in first if M[p]["std"])),end=(len([p for p in loaded if M[p]["std"]]),sum(lines(p) for p in loaded if M[p]["std"])),by=dict(by),lines=dict(byl))
if __name__=="__main__":
    for p in sys.argv[1:]: print(os.path.basename(p),sim(p))
