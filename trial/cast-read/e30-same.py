from pathlib import Path
import re,subprocess
def section(p):
    data=subprocess.check_output(["readelf","-SW",p],text=True)
    m=re.search(r"\] \.text\s+PROGBITS\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)",data)
    a,off,size=map(lambda x:int(x,16),m.groups())
    return a,p.read_bytes()[off:off+size]
for p in ("w_anyslot-llvm","w_castslot-llvm","w_anyslot-cranelift","w_castslot-cranelift","any_subclass_calls-llvm","any_subclass_calls-cranelift"):
    root=Path("matched")/p
    print(p,"object same", (Path("candidate")/(p+".o")).read_bytes()==(Path("borrow")/(p+".o")).read_bytes())
    print("equal .text address and bytes",sum(section(root/f"b{i:02}")==section(root/f"d{i:02}") for i in range(1,33)))
    a=(root/"b01").read_bytes()
    b=(root/"d01").read_bytes()
    print("first differing offsets", [i for i,(l,r) in enumerate(zip(a,b)) if l!=r][:25])
