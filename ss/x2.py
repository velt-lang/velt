exec(open('/home/user/b/ss/r5.py').read().split("if __name__=='__main__'")[0])
import glob,concurrent.futures as cf,io,contextlib
F=[f for f in glob.glob(R+'/examples/**/*.velt',recursive=True) if re.search(r'^(async )?function main\(',open(f).read(),re.M) and 'http-server' in open(f).read()+''.join(open(g).read() for g in glob.glob(os.path.dirname(f)+'/*.velt'))]
F=sorted(set(F))[:40]
A=['hello','todo','whttp']; B=['chat','wsock']
def one(f):
    out=[]
    for s in (A,B):
        d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d,VELT_UNITS='off',VELT_START_SETS=':'.join(f'{D}/{x}.set' for x in s))
        r=subprocess.run([V,'build','-v',f,'-o',d+'/x'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); t=r.stderr+r.stdout; shutil.rmtree(d)
        if r.returncode: out.append('FAILED '+t[:100].replace('\n',' ')); continue
        L=t.split('\n'); k=max(q for q,l in enumerate(L) if re.search(r'pass 0: [\d.]+ ms',l)); w=[l for l in L[:k] if 'without the start' in l]; t='\n'.join(w+L[k:])
        g=[l.split('velt-lower: ')[1] for l in t.split('\n') if re.search(r'pass \d+ grew|without the start',l)]
        out.append(re.sub(r'cycles ClosedCycles.*?dynamics: \w+ }\)\)(, )?','cycles.. ',' || '.join(g))[:260] or 'ONE PASS')
        if 'without the start' not in out[-1]: break
    return f[len(R)+10:],out
with cf.ThreadPoolExecutor(2) as ex:
    for f,o in ex.map(one,F): print(f); [print('     ',x) for x in o]; sys.stdout.flush()
