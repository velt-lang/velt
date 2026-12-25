import re,sys,collections
exec(open('/tmp/w82t/grp.py').read().split("if __name__")[0])
def funcs(f):
    name=None
    for l in open(f,errors='replace'):
        if l.startswith('fn#'): name=re.match(r'fn#\d+ (?:[a-z]+ )*(\S+?)\(',l); name=name and name[1]; bl={};cur=None
        elif name and l.startswith('}'): yield name,bl; name=None
        elif name:
            m=re.match(r'\s*bb(\d+)',l)
            if m and l.strip().endswith(':'): cur=int(m[1]); bl[cur]=[]
            elif cur is not None: bl[cur].append(l.strip())
for f in sys.argv[1:]:
    tot=cold=edges=dup=0;by=collections.Counter();bt=collections.Counter()
    for n,bl in funcs(f):
        if not bl: continue
        succ={};uw=set()
        for b,ls in bl.items():
            s=set()
            for l in ls:
                u=re.search(r'unwind bb(\d+)',l)
                if u: uw.add(int(u[1])); edges+=1
                s|={int(x) for x in re.findall(r'\bbb(\d+)',re.sub(r'unwind bb\d+','',l))}
            succ[b]=s
        seen=set();st=[min(bl)]
        while st:
            b=st.pop()
            if b in seen: continue
            seen.add(b); st+=[x for x in succ.get(b,()) if x in bl]
        size=lambda b:len(bl[b]); t=sum(map(size,bl)); c=sum(size(b) for b in bl if b not in seen)
        # equal text of cold blocks, locals and targets taken out
        keys=collections.Counter(re.sub(r'_\d+|bb\d+','#','\n'.join(bl[b])) for b in bl if b not in seen for _ in [0])
        d=sum((k-1)*len(x.split('\n')) for x,k in keys.items())
        tot+=t;cold+=c;dup+=d; g=group(n)[0] if n.startswith('_G') else 'functions'; by[g]+=c; bt[g]+=t
    print(f,'lines',tot,'on unwind paths only',cold,f'{100*cold/tot:.0f}%','edges',edges,'cold blocks that repeat',dup)
    print('  ',[(k,v,f'of {bt[k]}') for k,v in by.most_common(8)])
