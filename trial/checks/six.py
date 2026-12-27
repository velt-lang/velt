"""six.py <rounds> [programs]: Velt 0.6.0, batch 17 and other 0.0.23, in turn. first: a program in a folder of its own never built before (tools warmed); edit: one line of it changed."""
import sys,os; ROUNDS=int(sys.argv[1]); WHICH=sys.argv[2:]; sys.argv=['five.py','0','none']
import json,subprocess,time,shutil,statistics as st
src=open('/home/user/rows/five.py').read(); exec(src[:src.index('random.seed(1)')])
BW='/srv/other/work'; A=subprocess.Popen(['/srv/other/in.sh',BW,'/usr/bin/python3','-I','/srv/other/agent.py'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
def ask(**m):
    A.stdin.write(json.dumps(m)+'\n'); A.stdin.flush(); r=json.loads(A.stdout.readline()); assert r['rc']==0,(m,r); return r
CMDS={'check':['check'],'debug':['build'],'release':['build','--release']}; BC={'check':['check'],'debug':['build','--dev'],'release':['build','--release']}; SIDES=['0.6.0','b17','other']; T=str(int(time.time())); res={}
def put(path,text): open(path,'w').write(text); shutil.chown(path,'other','other')
for p in WHICH or list(P):
    R={}; rt={}; size={}; outs={}
    for c in ('check','debug','release'):
        for r in range(-1,ROUNDS):
            for s in (SIDES[r%3:]+SIDES[:r%3]):
                n=f'{p}_{c}_{r+1}_{T}'
                if s=='other':
                    base=f'{BW}/{"h23" if p=="http" else "p_"+p}'; d=base if p=='http' else f'{BW}/r_{n}'; f=d+('/app' if p=='http' else '')+'/main.other'
                    if p!='http': shutil.copytree(base,d,ignore=shutil.ignore_patterns('out-*')); subprocess.run(['chown','-R','other:other',d],check=True)
                    t=open(base+('/app' if p=='http' else '')+'/main.other').read(); o=d+'/out-x'
                    if p=='http' and not os.path.exists('/home/user/rows/http.other'): open('/home/user/rows/http.other','w').write(t)
                    if p=='http': t=open('/home/user/rows/http.other').read()
                else:
                    f=f'{D}/five-{s}/five/{n}.velt' if p=='http' else f'{W}/{n}.velt'; o=f'{W}/out_{s}'
                for k in ('first','edit'):
                    m=f'{k}{r}x{T}'
                    if s=='other':
                        if p=='http' and k=='first': continue
                        put(f,t.replace('@"',m+'"')); w=ask(argv=['/srv/other/tc/other']+BC[c]+(['app'] if p=='http' and c=='check' else ['app.main'] if p=='http' else [])+(['-o',o] if c!='check' else []),cwd=d)['ms']
                    else: open(f,'w').write(P[p].replace('@',m)); w=go(s,f,CMDS[c],o)
                    if r>=0: R.setdefault((c,k,s),[]).append(w)
                if c!='check':
                    if s=='other':
                        if p=='http': w=ask(http=o,cwd=d,want=m)['ms']; x='2000 answers'
                        else: a=ask(argv=[o],cwd=d); w=a['ms']; x=a['out']; assert m in x; x=x.replace(m,'')
                    else: w,x=execute(p,o,m)
                    x=''.join(x.split()); assert outs.setdefault(p,x)==x,(s,x,outs); size[c,s]=os.path.getsize(o)
                    if r>=0: rt.setdefault((c,s),[]).append(w)
                if s=='other' and p!='http': shutil.rmtree(d)
                elif s!='other': os.remove(f)
    for c in ('check','debug','release'):
        for k in ('first','edit'): print(f'{p:6} {c:8} {k:6}'+''.join(f' | {s} {st.median(R[c,k,s]):6.0f}' if (c,k,s) in R else f' | {s}      -' for s in SIDES),flush=True)
    for c in ('debug','release'): print(f'{p:6} run {c:8}   '+''.join(f' | {s} {st.median(rt[c,s]):6.1f} ({size[c,s]/1e3:.0f} KB)' for s in SIDES),flush=True)
    res[p]={'times':{'|'.join(k):v for k,v in R.items()},'run':{'|'.join(k):v for k,v in rt.items()},'size':{'|'.join(k):v for k,v in size.items()}}
    json.dump(res,open(f'/home/user/rows/six-{"-".join(WHICH) or "all"}.json','w'))
A.stdin.close(); print('all exit codes 0, outputs the same')
