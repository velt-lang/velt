exec(open('/home/user/b/ss/r5.py').read().split("if __name__=='__main__'")[0])
F=['apps/hono-ssr/src/main.velt','apps/ssr-blog/src/main.velt','apps/todo-api/src/main.velt','apps/actors/src/main.velt','apps/shop-api/src/main.velt','apps/chat/src/main.velt','wordfreq.velt']
for f in F:
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d,VELT_UNITS='off',VELT_START_SETS=':'.join(f'{D}/{x}.set' for x in ('hello','todo','whttp')))
    a=dict(e,VELT_ASKED=d+'/a',VELT_ASKED_NAME='p'); p=R+'/examples/'+f
    # the generator host first, so that the file is the program's
    subprocess.run([V,'build',p,'-o',d+'/x'],cwd=os.path.dirname(p),env=e,capture_output=True)
    for c in subprocess.run(['find',d+'/c','-type','d','-name','counted'],capture_output=True,text=True).stdout.split(): shutil.rmtree(c)
    r=subprocess.run([V,'build','-v',p,'-o',d+'/x'],cwd=os.path.dirname(p),env=a,capture_output=True,text=True); t=r.stderr
    if r.returncode or not os.path.exists(d+'/a/p.asked'): print(f,'FAILED',t[-300:]); continue
    last={}; early=[]
    for l in open(d+'/a/p.asked'):
        q=l.split()
        if len(q)!=5: continue
        (early.append(q) if q[2]=='-' else last.__setitem__(q[0],q))
    seen={}
    n=len(early); same=0; 
    byq={q[0]:q for q in early}
    same=[s for s in last if s in byq and byq[s][3]==last[s][3] and last[s][1]=='-']; other=[s for s in last if s in byq and byq[s][3]!=last[s][3]]; new=[s for s in last if s not in byq]; own=[s for s in last if last[s][1]!='-']
    ps=re.findall(r'pass (\d): ([\d.]+) ms, (\d+) functions',t)
    print(f,'functions',len(last),'same answers in the pass before',len(same),f'{100*len(same)/len(last):.1f}%','other answer',len(other),'new',len(new),'own',len(own),ps,flush=True); shutil.rmtree(d)
