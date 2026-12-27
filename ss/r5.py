exec(open('/home/user/b/ss/run.py').read().split("if __name__")[0])
import sys
R='/home/user/branches/sw2'; V='/home/user/b/velt_ss'; D='/home/user/b/ss/n'; os.makedirs(D,exist_ok=True)
base.update(VELT_STD=R+'/std',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_ss.a')
W=R+'/share/velt/warm/server/src/'
P.update(whttp=W+'http.velt',wsock=W+'socket.velt',re=D+'/re.velt',js=D+'/js.velt',rf=D+'/rf.velt')
open(D+'/re.velt','w').write('const m = "a1b22".match(/[0-9]+/g);\nconsole.log(m?.length, "x-y".replace(/-/, "+"));\n')
open(D+'/js.velt','w').write('type P = { a: number; b: string[] };\nconst p = JSON.parse("{\\"a\\":1,\\"b\\":[\\"x\\"]}") as P;\nconsole.log(JSON.stringify(p), p.b.length);\n')
open(D+'/rf.velt','w').write('import { writeFile, readFile, exists } from "velt/fs";\nasync function main() { try { const t = await readFile("nothing.txt"); console.log(t.length); } catch (e) { console.log("no file"); } }\n')
P.update(re=D+'/re.velt',js=D+'/js.velt',rf=D+'/rf.velt')
ref={}
def go(n,s,units,keep=None):
    f=P[n]; f=f if f[0]=='/' else R+'/'+f; d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d,VELT_UNITS=units)
    if s: e['VELT_START_SETS']=':'.join(f'{D}/{x}.set' for x in s)
    if keep: e['VELT_KEEP_SET']=f'{D}/{keep}.set'
    r=subprocess.run([V,'build','-v',f,'-o',d+'/x'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); t=r.stderr+r.stdout
    if r.returncode: print(n,s,'FAILED',t[:300]); shutil.rmtree(d); return
    ps=[(int(a),float(b)) for a,b in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, \d+ functions',t)]; prog=ps[max(i for i,p in enumerate(ps) if p[0]==0):]
    h=hashlib.sha256(open(d+'/x.o','rb').read()).hexdigest()[:8]; sz=os.path.getsize(d+'/x'); shutil.rmtree(d)
    if not s: ref[n]=(h,sz)
    g=[l.split('velt-lower: ')[1] for l in t.split('\n') if re.search(r'pass \d+ (grew|found)|again:|without the start',l)]
    k=len(prog)-1
    print(f'{n:6} {units:6}','+'.join(s or ['nothing'])[:40].ljust(41),'passes',len(prog),'lower',re.search(r'velt: lower\s+([\d.]+)',t)[1],'size',sz,f'{100*(sz/ref[n][1]-1):+.2f}%' if n in ref else '','SAME' if n in ref and h==ref[n][0] else '',flush=True)
    if s and k:
        for w in g[-2*k:]: print('      ',re.sub(r'cycles ClosedCycles.*?dynamics: \w+ }\)\)(, )?','cycles.. ',w)[:420],flush=True)
if __name__=='__main__':
    for n in (P if len(sys.argv)<2 else sys.argv[1].split(',')): go(n,None,'off',keep=n)
    H=['hello','todo','chat','whttp','wsock']
    for n in H: go(n,H,'off'); 
    for n in ('hello','chat'): go(n,H,'always')
    for n in ('hw','cls','an','md','wf','re','js','rf'): go(n,H,'off')
