from pathlib import Path
import subprocess,re
def get(path):
    t=subprocess.check_output(["readelf","-SW",path],text=True)
    loc=re.search(r"\] \.text\s+PROGBITS\s+([0-9a-f]+)\s+([0-9a-f]+)",t)
    addr,offset=[int(x,16) for x in loc.groups()]
    data=Path(path).read_bytes()
    codes={}
    for line in Path(path+".map").read_text().splitlines():
        p=line.split()
        if p[-1:] in (["velt_main"],["_V1BM4size"],["_V1CM4size"]):
            a,n=int(p[0],16),int(p[2],16)
            if p[-1]=="velt_main":
                assert n>0x243
                a,n=a+0x200,0x243-0x200
            start=offset+a-addr
            codes[p[-1]]=(a,data[start:start+n])
    assert len(codes)==3
    return codes
for p in ("w_anyslot-llvm","w_castslot-llvm"):
    same=0
    for i in range(1,33):
        a,b=[get("matched/"+p+"/"+s+f"{i:02}") for s in ("b","d")]
        if a==b:same+=1
    print(p,same,"of 32 identical addresses and hot bytes")
