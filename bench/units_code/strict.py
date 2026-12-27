"""strict.py <tree> <out dir> <i> <n> [name filter]: for every n-th golden, the VIR of its whole build against that from std's
unit on disk, function by function, with the numbers (functions, types, texts, variables, blocks) taken out.
One JSON line per golden: functions only in one, functions that differ with a digest of the difference."""
import os,re,subprocess,sys,json,hashlib,difflib,collections,time
from concurrent.futures import ThreadPoolExecutor
R,O,I,N=sys.argv[1].rstrip('/'),sys.argv[2],int(sys.argv[3]),int(sys.argv[4]); only=sys.argv[5] if len(sys.argv)>5 else ''
V=os.environ['CARGO_TARGET_DIR']+'/debug/velt'; U=O+'/unit'; os.makedirs(U,exist_ok=True)
base={k:v for k,v in os.environ.items() if not k.startswith('VELT_UNITS')}; base.pop('VELT_STD',None); base['NO_COLOR']='1'
def velt(f,args,**e):
    try: r=subprocess.run([V]+args+[os.path.basename(f)],cwd=os.path.dirname(f),env=dict(base,**e),capture_output=True,timeout=300)
    except subprocess.TimeoutExpired: return '','TIMEOUT',False
    return r.stdout.decode(errors='replace'),r.stderr.decode(errors='replace'),r.returncode==0
def make(f): return velt(f,['check'],VELT_UNITS='2',VELT_UNITS_DISK=U,VELT_UNITS_MAKE='1')
def goldens():
    for d,ds,fs in os.walk(R+'/tests/golden'):
        ds[:]=sorted(x for x in ds if x[0]!='_')
        for f in sorted(fs):
            p=d+'/'+f
            if f.endswith('.velt') and f[0]!='_' and os.path.exists(p[:-5]+'.out') and not re.search(r'// requires: windows',open(p,errors='replace').read(1500)): yield p
    for f in sorted(os.listdir(R+'/examples')):
        if f.endswith('.velt'): yield R+'/examples/'+f
class Vir:
    def __init__(s,text):
        L=text.split('\n'); fn={}; st={}; ag={}
        for l in L:
            if l.startswith('fn#'):
                m=re.match(r'fn#(\d+) .*?(\S+)\(',l) ; fn[m[1]]=m[2]
            elif l.startswith('static#'):
                a,b=l[7:].split(' ',1); st[a]=b
            elif l.startswith('agg#'):
                a,b=l[4:].split(' ',1); ag[a]=b
        # a type by its text, its parts one level by theirs
        h=lambda x:hashlib.md5(x.encode()).hexdigest()[:6]
        nm=lambda b:b.split(' object ')[0] if ' object ' in b else b.split(' { ')[0]
        one=lambda b:re.sub(r'agg#(\d+)',lambda m:'<'+nm(ag.get(m[1],'?'))+'>',b)
        s.agg={a:one(b) for a,b in ag.items()}
        sub_f=lambda m:'fn#'+fn.get(m[1],'?')
        sub_s=lambda m:'S"'+re.sub(r'(fn|static)#\d+',r'\1#',st.get(m[1],'?'))[:160]+'"'
        sub_a=lambda m:'A{'+s.agg.get(m[1],'?')+'}'
        s.f={}; cur=None
        for l in L:
            if l.startswith('fn#'):
                m=re.match(r'fn#(\d+) (.*)$',l); name=fn[m[1]]; cur=[re.sub(r'agg#(\d+)',sub_a,m[2])]
            elif cur is not None:
                if l=='}':
                    s.f[name]=s.renumber(cur); cur=None
                else:
                    l=re.sub(r'fn#(\d+)( \S+(?=\())?',sub_f,l); l=re.sub(r'static#(\d+)',sub_s,l); l=re.sub(r'extern#\d+ ','extern ',l); l=re.sub(r'agg#(\d+)',sub_a,l); cur.append(l.strip())
    @staticmethod
    def renumber(ls):
        v={}; b={}
        t='\n'.join(ls)
        # variables and blocks by first appearance, but not in texts
        def r(m):
            if m[0][0]=='S': return m[0]
            if m[1]: return '_v%d'%v.setdefault(m[1],len(v))
            return 'bb%d'%b.setdefault(m[2],len(b))
        return re.sub(r'S"[^\n]*?"(?=[ ,)}\]\n]|$)|(?<![\w])_(\d+)(?!\w)|(?<!\w)bb(\d+)(?!\w)',r,t).split('\n')
