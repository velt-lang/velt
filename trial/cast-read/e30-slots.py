"""Count static indirect result calls in release VIR. No inference from types not present."""
import re,sys
from collections import Counter
from pathlib import Path
for path in sys.argv[1:]:
    types,counts,examples={},Counter(),[]
    methods=set()
    cur=""
    for line in open(path,encoding="utf-8",errors="replace"):
        if line.startswith("agg#"):
            key,name=line.split(" ",1)
            types[key]=name.split(" size=")[0]
        if line.startswith("fn#"):
            cur=line.split("(")[0]
            locals_,defs={},{}
            counts["functions"]+=1
        if not line.startswith("  "):continue
        s=line.strip()
        if s.startswith("let "):
            key,ty=s[4:].split(": ",1)
            locals_[key]=ty
        if s.startswith("_") and " = " in s:
            lhs,rhs=s.split(" = ",1)
            defs[lhs]=rhs
        if "call (" not in s: continue
        counts["indirect"]+=1
        m=re.search(r'call \((_\d+): fn\(.*?\) -> (\S+?)\)\((.*)\) -> ',s)
        if not m:
            counts["unparsed"]+=1
            if counts["unparsed"]<=2: print("unknown",s[:150])
            continue
        fn,ret,args=m.groups()
        # A table slot is loaded at a fixed offset from a vtable. Distinguish
        # the two-word interface case from the other indirect calls.
        ptr=re.fullmatch(r'\(\*(_\d+) as ptr\)',defs.get(fn,""))
        off=ptr and re.fullmatch(r'ptradd (_\d+), (\d+)_u64',defs.get(ptr[1],""))
        kind="other"
        if off and int(off[2])>=80:
            addr=defs.get(off[1],"")
            kind="table"
            recv=re.fullmatch(r'\(\*_\d+ as (agg#\d+)\)\.1',addr)
            if recv and types.get(recv[1])=="dyn" or addr.endswith(".1") and types.get(locals_.get(addr[:-2]))=="dyn":
                kind="interface"
        counts[kind]+=1
        if ret!="unit":continue
        argv=args.rsplit(", ",1)[-1]
        rhs=defs.get(argv,"")
        typ=locals_.get(rhs[1:],"") if rhs.startswith("&") else ""
        name=types.get(typ,"")
        if not typ:
            counts["unresolved last argument"]+=1
            if kind!="other":counts[kind+" unresolved"]+=1
        if not name.startswith("Result<"): continue
        methods.add(cur)
        counts["Result"]+=1
        counts[kind+" Result"]+=1
        if re.fullmatch(r'Result<[^,]+, std/prelude/errors::Error>',name):
            counts["single Error"]+=1
        if re.fullmatch(r'Result<[iu]64, std/prelude/errors::Error>',name):
            counts["word"]+=1
            counts[kind+" word"]+=1
        examples.append((cur,kind,off[2] if off else "-",name[:80],s[:170]))
    print(Path(path).name,dict(counts),"callers",len(methods))
    with open(path+".calls","w") as out:
        for x in examples:print(*x,sep="\t",file=out)
