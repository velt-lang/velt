import sys; sys.argv=['x','none']; exec(open('/home/user/b/lf/lf.py').read())
import collections
S=[json.loads(l) for l in open('/home/user/b/lf/scan.jsonl')]
by=collections.defaultdict(list)
for f,rc,l in S:
    s=open(f.replace("/home/user/branches/key-order",R)).read()
    if rc==0 and len(set(l))==1 and not re.search(r'from "\.|import "\.|^import .*native|@jsx',s,re.M) and len(s)<9000: by[l[0]].append(f)
print({k:len(v) for k,v in by.items()})
random.seed(7); J=[]
ks=sorted(by)
for a,b in itertools.combinations(ks,2):
    for i in range(6): J.append((random.choice(by[a]),random.choice(by[b])))
def pair(j):
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2')
    for n,f in zip('ab',j):
        s=open(f.replace("/home/user/branches/key-order",R)).read(); run='main();' if re.search(r'^(async )?function main\(',s,re.M) else ''
        open(f'{d}/{n}.velt','w').write(f'{s}\n{run}\nexport const {n} = 1;\n')
    open(d+'/main.velt','w').write('import { a } from "./a";\nimport { b } from "./b";\nconsole.log(a + b);\n')
    x=go(d+'/main.velt',False); y=go(d+'/main.velt',True); shutil.rmtree(d)
    return j,x,y
c=collections.Counter()
with cf.ThreadPoolExecutor(2) as ex:
    for j,x,y in ex.map(pair,J):
        n=[os.path.basename(f)[:-5] for f in j]; lx=[r for r in x[1] if r in LATE]; ly=[r for r in y[1] if r in LATE]
        same=x[0]==y[0] and x[2]==y[2] and x[3]==y[3]; c[(x[0],same)]+=1; c['fewer']+=len(x[1])<len(y[1])
        if False: print(dict(c),flush=True)
        if not same or x[0]=='timeout': print(n,x[0],y[0],'OTHER',lx,ly,x[3][:300].replace('\n',' | '),'###',y[3][:300].replace('\n',' | '),flush=True)
print("END",c)
