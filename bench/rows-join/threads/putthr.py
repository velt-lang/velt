# putall.py <kit> <name> <n[:seed]> <catch> [list]: each program built as VIR the ordinary way and through the join; what differs, by content
import subprocess,sys,os,glob,json,re,concurrent.futures as cf
sys.path.insert(0,'/home/user/b9'); from virfn import fns
D='/home/user/b9'; kit,name,n,c=sys.argv[1:5]
fs=[l for l in open(sys.argv[5] if len(sys.argv)>5 else D+'/g600p.txt').read().split('\n') if l.endswith('.velt')]
env={'PATH':os.environ['PATH'],'HOME':D+'/coldh/vir-tl0','TMPDIR':D+'/tmp','VELT_ZIG':glob.glob(D+'/zighome/cache/zig/*/*/zig')[0],'VELT_BUILD_STAMP':'off','VELT_CACHE_WARM':'off'}
if c!='0': env['VELT_TRIAL_CATCH']=c
os.makedirs(D+'/tmp/pa',exist_ok=True)
def run(f,o,extra):
    try: p=subprocess.run([D+f'/pk/{kit}/bin/veltc','build','--emit=vir',f,'-o',o+'.bin'],cwd=D+'/cls',env={**env,**extra},stdout=open(o,'wb'),stderr=subprocess.PIPE,timeout=300)
    except subprocess.TimeoutExpired: return 'timeout',''
    return p.returncode,p.stderr.decode(errors='replace')
import hashlib
U=os.environ.get('VELT_UNITS',''); env.update({'VELT_UNITS':U} if U else {}); env.update({k:os.environ[k] for k in ('VELT_TRIAL_MOVE','VELT_TRIAL_MOVE_CHECK','VELT_TRIAL_THREADS','VELT_TRIAL_CHUNK','VELT_TRIAL_OWN','VELT_TRIAL_DRY','VELT_TRIAL_WHOLE') if k in os.environ})
BC=f'{D}/out/putbase-{kit}-{c}{U}.json'; base=json.load(open(BC)) if os.path.exists(BC) else {}
def one(f):
    o=f"{D}/tmp/pa/{name}-{re.sub(r'[^a-z0-9_]+','_',f.lower())[-60:]}"
    r1,e1=run(f,o+'.1',{'VELT_TRIAL_PUT':n,'VELT_TRIAL_SHARE':'1'})
    if f in base and base[f][0]==r1:
        r0,e0,h=base[f]
        if r1!=0 or hashlib.sha256(open(o+'.1','rb').read()).hexdigest()==h: open(o+'.0','wb').close(); known=True
        else: r0,e0=run(f,o+'.0',{}); known=False
    else: r0,e0=run(f,o+'.0',{}); known=False; base[f]=[r0,e0,hashlib.sha256(open(o+'.0','rb').read()).hexdigest()]
    e1=e1 if isinstance(e1,str) else ''
    notes=[l for l in e1.split('\n') if l.startswith('put: ')]; more=bool(re.search(r' [1-9]\d* modules more',e1)); m1='\n'.join(l for l in e1.split('\n') if not l.startswith(('put: ','join: ','threads: ')))
    r={'rc':[r0,r1],'notes':[x for x in notes[1:] if not re.match(r'put: \d+ def',x)],'n':notes[:1],'mods':more}
    if m1!=e0:
        r['msg']='order' if sorted(e0.split('\n'))==sorted(m1.split('\n')) else m1[-1200:]
    if r0==r1==0:
        a,b=open(o+'.0','rb').read(),open(o+'.1','rb').read()
        if known or a==b: r['vir']='same'
        else:
            x,y=fns(o+'.0'),fns(o+'.1'); d=[k for k in x if k in y and x[k]!=y[k]]
            r['vir']='numbers' if not d and set(x)==set(y) else {'gone':[k for k in x if k not in y][:5],'new':[k for k in y if k not in x][:5],'differ':len(d),'names':d[:5]}
    for s in ('.0','.1'): os.truncate(o+s,0)
    return f,r
res={}
with cf.ThreadPoolExecutor(int(os.environ.get('J','3'))) as ex:
    for f,r in ex.map(one,fs): res[f]=r
json.dump(base,open(BC,'w')); json.dump(res,open(f'{D}/out/put-{name}.json','w'),indent=0)
import collections
C=collections.Counter()
for f,r in res.items(): C['rc %s'%r['rc'] if r['rc'][0]!=r['rc'][1] else 'built' if r['rc'][0]==0 else 'refused both']+=1; C['vir '+(r['vir'] if isinstance(r.get('vir'),str) else 'content' if 'vir' in r else '-')]+=1; C['messages '+('same' if 'msg' not in r else 'order' if r['msg']=='order' else 'other')]+=1
print(name,n,c,dict(C)); N=collections.Counter()
for r in res.values():
    for x in r['notes']: N[re.sub(r': \d+:.*','',x)]+=1
print(N.most_common(60)); print('PUTALL END')
