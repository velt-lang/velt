cd /root/u29; export HOME=/root/u29/home VELT_STD=/root/stds/u29/std VELT_ZIG=/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig VELT_UNITS_SAY=1 VELT_BUILD_STAMP=off; V=/root/bins/u29/velt
alive(){ python3 - "$1" <<'P'
import os,sys
n=0
for p in os.listdir("/proc"):
    if p.isdigit():
        try: c=open(f"/proc/{p}/cmdline").read()
        except OSError: continue
        if "make-std-unit" in c and sys.argv[1] in c: n+=1; print("   maker",p,"nice",os.getpriority(os.PRIO_PROCESS,int(p)),"state",open(f"/proc/{p}/stat").read().split(")")[1].split()[0])
print("   makers:",n)
P
}
st(){ ls -la $1/build-cache/v5/std-unit/own 2>/dev/null | awk 'NR>1{print "   ",$1,$5,$9}' | grep -v ' \.*$'; }
export VELT_HOME=/root/u29/k1; echo "1 twelve at once, then the next"; for i in $(seq 12); do ($V build p.velt -o o$i 2>&1 | grep velt-units > l$i) & done; wait; cat l? l1? | sort | uniq -c; alive k1; sleep 12; alive k1; st $VELT_HOME; $V build p.velt -o p 2>&1 | grep velt-units
export VELT_HOME=/root/u29/k2; echo "2 killed while it works"; $V build p.velt -o p 2>&1 | grep velt-units; python3 - <<'P'
import os,signal,time
t=time.time()
while time.time()-t<20:
    for p in os.listdir("/proc"):
        if p.isdigit():
            try: c=open(f"/proc/{p}/cmdline").read()
            except OSError: continue
            if "make-std-unit" in c and "/u29/k2/" in c:
                time.sleep(2.5); os.kill(int(p),signal.SIGKILL); print("   killed",p); raise SystemExit
P
st $VELT_HOME; $V build p.velt -o p 2>&1 | grep -E "velt-units|error"; ./p
export VELT_HOME=/root/u29/k3; mkdir -p k3; echo "3 a disk of 40 MB, nearly full"; mount -t tmpfs -o size=40m tmpfs k3 2>&1; mkdir -p k3/build-cache; head -c 22000000 /dev/zero > k3/fill; for i in 1 2; do $V build p.velt -o p 2>&1 | grep -E "velt-units|error"; ./p; sleep 10; st $VELT_HOME; df -h k3 | tail -1; done; for f in k3/build-cache/v5/std-unit/own/*.mark; do head -1 $f; done
export VELT_HOME=/root/u29/k4; mkdir -p k4; echo "4 a cache that can't be written"; mount -t tmpfs -o ro,size=10m tmpfs k4; $V build p.velt -o p 2>&1 | grep -E "velt-units|error|warn"; echo "rc $?"; ./p
