import subprocess,sys,glob,os,concurrent.futures as F
C={"42":("/home/user/w/d42/velt","/home/user/w/std-42aada81d1/std"),"e0":("/home/user/w/d48b/velt","/home/user/branches/r7748/std")}
def one(p):
    o={}
    for k,(v,s) in C.items():
        r=subprocess.run([v,"check",p],env=dict(os.environ,VELT_STD=s),capture_output=True,text=True); o[k]=(r.returncode,r.stdout+r.stderr)
    return p,o
tot={}
with F.ThreadPoolExecutor(4) as ex:
    for p,o in ex.map(one,sorted(glob.glob(sys.argv[1]+"/*.velt"))):
        k=(o["42"][0],o["e0"][0]); tot[k]=tot.get(k,0)+1
        if k[0]!=k[1]: print(os.path.basename(p),k,open(p).readline().strip(),next((l for l in (o["42"][1]+o["e0"][1]).splitlines() if "error" in l),"")[-120:])
print(tot)
