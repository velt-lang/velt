import os,re,subprocess,tempfile,hashlib,shutil,sys
R='/home/user/branches/key-order'; D='/home/user/b/ss'
P={'hello':'examples/http_hello.velt','todo':'examples/todo_api.velt','chat':'examples/apps/chat/src/main.velt','hw':D+'/hw.velt','cls':D+'/cls.velt','an':D+'/an.velt','md':'examples/apps/markdown/demo.velt','wf':'examples/wordfreq.velt'}
base=dict(os.environ,VELT_STD=R+'/std',VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_SUPPORT_LIB='/home/user/b/libvelt_support_st2.a',VELT_UNITS='auto',VELT_LOWER_PROFILE='1')
def build(n,sets=None,keep=None):
    f=P[n]; f=f if f[0]=='/' else R+'/'+f; d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d)
    if sets: e['VELT_START_SETS']=':'.join(f'{D}/{s}.set' for s in sets)
    if keep: e['VELT_KEEP_SET']=f'{D}/{keep}.set'
    r=subprocess.run(['/home/user/b/velt_st2','build','-v',f,'-o',d+'/x'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); t=r.stderr+r.stdout
    if r.returncode: return n,'FAILED',t[-400:]
    # the program's passes: after the generator host's, which has two of its own
    ps=[(int(a),float(b),int(c)) for a,b,c in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, (\d+) functions',t)]
    prog=ps[max(i for i,p in enumerate(ps) if p[0]==0):]
    why=[l.split('velt-lower: ')[1] for l in t.split('\n') if re.search(r'pass \d+ (grew|again|not kept|kept)',l)]
    lower=re.search(r'velt: lower\s+([\d.]+)',t)[1]
    size=os.path.getsize(d+'/x'); h=hashlib.sha256(open(d+'/x','rb').read()).hexdigest()[:8]; shutil.rmtree(d)
    return n,len(prog),[round(p[1]) for p in prog],prog[-1][2],size,h,lower,[re.sub(r'cycles ClosedCycles.*?dynamics: \w+ }\)\), ','cycles .., ',w)[:330] for w in why if not w.startswith('pass 0 grew: roots 0->15, boxes 0->9, interior 0->35')]
def show(l,r): print(f'{l:22}',*r[:7],flush=True); [print('      ',w,flush=True) for w in (r[7] if len(r)>7 and l!='nothing' else [])]
if __name__=='__main__':
    for n in P: show('nothing',build(n,keep=n))
    for n in P: show('own',build(n,[n]))
    for n,s in (('hello',['todo','chat']),('todo',['hello','chat']),('chat',['hello','todo']),('hw',['hello','todo','chat']),('cls',['hello','todo','chat']),('an',['hello','todo','chat']),('md',['hello','todo','chat']),('wf',['hello','todo','chat'])): show('+'.join(s),build(n,s))
    for n,s in (('hello',['hello','todo','chat']),('todo',['hello','todo','chat']),('chat',['hello','todo','chat'])): show('all three',build(n,s))
