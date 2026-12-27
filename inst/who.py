# who reaches the new functions: for groups of functions, which roots (first functions outside the group) name them
import subprocess,re,collections,sys
obj,fa,fb=sys.argv[1:4]
A={l.split()[0] for l in open(fa)}; B={l.split()[0] for l in open(fb)}
E=collections.defaultdict(set); f=None
data=collections.defaultdict(set); 
for l in subprocess.run(['objdump','-dr','--no-show-raw-insn',obj],capture_output=True,text=True).stdout.split('\n'):
    m=re.match(r'[0-9a-f]+ <(.*)>:$',l)
    if m: f=m[1]; continue
    m=re.search(r'R_X86_64_\w+\s+(\S+?)([-+]0x[0-9a-f]+)?$',l)
    if m and f: E[f].add(m[1])
# data symbols -> functions
syms=[]
for l in subprocess.run(['objdump','-t',obj],capture_output=True,text=True).stdout.split('\n'):
    m=re.match(r'([0-9a-f]{16}) .{7} (\S+)\s+([0-9a-f]{16}) (?:\.hidden )?(\S+)$',l)
    if m and m[2].startswith('.data'): syms.append((m[2],int(m[1],16),int(m[3],16),m[4]))
syms.sort(); sec=None; import bisect
for l in subprocess.run(['objdump','-r',obj],capture_output=True,text=True).stdout.split('\n'):
    if 'RELOCATION' in l: sec=l.split('[')[1].split(']')[0]; continue
    m=re.match(r'([0-9a-f]{16}) \S+\s+(\S+)',l)
    if m and sec and sec.startswith('.data'):
        o=int(m[1],16); i=bisect.bisect_right(syms,(sec,o,1<<62,''))-1
        if i>=0 and syms[i][0]==sec and syms[i][1]<=o<syms[i][1]+syms[i][2]: E[syms[i][3]].add(re.sub(r'[-+]0x.*','',m[2]))
# dominators by removal: how many functions vanish when node x is cut
root='velt_main'
def reach(cut=()):
    seen={root}; st=[root]
    while st:
        x=st.pop()
        for y in E.get(x,()):
            if y not in seen and y not in cut: seen.add(y); st.append(y)
    return seen
all_=reach(); fn=[x for x in all_ if x in B]; print('reached',len(fn),'of',len(B))
res=[]
cand=[x for x in all_ if not x.startswith('.L')]
base=len(fn)
for x in cand:
    if x==root: continue
    n=base-sum(1 for y in reach((x,)) if y in B); res.append((n,x))
res.sort(reverse=True)
for n,x in res[:int(sys.argv[4])]: print(n,x[:110],'NEW' if x not in A else '')
