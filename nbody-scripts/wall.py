import subprocess,time,sys
xs=sys.argv[2:]; n=int(sys.argv[1]); b={x:[] for x in xs}
for i in range(n):
    for x in (xs if i%2 else xs[::-1]):
        t=time.perf_counter(); subprocess.run([x],stdout=subprocess.DEVNULL,check=True); b[x].append((time.perf_counter()-t)*1000)
for x in xs: s=sorted(b[x]); print(x.split("/")[-1],"best %.1f  median %.1f ms"%(s[0],s[len(s)//2]))
