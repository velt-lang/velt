# changed.py <old reds> <new reds> <name-status>: what happened to each golden that was red and isn't
import sys,re,collections
old=[l.strip() for l in open(sys.argv[1])]; new={l.strip() for l in open(sys.argv[2])}
st=collections.defaultdict(set)
for l in open(sys.argv[3]):
    p=l.rstrip("\n").split("\t")
    for f in p[1:]: st[re.sub(r"\.[^./]+$","",f)].add((p[0][0], f.rsplit(".",1)[1], p[-1] if p[0][0]=="R" else ""))
g=collections.OrderedDict((k,[]) for k in ["renamed","removed","program changed","expected output or message changed","files untouched: the compiler changed"])
for f in old:
    if f in new: continue
    s=st.get(f[:-5],set()); n=f[len("tests/golden/"):-5].replace("lang/","",1)
    if any(k=="R" and e=="velt" for k,e,_ in s): g["renamed"].append(n+" -> "+next(d for k,e,d in s if k=="R" and e=="velt")[len("tests/golden/"):-5].replace("lang/","",1))
    elif any(k=="D" and e=="velt" for k,e,_ in s): g["removed"].append(n)
    elif any(e=="velt" for _,e,_ in s): g["program changed"].append(n)
    elif s: g["expected output or message changed"].append(n)
    else: g["files untouched: the compiler changed"].append(n)
for k,v in g.items(): print(f"{k} ({len(v)}): "+", ".join(v))
