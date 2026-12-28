"""Where the wall time goes: -v stages, user, system, page faults of a build after an edit, median of N"""
import os,sys,resource; N=9; os.environ['SIDES']='0.6.0=/home/user/rows/v060,m2k=/home/user/rows/m2k'; sys.argv=['x','none']
exec(open('/home/user/rows/condA.py').read().split("if __name__")[0])
for p in ('readFile','order','wordfreq','hello'):
    T={s:{} for s in S}
    for k in range(-1,N):
        for s in S:
            a=resource.getrusage(resource.RUSAGE_CHILDREN); w,q=build(s,p,f'{k} {time.time()}',flags=('-v',)); b=resource.getrusage(resource.RUSAGE_CHILDREN)
            if k<0: continue
            r={'wall':w,'user':(b.ru_utime-a.ru_utime)*1e3,'system':(b.ru_stime-a.ru_stime)*1e3,'faults k':(b.ru_minflt-a.ru_minflt)/1e3}
            for l in q.stderr.splitlines():
                m=re.match(r'velt: (.{1,16}?)\s+([\d.]+) ms',l)
                if m: r[m[1]]=r.get(m[1],0)+float(m[2])
            for x,v in r.items(): T[s].setdefault(x,[]).append(v)
    ks=list(dict.fromkeys(x for s in S for x in T[s])); print('==',p); 
    for x in ks: print(f'{x:16}',*(f'{st.median(T[s][x]):9.1f}' if x in T[s] else '        -' for s in S))
