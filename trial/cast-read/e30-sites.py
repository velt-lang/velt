"""Static call sites by ABI, from the printed release VIR."""
from collections import Counter, defaultdict
from pathlib import Path
import re,sys
def scan(path):
    agg={}
    fields={}
    def type_of(x):
        m=re.fullmatch(r'(?:\(\*_\d+ as (agg#\d+)\)|(_\d+))((?:\.\d+)*)',x)
        if not m:return ""
        t=m[1] or ty.get(m[2])
        for n in m[3].split(".")[1:]:
            layout=fields.get(t,[])
            if int(n)>=len(layout):return ""
            t=layout[int(n)]
        return t
    out={}
    rows=[]
    totals=Counter()
    errors={}
    ok={}
    incidence=defaultdict(set)
    cur=None
    def resolve(x):
        for i in range(6):
            if x not in defs:break
            x=defs[x]
        return x
    def group(fn):
        slot=re.fullmatch(r'\(\*(_\d+) as ptr\)',resolve(fn))
        if not slot:return "other",""
        step=resolve(slot[1])
        off=re.fullmatch(r'ptradd (.+), (\d+)_u64',step)
        if not off or int(off[2])<80:return "other",""
        table=resolve(off[1])
        if table.endswith(".1"):
            base=table[:-2]
            if agg.get(type_of(base))=="dyn":return "iface",off[2]
            return "second",off[2]
        return "table",off[2]
    for line in open(path,encoding="utf-8",errors="replace"):
        if line.startswith("agg#"):
            key,name=line.split(" ",1)
            typ=name.split(" size=")[0]
            agg[key]=typ
            fields[key]=[x.split("@")[0] for x in name.rsplit(" { ",1)[-1].split(" }")[0].split(", ")]
            if typ.startswith("Result<") and typ.endswith(">::Ok"):
                ok[typ[:-4]]=name.split(" { ")[-1].split(" }")[0]
            if typ.startswith("Result<") and typ.endswith(">::Err"):
                errors[typ[:-5]]=name.split(" { ")[-1].split(" }")[0]
            continue
        if line.startswith("fn#"):
            cur=line.split("(")[0]
            uid=cur.split()[0]
            defs,ty={},{}
            totals["functions"]+=1
            continue
        if not line.startswith("  "):continue
        s=line.strip()
        if s.startswith(("let ","param ")):
            parts=s.split()
            key=parts[1].removesuffix(":")
            ty[key]=parts[2]
            if "// ret.out" in s:out[uid]=key
            continue
        if uid in out and "(*"+out[uid]+" as agg#" in s:
            hint=s.split("(*"+out[uid]+" as ",1)[1].split(")",1)[0]
            incidence[uid].add(hint)
        if s.startswith("_") and " = " in s:
            lhs,rhs=s.split(" = ",1)
            defs[lhs]=rhs
        if "call " not in s:continue
        kind,offset,fn="direct","",""
        if "call (" in s:
            m=re.search(r'call \((.*?): fn\(.*?\) -> (\S+?)\)\((.*)\) -> ',s)
            if not m:
                totals["unsupported indirect"]+=1
                continue
            fn,ret,args=m.groups()
            kind,offset=group(fn)
            if ret!="unit":
                totals[kind+" nonunit"]+=1
                continue
        elif "call fn#" in s:
            m=re.search(r'call (fn#\d+) .*?\((.*)\) -> ',s)
            if not m:
                totals["unsupported direct"]+=1
                continue
            fn,args=m.groups()
        else:
            totals["external"]+=1
            continue
        arg=args.rsplit(", ",1)[-1]
        rhs=resolve(arg)
        slot=type_of(rhs[1:]) if rhs.startswith("&") else ""
        if not slot and out.get(uid)==arg:slot="forward"
        totals[kind+" calls"]+=1
        if kind!="direct" or slot in ("forward","") or agg.get(slot,"").startswith("Result<"):
            rows.append((kind,slot,fn,offset,cur,s))
    found=Counter()
    callers=defaultdict(set)
    with open(path+".final","w") as stream:
        for kind,slot,fn,offset,cur,s in rows:
            if kind=="direct":
                if fn not in out:continue
                hints=incidence[fn]
                if not slot or slot=="forward":
                    if len(hints)==1:slot=next(iter(hints))
            if slot=="forward" and len(incidence[cur.split()[0]])==1:
                slot=next(iter(incidence[cur.split()[0]]))
            if not slot or slot=="forward":
                found[kind+" no local"]+=1
                if kind in ("iface","table","second"):print(kind,offset,"unresolved",slot,cur[:140],s[:170],sep="\t",file=stream)
                continue
            typ=agg.get(slot,"")
            if typ not in errors:continue
            found[kind+" result"]+=1
            callers[kind].add(cur)
            payload=ok.get(typ,"?")
            if payload in ("u8@0, i64@8","u8@0, u64@8","u8@0, ptr@8") and errors[typ]=="u8@0, ptr@8":
                found[kind+" word"]+=1
            if payload in ("u8@0, bool@1","u8@0, i32@4","u8@0, u32@4","u8@0, u8@1","u8@0, i8@1","u8@0, u16@2","u8@0, i16@2"):found[kind+" small"]+=1
            if payload=="u8@0":found[kind+" void"]+=1
            print(kind,offset,typ[:140],payload,cur[:140],s[:170],sep="\t",file=stream)
    print(Path(path).name,dict(totals),dict(found),{k:len(v) for k,v in callers.items()})
for path in sys.argv[1:]: scan(path)
