exec(open('/home/user/b/ss/run.py').read().split("if __name__")[0])
import sys
ref={}
def go(n,s):
    f=P[n]; f=f if f[0]=='/' else R+'/'+f; d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d)
    if s: e['VELT_START_SETS']=':'.join(f'{D}/{x}.set' for x in s)
    r=subprocess.run(['/home/user/b/velt_st','build','-v',f,'-o',d+'/x'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); t=r.stderr+r.stdout
    ps=[(int(a),float(b)) for a,b in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, \d+ functions',t)]; prog=ps[max(i for i,p in enumerate(ps) if p[0]==0):]
    h=hashlib.sha256(open(d+'/x','rb').read()).hexdigest()[:8] if r.returncode==0 else 'FAILED '+t[-300:]
    if not s: ref[n]=h
    sz=os.path.getsize(d+'/x') if r.returncode==0 else 0; shutil.rmtree(d)
    print('==',n,'+'.join(s or ['nothing']),'passes',len(prog),[round(p[1]) for p in prog],'lower',re.search(r'velt: lower\s+([\d.]+)',t)[1],'bytes',sz,'SAME' if h==ref.get(n) else 'OTHER '+h,flush=True)
    last=[l for l in t.split('\n') if 'EXACT' in l or 'SURPLUS' in l]
    if s:
        for l in t.split('\n'):
            if 'TRIAL' in l or 'changed an answer' in l or ('found:' in l and len(l)<900) : print('    ',l[:600])
        if last: print('    ',re.sub(r'ClosedCycles\(.*?dynamics: \w+ \}\)\)','..',last[-1])[:1500])
A=['hello','todo','chat']
for n in P:
    go(n,None); go(n,[n])
for n in A: go(n,[x for x in A if x!=n]); go(n,A)
for n in ('hw','cls','an','md','wf'): go(n,A)
