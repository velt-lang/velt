"""One other package of about 20,000 lines, checked: cold (a store never used), after a one-line edit, unchanged; all 4 cores and 1."""
import json,subprocess,os,time,statistics as st,re,shutil
A=subprocess.Popen(['/srv/other/in.sh','/srv/other/work','/usr/bin/python3','-I','/srv/other/agent.py'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
def ask(argv,cwd):
    A.stdin.write(json.dumps({'argv':argv,'cwd':cwd})+'\n'); A.stdin.flush(); r=json.loads(A.stdout.readline()); assert r['rc']==0,r; return r['ms']
B='/srv/other/tc/other'
NEED={'math':['math'],'html':['html']}
for p in ('html',):
    for cores in ('4','1'):
        pre=[] if cores=='4' else ['/usr/bin/taskset','-c','2']; R={'cold':[],'edit':[],'same':[]}
        for i in range(3):
            d=f'/srv/other/work/c_{p}_{cores}_{i}_{int(time.time())}'; os.makedirs(d); [shutil.copytree(f'/srv/other/work/h23/pkg/{q}',d+'/pkg/'+q) for q in NEED[p]]; open(d+'/workspace.other','w').write('Workspace {\n    members: ["pkg/html"]\n}\n'); subprocess.run(['chown','-R','other:other',d],check=True)
            R['cold'].append(ask(pre+[B,'check','pkg/'+p],d)); R['same'].append(ask(pre+[B,'check','pkg/'+p],d))
            f=d+{'math':'/pkg/math/quat.other','html':'/pkg/html/html.other'}[p]; f=f if os.path.exists(f) else max((d+'/pkg/'+p+'/'+x for x in os.listdir(d+'/pkg/'+p) if x.endswith('.other') and 'test' not in x and x!='package.other'),key=os.path.getsize)
            for k in range(2):
                s=open(f).read(); m=re.search(r'\n(?:pub )?fn [^{;]*\)[^{;\n]*\{\n',s); s=s[:m.end()]+f'    let _edit{k}: u64 = {i*10+k}\n'+s[m.end():]; open(f,'w').write(s); w=ask(pre+[B,'check','pkg/'+p],d)
            R['edit'].append(w); shutil.rmtree(d)
        n=sum(len(open(os.path.join(a,x)).readlines()) for a,_,fs in os.walk('/srv/other/work/h23/pkg/'+p) for x in fs if x.endswith('.other'))
        print(p,n,'lines,',cores,'core(s):',{k:f'{st.median(v):.0f} ({min(v):.0f}-{max(v):.0f})' for k,v in R.items()},flush=True)
