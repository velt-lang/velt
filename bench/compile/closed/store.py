# store.py <gp name>: a program's own last build as the store; rows a, b, c; with and without, middle of 5; then the check
import subprocess,os,re,sys,statistics as st,shutil,time
S='/home/user/branches/slotviews'; G='/home/user/build/gp/'+sys.argv[1]; K='/home/user/build/kf'; O=K+'/so'; os.makedirs(O,exist_ok=True)
E=dict(os.environ); E.update(VELT_STD=S+'/std',PATH='/home/user/build/tools/bin:'+E['PATH'],VELT_HOME='/home/user/build/rvk/whome',VELT_BUILD_STAMP='off',VELT_UNITS='auto',VELT_NATIVE_FROM_SOURCE='1',VELT_CLI='/home/user/build/cli/start3/velt-cli/velt',VELT_COMPILER=G+'/velt',VELT_ZIG='/home/user/build/home/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig',VELT_BUILD_CACHE=K+'/warm-'+sys.argv[1])
if not os.path.isdir(E['VELT_BUILD_CACHE']): subprocess.run([G+'/velt','cache','warm'],env=E)
P=S+'/packages/http-server/src/'+'bytes.velt'
def sig(i): return ('extra: i64 = %d'%i) if i%2 else ('extra: string = "%d"'%i)
progs={'http_hello':(S+'/examples','zzhello.velt'),'chat':(S+'/bench/chat/velt','zzchat.velt')}
hello=open(S+'/examples/http_hello.velt').read().replace('counter.add(1);','counter.add(step(1));').replace('async function main() {','function step(n: i64): i64 {\n  return n + 0;\n}\n\nasync function main() {',1)
chat=open(S+'/bench/chat/velt/server.velt').read()
def edit(p,row,i):
    if p=='chat':
        if row=='a': r=chat.replace('s.length > 32)','s.length > %d)'%(32+i))
        elif row=='b': r=chat.replace('function codePoints(s: string): i64','function codePoints(s: string, %s): i64'%sig(i))
        else: r=chat
        assert row=='c' or r!=chat; return r
    if row=='a': r=hello.replace('return n + 0;','return n + %d;'%i)
    elif row=='b': r=hello.replace('step(n: i64)','step(n: i64, %s)'%sig(i))
    else: r=hello
    assert row=='c' or r!=hello; return r
pkg0=open(P).read()
def pkg(i): r=pkg0.replace('panic(`ICE: http-server:','panic(`ICE %d: http-server:'%i,1); assert r!=pkg0; return r
def build(p,row,i,**env):
    d,f=progs[p]; open(d+'/'+f,'w').write(edit(p,row,i))
    if row=='c': open(P,'w').write(pkg(i))
    e=dict(E); e.update(env); t=time.time()
    r=subprocess.run([G+'/velt','build',f,'-o',O+'/'+p,'--timings'],cwd=d,env=e,stdout=subprocess.PIPE,stderr=subprocess.STDOUT); w=(time.time()-t)*1e3
    return r.returncode,r.stdout.decode(errors='replace'),w
def ms(t,name):
    m=re.search(r'^velt: +%s +([\d.]+) ms'%re.escape(name),t,re.M); return float(m[1]) if m else 0
n=0; out=open(K+'/store-out.txt','w')
def say(*a): print(*a); print(*a,file=out,flush=True)
try:
  for p in ('http_hello','chat'):
    for row in 'abc':
        T={0:[],1:[]}; L={0:[],1:[]}; W=[]; tak=[]
        for k in range(7):
            for on in (0,1):
                n+=1; env={'VELT_KEPT_FUNCTIONS':'1'} if on else {}
                rc,t,w=build(p,row,n,**env)
                if rc: say('FAILED',p,row,on,t[-600:]); continue
                if k<2: continue  # the store's first builds
                T[on].append(ms(t,'total')); L[on].append(ms(t,'lower'))
        n+=1; rc,t,w=build(p,row,n,VELT_KEPT_FUNCTIONS='1',VELT_LOWER_PROFILE='1'); open(f'{O}/{p}.{row}.prof','w').write(t)
        n+=1; rc0,t0,w=build(p,row,n,VELT_LOWER_PROFILE='1'); open(f'{O}/{p}.{row}.plain','w').write(t0)
        m=lambda x:round(st.median(x),1) if x else None
        say(f'{p} {row}: total without {m(T[0])} with {m(T[1])} | lower without {m(L[0])} with {m(L[1])}  (best total {min(T[0] or [0]):.0f} / {min(T[1] or [0]):.0f})')
        for x in re.findall(r'^velt-lower: pass \d: [\d.]+ ms, \d+ functions.*$',t0,re.M): say('   without:',x[12:80])
        for x in re.findall(r'^velt-lower: pass \d: [\d.]+ ms, \d+ functions.*$|^velt-lower: pass \d kept: .*$|^velt: \d+ functions: \d+ taken[^;]*|^velt: kept functions written.*$|^velt: versions with another.*$|^velt: +kept code read .*$',t,re.M): say('   with:',x[:230])
        n+=1; rc,t,w=build(p,row,n,VELT_KEPT_FUNCTIONS='1',VELT_PIECE_CHECK='1'); say('   check: rc',rc,[x[:300] for x in re.findall(r'^.*kept check.*$',t,re.M)][:4])
finally:
    open(P,'w').write(pkg0)
    for d,f in progs.values():
        if os.path.exists(d+'/'+f): os.remove(d+'/'+f)