def loose(l):  # a line without its variables, for the kind of a difference
    l=re.sub(r'_v\d+','_',l); l=re.sub(r'bb\d+','bb',l); l=re.sub(r' at \S+?:\d+:\d+','',l); return l
CALL=re.compile(r'call (?:fn#(\S+?)\(|\()')
def calls(ls):
    c=collections.Counter()
    for l in ls:
        m=CALL.search(l)
        if m: c[m[1] or '*']+=1
    return c
def compare(f):
    rel=f[len(R)+1:]; t=time.time()
    w,we,wok=velt(f,['build','--emit','vir'],VELT_UNITS='off')
    u,ue,uok=velt(f,['build','--emit','vir'],VELT_UNITS='always',VELT_UNITS_DISK=U,VELT_UNITS_SAY='1')
    if "std's unit loaded from disk" not in ue and 'built whole-program' not in ue:
        make(f); u,ue,uok=velt(f,['build','--emit','vir'],VELT_UNITS='always',VELT_UNITS_DISK=U,VELT_UNITS_SAY='1')
    out={'g':rel,'loaded':"std's unit loaded from disk" in ue,'say':[l for l in ue.split('\n') if l.startswith('velt-units')][:6]}
    if wok!=uok: out['builds']=[wok,uok,(we if not wok else ue)[-600:]]; return out
    if not wok: out['nobuild']=we[-200:]; return out
    if any('whole-program' in l or "can't serve" in l for l in out['say']) or not out['loaded']: out['whole']=1; return out
    W,X=Vir(w),Vir(u); out['fns']=[len(W.f),len(X.f)]
    out['only_w']=sorted(set(W.f)-set(X.f)); out['only_u']=sorted(set(X.f)-set(W.f)); d={}
    for k in W.f:
        if k in X.f and W.f[k]!=X.f[k]:
            a,b=W.f[k],X.f[k]; ca,cb=collections.Counter(map(loose,a)),collections.Counter(map(loose,b))
            m,p=ca-cb,cb-ca; ka,kb=calls(a),calls(b)
            sig={'-':sorted(m.elements())[:40],'+':sorted(p.elements())[:40],'c-':dict(ka-kb),'c+':dict(kb-ka)}
            dg=hashlib.md5(json.dumps([sig['-'],sig['+']]).encode()).hexdigest()[:10]
            d[k]=dg; 
            q=f'{O}/sig/{dg}.json'
            if not os.path.exists(q):
                open(q,'w').write(json.dumps(dict(sig,g=rel,fn=k,la=len(a),lb=len(b),diff=list(difflib.unified_diff(a,b,lineterm='',n=2))[:200]),indent=1))
    out['diff']=d; out['t']=round(time.time()-t,1); return out
if __name__=='__main__':
    os.makedirs(O+'/sig',exist_ok=True); open(O+'/warm.velt','w').write('console.log(1);\n'); make(O+'/warm.velt')
    all_=[g for i,g in enumerate(goldens()) if (only in g if only else i%N==I)]
    # one that says why, first
    log=open(f'{O}/r{I}of{N}{only.replace("/","_")}.jsonl','w'); n=0
    with ThreadPoolExecutor(int(os.environ.get('J','4'))) as x:
        for r in x.map(compare,all_):
            log.write(json.dumps(r)+'\n'); log.flush(); n+=1
    print('strict done',n)
