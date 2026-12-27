# frames.py <name>...: the page's functions (objects of pgA's hot-use): frames (sub rsp) summed, large ones, the page's own hot functions
import subprocess,glob,re,sys,os
W=os.environ.get('W',os.path.expanduser('~/w')); R={}
for n in sys.argv[1:]:
    F={}
    for o in glob.glob(f'{W}/def-{n}/hot-use*.o')+glob.glob(f'{W}/def-{n}/hot-use.std/*.o'):
        f=None
        for l in subprocess.run(['objdump','-d','--no-show-raw-insn',o],capture_output=True,text=True).stdout.split('\n'):
            if l.endswith('>:'): f=l[l.index('<')+1:-2]; F.setdefault(f,0); k=0; loop=False
            elif f and k<45 and l:
                k+=1
                m=re.search(r'(?:lea +-|sub +\$)0x([0-9a-f]+)(?:\(%rsp\))?,%r11$',l)   # stack probes: a loop down to r11, a page a turn
                if m: F[f]+=int(m[1],16); loop=True; continue
                m=re.search(r'sub +\$0x([0-9a-f]+),%rsp',l)
                if m:
                    if loop and m[1]=='1000': loop=False
                    else: F[f]+=int(m[1],16)
                    if m[1]!='1000': k=99
    R[n]=F; v=sorted(F.values()); print(n,'functions',len(F),'sum of frames',sum(v),'over 1 KB',sum(x>1024 for x in v),'over 4 KB',sum(x>4096 for x in v),'largest',v[-3:])
hot=['renderNode','splitComponentProps','createComponentState','renderVNodeToString','jsxs','renderChildren','renderComponent']
for h in hot:
    for n,F in R.items():
        t=sorted((x for f,x in F.items() if re.search(r'N\d+'+h+r'(?![a-z])',f)),reverse=True)
        if t: print(h,n,'count',len(t),'sum',sum(t),'top',t[:4])
