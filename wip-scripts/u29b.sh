cd /root/u29; export HOME=/root/u29/home VELT_STD=/root/stds/u29/std VELT_ZIG=/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig VELT_UNITS_SAY=1 VELT_BUILD_STAMP=off; V=/root/bins/u29/velt
export VELT_HOME=/root/u29/k1; U=$(ls k1/build-cache/v5/std-unit/own/*.unit)
echo "5 cut short"; head -c 9000000 $U > $U.x && mv $U.x $U; echo "// a" >> p.velt; $V build p.velt -o p 2>&1 | grep -E "velt-units|error"; ./p; sleep 9; ls -la $U | awk '{print $5}'; echo "// b" >> p.velt; $V build p.velt -o p 2>&1 | grep -E "loaded|making"
echo "6 one byte changed"; python3 - $U <<'P'
import sys; f=open(sys.argv[1],"r+b"); f.seek(12000000); b=f.read(1); f.seek(12000000); f.write(bytes([b[0]^255]))
P
echo "// c" >> p.velt; $V build p.velt -o p 2>&1 | grep -E "velt-units|error"; ./p; sleep 9; echo "// d" >> p.velt; $V build p.velt -o p 2>&1 | grep -E "loaded|making"
echo "7 what it costs a build: start of it, and builds beside it"
python3 - <<'P'
import subprocess,os,time,shutil,statistics as s
V="/root/bins/u29/velt"
def b(home,extra={}):
    open("p.velt","a").write("// %s\n"%time.time())
    e=dict(os.environ,VELT_HOME=home,**extra); t=time.time(); r=subprocess.run([V,"build","p.velt","-o","p"],env=e,capture_output=True,text=True); return time.time()-t,"making" in r.stderr
def wipe(h):
    d=h+"/build-cache/v5/std-unit/own"
    for f in os.listdir(d):
        if f.endswith((".unit",".facts",".mark")): os.remove(d+"/"+f)
h="/root/u29/k5"; os.makedirs(h,exist_ok=True)
for _ in range(3): b(h,{"CI":"1"})
w=[];st=[];be=[]
for i in range(8):
    w.append(b(h,{"CI":"1"})[0])
    t,m=b(h); assert m; st.append(t)
    x=b(h)[0]; be.append(x); time.sleep(9); wipe(h)
print("   without %.3f  starting one %.3f  the next beside it %.3f (medians of 8, s)"%(s.median(w),s.median(st),s.median(be)))
P
echo "8 whose files are left after a kill, an hour later"; O=k2/build-cache/v5/std-unit/own; touch -d "2 hours ago" $O/warm-* $O/*.mark; export VELT_HOME=/root/u29/k2; echo "// e" >> p.velt; $V build p.velt -o p 2>&1 | grep making; sleep 9; ls $O
