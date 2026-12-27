import subprocess,os,re,collections,shutil,sys
sys.path.insert(0,'/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad')
import io,contextlib
with contextlib.redirect_stdout(io.StringIO()): exec(open('/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad/sq5.py').read().split("add('stub + nothing'")[0])
H=D+'/tmp/livehome'; shutil.rmtree(H,ignore_errors=True); shutil.copytree(D+'/u/trial3',H,symlinks=True)
def live(src,name):
    f=f'{D}/st/chat/bis_{name}.velt'; open(f,'w').write(src); e={x:os.environ[x] for x in ('PATH','VELT_ZIG')}; e.update(HOME=H,VELT_NATIVE_FROM_SOURCE='1',VELT_UNITS='off',VELT_SAY_LIVE='1',VELT_BUILD_CACHE=H+'/.velt/bc2',VELT_CLI=D+'/tr/veltcli',VELT_COMPILER=D+'/target/debug/velt',VELT_STD=D+'/next/std',VELT_SHARE=D+'/next/share/velt')
    q=subprocess.run([D+'/target/debug/velt','check',f],env=e,capture_output=True,text=True); os.replace(f,f'{D}/tmp/bis_{name}.velt')
    parent=None; out={}; n=0
    # the last check in the output is the program's
    for l in q.stderr.splitlines():
        if l.startswith('WALK '): parent=l[5:]
        elif l.startswith('LIVE '): m=re.match(r'LIVE (\d+) (\S+) (.*) at (\S+)',l); out[m[1]]=(m[2],m[3],m[4].split('/')[-1],parent)
    print(name,q.returncode,'live definitions',len(out),q.stderr[-200:] if q.returncode else ''); return out
live(no,'stub0'); live(full,'whole0'); A=live(no+'// 2','stub'); B=live(full+'// 2','whole')
key=lambda v:(v[0],v[1]); a={key(v) for v in A.values()}; new=[(i,v) for i,v in B.items() if key(v) not in a]
print('more with sqlite:',len(new)); mod=collections.Counter('/'.join(v[0].split('/')[:-1])[-45:] for _,v in new); print(mod.most_common(25)); print(collections.Counter(v[2] for _,v in new).most_common(12))
par=collections.Counter(v[3] for _,v in new); 
print('who brought most:'); [print(n,p,B.get(p,('?','?'))[:3]) for p,n in par.most_common(12)]
print('---- chains')
order=list(B); pos={i:n for n,i in enumerate(order)}; newset=[i for i,_ in new]
print('first new ones, in order:')
for i in newset[:6]+[x for x in newset if B[x][2].startswith('live_methods')][:14]: print('  ',pos[i],B[i][:3],'<-',B.get(B[i][3],('?','?'))[:2])
for want in ('std/text/regex','std/compress/inflate','std/net/http/fetch/client','std/net/websocket'):
    i=next(x for x in newset if B[x][0].startswith(want)); ch=[]
    while i in B and len(ch)<14: ch.append(f'{B[i][0]} {B[i][1].split("::")[-1]} [{B[i][2]}]'); i=B[i][3]
    print('\n',want,'\n     '+'\n  <- '.join(ch))
