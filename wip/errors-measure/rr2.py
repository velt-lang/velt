# rr.py <name>...: calls in the page's objects whose result comes back through a place on the caller's stack that is tested at once (tag, then value):
# how many, how many of them with at most one 8-byte value, direct or not, and the bytes of the stack instructions they need (rough: straight line after the call only)
import subprocess,glob,re,sys,collections
A={'rdi','rsi','rdx','rcx','r8','r9'}
def go(n):
    C=collections.Counter(); D=collections.defaultdict(lambda:[0,0]); taken=set(); std=set()
    for o in glob.glob(f'/home/user/w/def-{n}/hot-use*.o')+glob.glob(f'/home/user/w/def-{n}/hot-use.std/*.o'):
        t=subprocess.run(['objdump','-d','-r','-w','--no-addresses',o],capture_output=True,text=True).stdout
        F=[[]]
        for l in subprocess.run(['objdump','-r','-w',o],capture_output=True,text=True).stdout.split('\n'):
            q=l.split()
            if len(q)==3 and q[1].startswith('R_X86') and 'PLT32' not in q[1]: taken.add(re.sub(r'[-+]0x[0-9a-f]+$','',q[2]))
        if '.std/' in o: std|={l.split()[-1] for l in subprocess.run(['nm','--defined-only',o],capture_output=True,text=True).stdout.split('\n') if l}
        for l in t.split('\n'):
            if l.endswith('>:'): F.append([]); continue
            q=l.split('\t')
            if len(q)>=3: F[-1].append([len(q[1].split()),q[2].strip(),' '.join(q[3:])])
        for I in F:
            for i,(z,x,r) in enumerate(I):
                if not x.startswith('call'): continue
                C['calls']+=1
                slots={}
                for j in range(i-1,max(-1,i-26),-1):
                    y=I[j][1]
                    if y.startswith(('call','j','ret')): break
                    m=re.match(r'lea +(?:0x([0-9a-f]+))?\(%rsp\),%(\w+)$',y)
                    if m and m[2] in A: slots[int(m[1] or '0',16)]=I[j][0]
                if not slots: continue
                tag=None; words=set(); by=0
                for j in range(i+1,min(len(I),i+16)):
                    y=I[j][1]
                    if y.startswith(('call','ret','jmp')): break
                    for m in re.finditer(r'(?:0x([0-9a-f]+))?\(%rsp\)',y):
                        a=int(m[1] or '0',16)
                        read=not re.search(r'\(%rsp\)$',y) or y.startswith(('cmp','test'))
                        if y.startswith('lea') or not read: continue
                        if tag is None:
                            if a in slots and (y.startswith('cmp') or j<i+4): tag=a; by+=I[j][0]+slots[a]
                        elif a!=tag and tag<a<tag+72:
                            sz=2 if 'xmm' in y and re.match(r'mov[au]p',y) else 1
                            words.add(a//8); 
                            if sz==2: words.add(a//8+1)
                            by+=I[j][0]
                        elif a==tag: by+=I[j][0]
                if tag is None: continue
                ind='*' in x; k=('indirect' if ind else 'direct',min(len(words),2))
                C[k]+=1; C[('bytes',)+k]+=by
                if not ind:
                    m=re.search(r'R_X86_64_PLT32\s+(\S+?)(?:-0x4)?$',r); e=D[(m[1] if m else '?',k[1])]; e[0]+=1; e[1]+=by
    for w in (1,2):
        g=lambda f:(sum(v[0] for (c,x),v in D.items() if x==w and f(c)),sum(v[1] for (c,x),v in D.items() if x==w and f(c)))
        print(n,'direct, words',w,'free to change %d calls %d bytes'%g(lambda c:c not in taken and c not in std and c!='?'),'| address taken %d, %d'%g(lambda c:c in taken),'| prebuilt std %d, %d'%g(lambda c:c in std and c not in taken),'| unknown %d, %d'%g(lambda c:c=='?'))
    T=collections.Counter()
    for (c,x),v in D.items():
        if x==1: T[re.sub(r'\d+.*','',c[:12]) if c.startswith('_G') else '/'.join(re.findall(r'P\d+([a-z_]+)',c)[:4])]+=v[1]
    print(T.most_common(12))
    return C
for n in sys.argv[1:]:
    C=go(n); print(n,'calls',C['calls'])
    for d in ('direct','indirect'):
        for w in (0,1,2): print('  ',d,'value words read',w if w<2 else '2+','calls',C[(d,w)],'bytes',C[('bytes',d,w)])
