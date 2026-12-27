# greedy: drop top-level statements of the golden while lowering still refuses it
import subprocess, os, re
src=open("/root/w/reb/tests/golden/lang/copy_any_fields.velt").read()
# top-level chunks: a line that starts at column 0 and is no closing brace begins one
ch=[];
for l in src.split("\n"):
    if l.startswith("//") or not l: continue
    if l[0] in " }" and ch: ch[-1]+="\n"+l
    else: ch.append(l)
e=dict(os.environ,VELT_STD="/root/w/reb/std",VELT_HOME="/root/w/homes/ab",VELT_BUILD_CACHE="/root/w/homes/ab/bc",VELT_BUILD_STAMP="off",VELT_CACHE_WARM="off",VELT_UNITS="always",VELT_UNITS_DISK="/root/w/homes/ref-ref-after-disk",VELT_UNITS_SAY="1")
def bad(c):
    open("/root/w/ab/red.velt","w").write("\n".join(c)+"\n")
    return "built whole-program" in subprocess.run(["/root/w/bi/walk/velt","build","/root/w/ab/red.velt","--emit","obj","-o","/tmp/red.o"],capture_output=True,text=True,env=e).stderr
print(len(ch), bad(ch))
i=0
while i<len(ch):
    t=ch[:i]+ch[i+1:]
    if bad(t): ch=t
    else: i+=1
bad(ch); print("\n".join(ch))
