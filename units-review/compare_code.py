# vir.py <file.velt> [pk]: lowered code of the whole build and the one by units, per function, numbers of aggregates and definitions replaced by what they name
import subprocess,os,sys,re,collections
B='.'; V=os.environ['VELT_BIN']
f=os.path.abspath(sys.argv[1]); pk=len(sys.argv)>2
e0=dict(os.environ,VELT_BUILD_CACHE=B+'/cache')
e1=dict(e0,VELT_UNITS='2',VELT_UNITS_DISK=B+'/units',VELT_UNITS_MAKE='1')
if pk: e1['VELT_UNITS_PACKAGES']='1'
def go(e):
    p=subprocess.run([V,'build','--emit','vir',os.path.basename(f)],cwd=os.path.dirname(f),env=e,capture_output=True,text=True,timeout=400)
    return p.stdout, p.stderr
def fns(t):
    L=t.split('\n'); aggs={}; st={}; fn={}; ex={}
    for l in L:
        if (m:=re.match(r'agg#(\d+) (.*?) size=(.*)',l)): aggs[m[1]]=m[2]+' '+m[3].split('{')[0]
        elif (m:=re.match(r'static#(\d+) (.*)',l)): st[m[1]]=m[2]
        elif (m:=re.match(r'extern#(\d+) (\w+)',l)): ex[m[1]]=m[2]
        elif (m:=re.match(r'fn#(\d+) \w+ (\S+?)\(',l)): fn[m[1]]=m[2]
    def n(s):
        s=re.sub(r'agg#(\d+)',lambda m:'<'+aggs.get(m[1],'?')+'>',s); s=re.sub(r'extern#(\d+)',lambda m:ex.get(m[1],'?'),s)
        s=re.sub(r'fn#(\d+)',lambda m:fn.get(m[1],'?'),s)
        def stat(m):
            v=st.get(m[1],'?'); q=re.search(r'"(.*?)"',v); q=q[1] if q else v
            return 'S('+(q if re.match(r'^[ -~]*$',q) and '\\0' not in q and '\\u' not in q else 'data')+')'
        return re.sub(r'static#(\d+)',stat,s)
    out={}; cur=None
    for l in L:
        if (m:=re.match(r'fn#\d+ \w+ (\S+?)\(',l)): cur=m[1]; out[cur]=[]
        if cur is not None: out[cur].append(n(l))
        if l=='}': cur=None
    return {k:['\n'.join(v)] for k,v in out.items()}
(a,ea),(b,eb)=go(e0),go(e1)
if '--raw' in os.environ.get('VF',''): open('whole.vir','w').write(a); open('units.vir','w').write(b)
A,Bx=fns(a),fns(b)
oa=[k for k in A if k not in Bx]; ob=[k for k in Bx if k not in A]; df=[k for k in A if k in Bx and sorted(A[k])!=sorted(Bx[k])]
print(os.path.basename(f),'functions',len(A),len(Bx),'only whole',len(oa),'only units',len(ob),'differ',len(df),'| units:',' '.join(l for l in eb.split('\n') if 'built whole' in l or "can't serve" in l)[:120])

if os.environ.get('SHOW'):
    import difflib
    print('  whole only:',' '.join(oa[:12])[:600]); print('  units only:',' '.join(ob[:12])[:600])
    for k in df[:int(os.environ['SHOW'])]:
        print('  ~',k); print('\n'.join('     '+x[:170] for x in list(difflib.unified_diff(A[k][0].split('\n'),Bx[k][0].split('\n'),lineterm='',n=0))[2:14]))
# what can be wrong and not only other: a promise about a parameter only units makes, a call to another function, a check left out
def params(b): return {m[1]:set(m[2].split()) for m in re.finditer(r'param (_\d+): \S+ \[(.*?)\]',b)}
def calls(b): return collections.Counter(re.findall(r'call (\S+?)\(',b)+['INDIRECT']*len(re.findall(r'call \(_',b)))
for k in df:
    x,y=A[k][0],Bx[k][0]; p,q=params(x),params(y)
    for r in q:
        more=(q[r]&{'readonly','frozen','noalias'})-p.get(r,set())
        if more: print('  PROMISE',k[-110:],r,' '.join(sorted(more)),'| whole:',' '.join(sorted(p.get(r,set())&{'readonly','frozen','noalias'})))
    c,d=calls(x),calls(y)
    if c!=d: print('  CALLS',k[-110:],'whole+',[a[-60:] for a in (c-d)][:4],'units+',[a[-60:] for a in (d-c)][:4])
